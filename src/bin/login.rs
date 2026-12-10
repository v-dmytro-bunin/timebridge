//! `timebridge-login`: a small browser window for signing into Odoo or MediaOcean (SSO, 2FA, …).
//! When sign-in lands on `--done-prefix`, it prints the session cookies for `--cookie-url` as one
//! `Cookie:` header line on stdout and exits. Closing the window early prints whatever it has.
//!
//! Runs as its own process so its event loop (tao + the OS webview) never meets Rune's winit loop.

use std::time::{Duration, Instant};

use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::window::WindowBuilder;
use wry::WebViewBuilder;

struct Args {
    title: String,
    url: String,
    done_prefix: String,
    reject: Vec<String>,
    cookie_url: String,
    /// How long the page must stay on a done URL before cookies are taken (lets the app inside load).
    settle: Duration,
    /// Cookies that must exist (for `cookie_url`) before finishing, e.g. a context cookie the app sets.
    require: Vec<String>,
    /// A same-origin API URL the page fetches every couple of seconds; a 200 JSON answer without
    /// an error means the session works, which finishes sign-in whatever the URL or cookies say.
    probe: Option<String>,
    /// Find mode: instead of cookies, wait until the page shows text matching this JS regex, print
    /// the match and exit (e.g. a calendar link Outlook shows after you publish it).
    find: Option<String>,
    /// The banner's text, in place of the sign-in hint.
    guide: Option<String>,
}

fn parse_args() -> Result<Args, String> {
    let mut args = std::env::args().skip(1);
    let (mut title, mut url, mut done_prefix, mut cookie_url, mut reject) = (String::from("Sign in"), None, None, None, Vec::new());
    let mut settle = Duration::from_millis(1500);
    let mut require = Vec::new();
    let mut probe = None;
    let (mut find, mut guide) = (None, None);
    while let Some(a) = args.next() {
        let mut val = || args.next().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--title" => title = val()?,
            "--url" => url = Some(val()?),
            "--done-prefix" => done_prefix = Some(val()?),
            "--reject" => reject.push(val()?),
            "--cookie-url" => cookie_url = Some(val()?),
            "--require-cookie" => require.push(val()?),
            "--probe" => probe = Some(val()?),
            "--find" => find = Some(val()?),
            "--guide" => guide = Some(val()?),
            "--settle-ms" => settle = Duration::from_millis(val()?.parse().map_err(|_| "--settle-ms needs a number")?),
            _ => return Err(format!("unknown argument {a}")),
        }
    }
    Ok(Args {
        title,
        url: url.ok_or("--url is required")?,
        done_prefix: done_prefix.or_else(|| find.as_ref().map(|_| String::new())).ok_or("--done-prefix is required")?,
        reject,
        cookie_url: cookie_url.or_else(|| find.as_ref().map(|_| String::new())).ok_or("--cookie-url is required")?,
        settle,
        require,
        probe,
        find,
        guide,
    })
}

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("timebridge-login: {e}");
            std::process::exit(2);
        }
    };

    let event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title(&args.title)
        .with_inner_size(tao::dpi::LogicalSize::new(980.0, 760.0))
        .build(&event_loop)
        .expect("window");

    let probe_ok = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let probe_flag = probe_ok.clone();
    let found = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
    let found_slot = found.clone();
    let mut found_since: Option<Instant> = None;
    let find_js = args.find.as_deref().map(find_script);
    let builder = WebViewBuilder::new()
        .with_url(&args.url)
        .with_initialization_script(&format!(
            "window.__tbInitialText = {:?};\n{BANNER_JS}",
            args.guide.as_deref().unwrap_or(Phase::SignIn.text())
        ))
        .with_ipc_handler(move |req| {
            let body = req.body();
            if body == "tb-signed-in" {
                probe_flag.store(true, std::sync::atomic::Ordering::SeqCst);
            } else if let Some(found) = body.strip_prefix("tb-found:") {
                *found_slot.lock().unwrap() = Some(found.to_owned());
            }
        });
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    let webview = builder.build(&window).expect("webview");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        builder.build_gtk(window.default_vbox().expect("gtk vbox")).expect("webview")
    };

    // Signed in = the page sat on a "done" URL for a moment (SSO bounces through several pages).
    let mut done_since: Option<Instant> = None;
    let mut phase = Phase::SignIn;
    let mut ticks: u32 = 0;
    let mut probe_since: Option<Instant> = None;
    let probe_js = args.probe.as_deref().map(probe_script);
    let cookie_url = args.cookie_url.clone();
    let finish = move |webview: &wry::WebView| -> ! {
        // `cookies_for_url` drops parent-domain cookies (e.g. `.mediaocean.com` sessions) on macOS,
        // so match every stored cookie against the URL ourselves.
        let header = cookie_header(webview, &cookie_url);
        println!("{header}");
        std::process::exit(if header.is_empty() { 1 } else { 0 });
    };

    let menu = edit_menu();
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(500));
        match event {
            Event::NewEvents(StartCause::Init) => {
                #[cfg(target_os = "macos")]
                menu.init_for_nsapp();
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) | Event::NewEvents(StartCause::Poll) if find_js.is_some() => {
                ticks += 1;
                let hit = found.lock().unwrap().clone();
                match hit {
                    Some(text) => {
                        let since = *found_since.get_or_insert_with(|| {
                            let _ = webview.evaluate_script(
                                "window.__tbBanner && window.__tbBanner('Timebridge: got your calendar link. Closing this window…')",
                            );
                            Instant::now()
                        });
                        if since.elapsed() > Duration::from_millis(1200) {
                            println!("{text}");
                            std::process::exit(0);
                        }
                    }
                    None if ticks % 2 == 0 => {
                        if let Some(js) = &find_js { let _ = webview.evaluate_script(js); }
                    }
                    None => {}
                }
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) | Event::NewEvents(StartCause::Poll) => {
                ticks += 1;
                if let Some(js) = &probe_js {
                    if ticks % 4 == 0 {
                        let _ = webview.evaluate_script(js);
                    }
                }
                if probe_ok.load(std::sync::atomic::Ordering::SeqCst) {
                    // Give the store a moment to flush cookies the probe's response may have set.
                    let since = *probe_since.get_or_insert_with(Instant::now);
                    if phase != Phase::Finishing {
                        phase = Phase::Finishing;
                        let _ = webview.evaluate_script(&format!("window.__tbBanner && window.__tbBanner({:?})", phase.text()));
                    }
                    if since.elapsed() > Duration::from_millis(800) {
                        finish(&webview);
                    }
                    return;
                }
                let url = webview.url().unwrap_or_default();
                let at_done = url.starts_with(&args.done_prefix) && !args.reject.iter().any(|r| url.contains(r.as_str()));
                let next_phase = if at_done { Phase::Finishing } else { Phase::SignIn };
                if next_phase != phase {
                    phase = next_phase;
                    let _ = webview.evaluate_script(&format!("window.__tbBanner && window.__tbBanner({:?})", phase.text()));
                }
                done_since = match (at_done, done_since) {
                    (true, Some(t)) if t.elapsed() > args.settle && has_cookies(&webview, &args.cookie_url, &args.require) => finish(&webview),
                    (true, Some(t)) => Some(t),
                    (true, None) => Some(Instant::now()),
                    (false, _) => None,
                };
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } if args.find.is_some() => std::process::exit(1),
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => finish(&webview),
            _ => {}
        }
    });
}

/// JS that fetches `probe` from the page (only when the page is on the probe's origin, so SSO
/// pages never see it) and posts `tb-signed-in` over IPC on a good JSON answer.
fn probe_script(probe: &str) -> String {
    let origin = probe.split_once("://").map(|(scheme, rest)| format!("{scheme}://{}", rest.split('/').next().unwrap_or(""))).unwrap_or_default();
    format!(
        r#"(function () {{
  if (window.top !== window || location.origin !== {origin:?} || window.__tbProbing) return;
  window.__tbProbing = true;
  fetch({probe:?}, {{ credentials: "include", headers: {{ Accept: "application/json" }} }})
    .then(function (r) {{ return r.ok ? r.text() : ""; }})
    .then(function (t) {{
      if (!t || t.indexOf("Exception") >= 0) return;
      try {{ JSON.parse(t); }} catch (e) {{ return; }}
      window.ipc.postMessage("tb-signed-in");
    }})
    .catch(function () {{}})
    .then(function () {{ window.__tbProbing = false; }});
}})();"#
    )
}

/// JS that looks for `pattern` in the page's text and markup and posts the first match.
fn find_script(pattern: &str) -> String {
    format!(
        r#"(function () {{
  if (window.top !== window || !document.body) return;
  var m = document.body.innerHTML.match(new RegExp({pattern:?})) || document.body.innerText.match(new RegExp({pattern:?}));
  if (m) window.ipc.postMessage("tb-found:" + m[0].replace(/&amp;/g, "&"));
}})();"#
    )
}

/// The `Cookie:` header value a browser would send to `url`.
fn cookie_header(webview: &wry::WebView, url: &str) -> String {
    webview
        .cookies()
        .unwrap_or_default()
        .iter()
        .filter(|c| cookie_matches(c, url))
        .map(|c| format!("{}={}", c.name(), c.value()))
        .collect::<Vec<_>>()
        .join("; ")
}

fn has_cookies(webview: &wry::WebView, url: &str, names: &[String]) -> bool {
    if names.is_empty() { return true; }
    let cookies = webview.cookies().unwrap_or_default();
    names.iter().all(|n| cookies.iter().any(|c| c.name() == n && cookie_matches(c, url)))
}

/// RFC 6265 domain and path match of a stored cookie against `url`.
fn cookie_matches(c: &cookie::Cookie<'_>, url: &str) -> bool {
    let Some(rest) = url.split_once("://").map(|(_, r)| r) else { return false };
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let host = host.split(':').next().unwrap_or(host).to_ascii_lowercase();
    let domain_ok = match c.domain() {
        None => true,
        Some(d) => {
            let d = d.trim_start_matches('.').to_ascii_lowercase();
            host == d || host.ends_with(&format!(".{d}"))
        }
    };
    let cpath = c.path().unwrap_or("/");
    let path_ok = path == cpath
        || (path.starts_with(cpath) && (cpath.ends_with('/') || path[cpath.len()..].starts_with('/')));
    domain_ok && path_ok && (c.secure() != Some(true) || url.starts_with("https://"))
}

#[cfg(test)]
mod tests {
    use super::cookie_matches;
    use cookie::Cookie;

    fn c(domain: &str, path: &str) -> Cookie<'static> {
        Cookie::build(("n", "v")).domain(domain.to_owned()).path(path.to_owned()).build().into_owned()
    }

    #[test]
    fn parent_domain_and_path_rules() {
        let url = "https://go.mediaocean.com/rodick-services/";
        assert!(cookie_matches(&c("mediaocean.com", "/"), url));
        assert!(cookie_matches(&c(".mediaocean.com", "/"), url));
        assert!(cookie_matches(&c("go.mediaocean.com", "/rodick-services"), url));
        assert!(!cookie_matches(&c("go.mediaocean.com", "/mo-op-discovery"), url));
        assert!(!cookie_matches(&c("idp.mediaocean.com", "/"), url));
        assert!(!cookie_matches(&c("mediaocean.com", "/cdnprv/prsmprd/"), url));
        assert!(!cookie_matches(&c("evilmediaocean.com", "/"), url));
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    SignIn,
    Finishing,
}

impl Phase {
    fn text(self) -> &'static str {
        match self {
            Phase::SignIn => "Timebridge: sign in as you normally do. This window closes by itself once you're in. No need to close it.",
            Phase::Finishing => "Timebridge: you're signed in. Finishing up; this window will close in a few seconds…",
        }
    }
}

/// A small bar pinned to the bottom of every page in the sign-in window (top frame only), so it's
/// clear what to do and that the window closes on its own. `window.__tbBanner(text)` updates it.
const BANNER_JS: &str = r#"
(function () {
  if (window.top !== window) return;
  var text = window.__tbInitialText || "Timebridge: sign in as you normally do. This window closes by itself once you're in. No need to close it.";
  function mount() {
    var bar = document.getElementById("__tb_banner");
    if (!bar) {
      bar = document.createElement("div");
      bar.id = "__tb_banner";
      bar.setAttribute("role", "status");
      bar.style.cssText = "position:fixed;left:12px;right:12px;bottom:12px;z-index:2147483647;" +
        "padding:10px 14px;border-radius:10px;background:rgba(20,20,24,.92);color:#fff;" +
        "font:13px/1.4 -apple-system,BlinkMacSystemFont,'Segoe UI',sans-serif;" +
        "box-shadow:0 6px 24px rgba(0,0,0,.25);pointer-events:none;white-space:pre-line;";
      (document.body || document.documentElement).appendChild(bar);
    }
    bar.textContent = text;
  }
  window.__tbBanner = function (t) { text = t; mount(); };
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", mount); else mount();
})();
"#;

/// macOS routes ⌘C/⌘V/⌘X/⌘A/⌘Z to a web view only through the menu bar, so without an Edit menu
/// you can't paste a password from a password manager into the sign-in form.
fn edit_menu() -> muda::Menu {
    use muda::{Menu, PredefinedMenuItem as Item, Submenu};
    let app = Submenu::with_items("Timebridge", true, &[&Item::hide(None), &Item::separator(), &Item::quit(None)])
        .expect("app menu");
    let edit = Submenu::with_items(
        "Edit",
        true,
        &[
            &Item::undo(None),
            &Item::redo(None),
            &Item::separator(),
            &Item::cut(None),
            &Item::copy(None),
            &Item::paste(None),
            &Item::select_all(None),
        ],
    )
    .expect("edit menu");
    Menu::with_items(&[&app, &edit]).expect("menu bar")
}
