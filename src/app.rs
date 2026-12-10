//! App state and the actions the view triggers. Network and keychain work runs on background
//! threads and lands back on the UI thread through `AppHandle::update`.

use std::collections::{BTreeMap, BTreeSet};

use std::sync::Arc;

use chrono::{Datelike, Local, Months, NaiveDate};
use rune::{AppHandle, TextEdit, Tx};
use rune_kit::NumberFieldState;

use crate::api::{ApiError, MediaOcean, Odoo, OdooLine};
use crate::calendar;
use crate::model::{self, Booking, Found, Line, Period};
use crate::store::{self, Settings, Site};

#[derive(Clone, Debug, PartialEq)]
pub enum Conn {
    /// Looking for a saved session at launch.
    Checking,
    SignedOut,
    /// The sign-in window is open.
    SigningIn,
    Connected(String),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Load {
    Idle,
    Loading,
    Ready,
    Failed(String),
}

/// The meetings calendar.
#[derive(Clone, Debug, PartialEq)]
pub enum Cal {
    Off,
    Loading,
    Ready,
    Failed(String),
}

#[derive(Clone, Debug)]
pub enum Note {
    Busy(&'static str),
    Ok(String),
    Err(String),
}

pub struct State {
    pub handle: AppHandle<State>,
    pub settings: Settings,
    pub odoo: Conn,
    pub mo: Conn,
    odoo_cookie: Option<String>,
    mo_cookie: Option<String>,
    odoo_uid: Option<i64>,
    /// First day of the month on screen.
    pub month: NaiveDate,
    pub load: Load,
    load_gen: u64,
    /// Months loaded this session. A cached month shows at once and refreshes in the background.
    cache: BTreeMap<NaiveDate, MonthData>,
    /// Showing a cached month while its fresh copy loads.
    pub refreshing: bool,
    /// The last background refresh of a cached month failed; what's shown may be out of date.
    pub refresh_failed: Option<String>,
    pub odoo_hours: BTreeMap<NaiveDate, f64>,
    odoo_lines: BTreeMap<NaiveDate, Vec<OdooLine>>,
    /// The entry new Odoo lines copy their project and task from.
    odoo_template: Option<OdooLine>,
    /// One editable Odoo total per day shown.
    pub odoo_fields: BTreeMap<NaiveDate, NumberFieldState>,
    /// Days with an Odoo write in flight.
    pub odoo_busy: BTreeSet<NaiveDate>,
    pub periods: Vec<Period>,
    /// One editable "other hours" field per day shown.
    pub other: BTreeMap<NaiveDate, NumberFieldState>,
    pub default_other: NumberFieldState,
    pub notes: BTreeMap<i64, Note>,
    pub busy: BTreeSet<i64>,
    /// Period waiting for a second click on Submit.
    pub confirm_submit: Option<i64>,
    pub calendar: Cal,
    calendar_url: Option<String>,
    /// The last downloaded feed, so changing the rules doesn't download it again.
    calendar_ics: Option<Arc<String>>,
    /// When the calendar was last downloaded; month switches reuse it for a while.
    calendar_fetched: Option<std::time::Instant>,
    /// Meeting hours per day from the calendar.
    pub meetings: BTreeMap<NaiveDate, f64>,
    pub calendar_open: bool,
    /// The Outlook window for publishing the calendar is open.
    pub calendar_finding: bool,
    pub calendar_link: TextEdit,
    pub calendar_ignore: TextEdit,
    /// The MediaOcean line panel and its form.
    pub line_open: bool,
    pub line_form: LineForm,
    pub line_error: Option<&'static str>,
}

/// Editable copy of the MediaOcean line: one form per row.
pub struct LineForm {
    pub main: BookingForm,
    pub other: BookingForm,
}

/// Which of the line's two rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Main,
    Other,
}

/// Codes for one row; `base` keeps what the form doesn't show (office, MediaOcean's ids).
pub struct BookingForm {
    base: Booking,
    pub client: TextEdit,
    pub product: TextEdit,
    pub job: TextEdit,
    pub work: TextEdit,
}

impl BookingForm {
    fn new(b: &Booking) -> Self {
        Self {
            base: b.clone(),
            client: TextEdit::new(&b.client_code),
            product: TextEdit::new(&b.product_code),
            job: TextEdit::new(&b.job_code),
            work: TextEdit::new(&b.work_code),
        }
    }

    pub fn booking(&self) -> Booking {
        let t = |e: &TextEdit| e.text.trim().to_owned();
        let codes = Booking {
            time_type: if self.base.time_type.is_empty() { "N".into() } else { self.base.time_type.clone() },
            client_code: t(&self.client),
            product_code: t(&self.product),
            job_code: t(&self.job),
            work_code: t(&self.work),
            ..Booking::default()
        };
        // Same row as before: keep its office and ids. Typed codes for another row: those don't belong to it.
        if codes.same(&self.base) { Booking { time_type: codes.time_type, ..self.base.clone() } } else { codes }
    }
}

impl LineForm {
    fn new(line: &Line) -> Self { Self { main: BookingForm::new(&line.main), other: BookingForm::new(&line.other) } }

    /// The form's rows with `labels`' labels.
    pub fn line(&self, labels: &Line) -> Line { Line { main: self.main.booking(), other: self.other.booking(), ..labels.clone() } }
}

/// One month as loaded: its periods, the Odoo lines for their days, and the newest Odoo line.
#[derive(Clone, PartialEq)]
struct MonthData {
    periods: Vec<Period>,
    lines: BTreeMap<NaiveDate, Vec<OdooLine>>,
    template: Option<OdooLine>,
}

/// How long a downloaded calendar is reused before month switches fetch it again.
const CALENDAR_TTL: std::time::Duration = std::time::Duration::from_secs(600);

fn add_months(d: NaiveDate, months: i32) -> Option<NaiveDate> {
    if months >= 0 { d.checked_add_months(Months::new(months as u32)) } else { d.checked_sub_months(Months::new(months.unsigned_abs())) }
}

pub fn first_of_month(d: NaiveDate) -> NaiveDate { d.with_day(1).unwrap_or(d) }
pub fn last_of_month(d: NaiveDate) -> NaiveDate {
    first_of_month(d).checked_add_months(Months::new(1)).and_then(|n| n.pred_opt()).unwrap_or(d)
}

impl State {
    pub fn new(handle: AppHandle<State>) -> Self {
        let settings = Settings::load();
        let ignore = settings.meetings.ignore.join(", ");
        let default_other = NumberFieldState::new(Some(settings.default_other));
        Self {
            handle,
            settings,
            odoo: Conn::Checking,
            mo: Conn::Checking,
            odoo_cookie: None,
            mo_cookie: None,
            odoo_uid: None,
            month: first_of_month(Local::now().date_naive()),
            load: Load::Idle,
            load_gen: 0,
            cache: BTreeMap::new(),
            refreshing: false,
            refresh_failed: None,
            odoo_hours: BTreeMap::new(),
            odoo_lines: BTreeMap::new(),
            odoo_template: None,
            odoo_fields: BTreeMap::new(),
            odoo_busy: BTreeSet::new(),
            periods: Vec::new(),
            other: BTreeMap::new(),
            default_other,
            notes: BTreeMap::new(),
            busy: BTreeSet::new(),
            confirm_submit: None,
            calendar: Cal::Off,
            calendar_url: None,
            calendar_ics: None,
            calendar_fetched: None,
            meetings: BTreeMap::new(),
            calendar_open: false,
            calendar_finding: false,
            calendar_link: TextEdit::new(""),
            calendar_ignore: TextEdit::new(&ignore),
            line_open: false,
            line_form: LineForm::new(&Line::default()),
            line_error: None,
        }
    }

    pub fn connected(&self) -> bool { matches!(self.odoo, Conn::Connected(_)) && matches!(self.mo, Conn::Connected(_)) }

    // ---------------- sessions ----------------

    /// At launch: read saved cookies from the keychain and check they still work.
    pub fn restore_sessions(&mut self) {
        let handle = self.handle.clone();
        let settings = self.settings.clone();
        std::thread::spawn(move || {
            if let Some(url) = store::read_calendar_url() {
                handle.update(move |s, _| {
                    s.calendar_url = Some(url);
                    s.calendar = Cal::Loading;
                });
            }
            for site in [Site::Odoo, Site::MediaOcean] {
                let result = match store::read_cookie(site) {
                    Some(cookie) => verify(site, &settings, &cookie).map(|v| (cookie, v)),
                    None => Err(ApiError::SignedOut),
                };
                handle.update(move |s, tx| { s.session_result(site, result); s.maybe_reload(tx); });
            }
        });
    }

    /// Opens the sign-in window for `site`, then stores and verifies the cookies it returns.
    pub fn sign_in(&mut self, site: Site) {
        *self.conn_mut(site) = Conn::SigningIn;
        let handle = self.handle.clone();
        let settings = self.settings.clone();
        std::thread::spawn(move || {
            let result = run_login_window(site, &settings).and_then(|cookie| {
                let v = verify(site, &settings, &cookie).map_err(|e| match e {
                    ApiError::SignedOut => ApiError::Other("sign-in didn't finish; try again".into()),
                    e => e,
                })?;
                store::write_cookie(site, &cookie).map_err(ApiError::Other)?;
                Ok((cookie, v))
            });
            handle.update(move |s, tx| { s.session_result(site, result); s.maybe_reload(tx); });
        });
    }

    pub fn sign_out(&mut self, site: Site) {
        store::forget_cookie(site);
        self.cache.clear();
        *self.conn_mut(site) = Conn::SignedOut;
        match site {
            Site::Odoo => { self.odoo_cookie = None; self.odoo_uid = None; }
            Site::MediaOcean => self.mo_cookie = None,
        }
    }

    fn conn_mut(&mut self, site: Site) -> &mut Conn {
        match site {
            Site::Odoo => &mut self.odoo,
            Site::MediaOcean => &mut self.mo,
        }
    }

    fn session_result(&mut self, site: Site, result: Result<(String, Verified), ApiError>) {
        let conn = match result {
            Ok((cookie, Verified::Odoo { uid, name })) => {
                self.odoo_cookie = Some(cookie);
                self.odoo_uid = Some(uid);
                Conn::Connected(name)
            }
            Ok((cookie, Verified::MediaOcean { person_code, name })) => {
                self.mo_cookie = Some(cookie);
                if self.settings.person_code.as_deref() != Some(&person_code) {
                    self.settings.person_code = Some(person_code);
                    self.settings.save_in_background();
                }
                Conn::Connected(name)
            }
            Err(ApiError::SignedOut) => Conn::SignedOut,
            Err(ApiError::Other(m)) => Conn::Failed(m),
        };
        *self.conn_mut(site) = conn;
    }

    fn maybe_reload(&mut self, tx: &mut Tx) {
        if self.connected() && self.load == Load::Idle {
            tx.instant();
            self.reload();
        }
    }

    // ---------------- loading ----------------

    /// Switches month: the old weeks go at once and the loading screen shows until the new ones land.
    pub fn shift_month(&mut self, months: i32) {
        let Some(m) = add_months(self.month, months) else { return };
        self.month = m;
        self.notes.clear();
        self.refresh_failed = None;
        match self.cache.get(&m).cloned() {
            Some(data) => self.apply_month(data),
            None => {
                self.periods.clear();
                self.odoo_lines.clear();
                self.odoo_hours.clear();
                self.load = Load::Loading;
            }
        }
        self.fetch_month(m);
    }

    pub fn reload(&mut self) { self.fetch_month(self.month); }

    fn apply_month(&mut self, data: MonthData) {
        self.loaded(data.periods, data.lines, data.template);
        self.check_line();
        // Meetings need the loaded weeks' span; then untouched days follow them.
        self.recompute_meetings();
        self.refill_from_rules();
    }

    /// Loads `month` from MediaOcean and Odoo (and the calendar when it's stale) in parallel.
    fn fetch_month(&mut self, month: NaiveDate) {
        let (Some(odoo_cookie), Some(mo_cookie), Some(uid), Some(person)) =
            (self.odoo_cookie.clone(), self.mo_cookie.clone(), self.odoo_uid, self.settings.person_code.clone())
        else {
            return;
        };
        self.load_gen += 1;
        let generation = self.load_gen;
        // With the month already on screen (cached, or a reload), keep it there while this loads.
        if self.periods.is_empty() { self.load = Load::Loading; } else { self.refreshing = true; }
        self.confirm_submit = None;
        let (from, to) = (month, last_of_month(month));
        let (odoo_url, mo_url) = (self.settings.odoo_url.clone(), self.settings.mediaocean_url.clone());
        let handle = self.handle.clone();
        let stale = self.calendar_fetched.is_none_or(|t| t.elapsed() > CALENDAR_TTL);
        let calendar_url = self.calendar_url.clone().filter(|_| stale);
        if calendar_url.is_some() && self.calendar_ics.is_none() { self.calendar = Cal::Loading; }
        std::thread::spawn(move || {
            let (periods, odoo, ics) = std::thread::scope(|scope| {
                let ics = scope.spawn(|| calendar_url.map(|u| calendar::fetch(&u).map(Arc::new)));
                let odoo = scope.spawn(|| {
                    // A week can reach a few days past the month: ask Odoo for a little either side.
                    let client = Odoo { base: &odoo_url, cookie: &odoo_cookie };
                    let span = (from - chrono::Days::new(7), to + chrono::Days::new(7));
                    let latest = scope.spawn(|| Odoo { base: &odoo_url, cookie: &odoo_cookie }.latest_line(uid));
                    let lines = client.lines(uid, span.0, span.1)?;
                    let latest = latest.join().unwrap_or_else(|_| Err(ApiError::Other("Odoo: a request failed".into())))?;
                    Ok((lines, latest))
                });
                let periods = MediaOcean { base: &mo_url, cookie: &mo_cookie }.periods(&person, from, to);
                let join_err = |site: &str| ApiError::Other(format!("{site}: a request failed"));
                (
                    periods,
                    odoo.join().unwrap_or_else(|_| Err(join_err("Odoo"))),
                    ics.join().unwrap_or(None),
                )
            });
            let result = periods
                .map_err(|e| (Site::MediaOcean, e))
                .and_then(|p| odoo.map(|(lines, template)| MonthData { periods: p, lines, template }).map_err(|e| (Site::Odoo, e)));
            handle.update(move |s, tx| {
                if ics.is_some() {
                    s.calendar_fetched = Some(std::time::Instant::now());
                    s.calendar_loaded(ics);
                }
                if let Ok(data) = &result { s.cache.insert(month, data.clone()); }
                if s.load_gen != generation || s.month != month { return; }
                tx.instant();
                let showing = s.refreshing;
                s.refreshing = false;
                match result {
                    // Unchanged since the cached copy: leave the screen (and any field you're in) alone.
                    Ok(data) if showing && s.shown_data() == data => s.refresh_failed = None,
                    Ok(data) => {
                        s.refresh_failed = None;
                        s.apply_month(data);
                    }
                    Err((site, ApiError::SignedOut)) => {
                        s.load = Load::Idle;
                        s.sign_out(site);
                    }
                    Err((site, ApiError::Other(m))) if showing => s.refresh_failed = Some(format!("{}: {m}", site.name())),
                    Err((site, ApiError::Other(m))) => s.load = Load::Failed(format!("{}: {m}", site.name())),
                }
            });
        });
    }

    /// The month on screen, as it would be cached.
    fn shown_data(&self) -> MonthData {
        MonthData { periods: self.periods.clone(), lines: self.odoo_lines.clone(), template: self.odoo_template.clone() }
    }

    /// After a write: other cached months may be out of date; the one on screen already shows it.
    fn wrote(&mut self) {
        self.cache.clear();
        if self.load == Load::Ready && !self.refreshing { self.cache.insert(self.month, self.shown_data()); }
    }

    /// Headless scenes: pretend both sessions are live and show this data.
    pub fn show_sample(&mut self, periods: Vec<Period>, lines: BTreeMap<NaiveDate, Vec<OdooLine>>, month: NaiveDate) {
        self.odoo = Conn::Connected("Dmytro Bunin".into());
        self.mo = Conn::Connected("Dmytro Bunin".into());
        self.month = month;
        self.settings.other.clear();
        let template = lines.values().flatten().last().cloned();
        self.loaded(periods, lines, template);
        self.settings.line = Line::default();
        self.settings.line_confirmed = false;
        self.check_line();
    }

    fn loaded(&mut self, periods: Vec<Period>, lines: BTreeMap<NaiveDate, Vec<OdooLine>>, template: Option<OdooLine>) {
        self.odoo_lines = lines;
        self.odoo_template = template;
        self.odoo_hours = self.odoo_lines.iter().map(|(d, ls)| (*d, ls.iter().map(|l| l.hours).sum())).collect();
        self.periods = periods;
        self.notes.clear();
        self.other.clear();
        self.odoo_fields.clear();
        self.odoo_busy.clear();
        for p in self.periods.clone() {
            self.init_other_fields(&p);
            for d in &p.dates {
                self.odoo_fields.insert(*d, NumberFieldState::new(self.odoo_hours.get(d).copied().filter(|h| *h > 0.0)));
            }
        }
        self.load = Load::Ready;
    }

    // ---------------- editing Odoo ----------------

    /// Odoo refuses edits to this day (an entry is invoiced or validated).
    pub fn odoo_locked(&self, day: NaiveDate) -> bool { self.odoo_lines.get(&day).is_some_and(|ls| ls.iter().any(|l| l.readonly)) }

    /// A committed edit of a day's Odoo total: write it to Odoo, then re-read that day.
    pub fn odoo_changed(&mut self, day: NaiveDate, v: Option<f64>) {
        let hours = v.unwrap_or(0.0).max(0.0);
        let current = self.odoo_hours.get(&day).copied().unwrap_or(0.0);
        if (hours - current).abs() < 1e-6 || self.odoo_busy.contains(&day) { return; }
        let (Some(cookie), Some(uid)) = (self.odoo_cookie.clone(), self.odoo_uid) else { return };
        let lines = self.odoo_lines.get(&day).cloned().unwrap_or_default();
        let template = self.odoo_template.clone();
        let period = self.period_of(day);
        self.odoo_busy.insert(day);
        if let Some(n) = period { self.notes.insert(n, Note::Busy("Saving to Odoo…")); }
        let handle = self.handle.clone();
        let base = self.settings.odoo_url.clone();
        std::thread::spawn(move || {
            let odoo = Odoo { base: &base, cookie: &cookie };
            let written = odoo.set_day(day, &lines, hours, template.as_ref());
            let fresh = odoo.lines(uid, day, day);
            handle.update(move |s, _| {
                s.odoo_busy.remove(&day);
                // You may have switched months meanwhile; then only the cache needs to forget it.
                if s.period_of(day).is_some() {
                    match fresh {
                        Ok(mut fresh) => s.set_odoo_day(day, fresh.remove(&day).unwrap_or_default()),
                        Err(_) => s.set_odoo_day(day, lines),
                    }
                }
                s.wrote();
                let note = match written {
                    Ok(()) => Note::Ok(format!("Odoo updated for {}", day.format("%a %b %-d"))),
                    Err(ApiError::SignedOut) => {
                        s.sign_out(Site::Odoo);
                        Note::Err("Odoo session expired; sign in again".into())
                    }
                    Err(ApiError::Other(m)) => Note::Err(m),
                };
                if let Some(n) = period { s.notes.insert(n, note); }
            });
        });
    }

    fn period_of(&self, day: NaiveDate) -> Option<i64> { self.periods.iter().find(|p| p.dates.contains(&day)).map(|p| p.number) }

    fn set_odoo_day(&mut self, day: NaiveDate, lines: Vec<OdooLine>) {
        let total: f64 = lines.iter().map(|l| l.hours).sum();
        if let Some(t) = lines.last() { self.odoo_template.get_or_insert_with(|| t.clone()); }
        self.odoo_lines.insert(day, lines);
        self.odoo_hours.insert(day, total);
        self.odoo_fields.insert(day, NumberFieldState::new(Some(total).filter(|h| *h > 0.0)));
        // A day you haven't picked "other" for follows its new length; never exceed the day.
        let picked = self.settings.other.contains_key(&day.to_string());
        if let Some(p) = self.periods.iter().find(|p| p.dates.contains(&day)).cloned() {
            let i = p.dates.iter().position(|d| *d == day).unwrap_or(0);
            let v = if picked { self.other_hours(day).min(total) } else { self.initial_other(&p, i) };
            self.other.insert(day, NumberFieldState::new(Some(v)));
        }
    }

    /// The "other" value a day starts with: what you picked before, else what MediaOcean already
    /// has for that day, else the default (on days long enough for it).
    fn initial_other(&self, p: &Period, i: usize) -> f64 {
        let day = p.dates[i];
        if let Some(v) = self.settings.other.get(&day.to_string()) { return *v; }
        let line = &self.settings.line;
        let main = p.hours_for(&line.main);
        let other = p.hours_for(&line.other);
        if main[i] != 0 || other[i] != 0 {
            return other[i] as f64 / 100.0;
        }
        let total = self.odoo_hours.get(&day).copied().unwrap_or(0.0);
        if self.calendar == Cal::Ready {
            return self.meeting_hours(day).min(total);
        }
        if total >= self.settings.min_day_for_default { self.settings.default_other.min(total) } else { 0.0 }
    }

    // ---------------- calendar ----------------

    /// A day's meetings, rounded to the quarter hour.
    pub fn meeting_hours(&self, day: NaiveDate) -> f64 { (self.meetings.get(&day).copied().unwrap_or(0.0) * 4.0).round() / 4.0 }

    fn calendar_loaded(&mut self, ics: Option<Result<Arc<String>, String>>) {
        match ics {
            None => {}
            Some(Ok(ics)) => {
                self.calendar_ics = Some(ics);
                self.calendar = Cal::Ready;
                self.recompute_meetings();
            }
            Some(Err(m)) => {
                self.calendar = Cal::Failed(m);
                self.meetings.clear();
            }
        }
    }

    fn recompute_meetings(&mut self) {
        let (Some(ics), Some(first), Some(last)) = (
            self.calendar_ics.clone(),
            self.periods.first().and_then(|p| p.dates.first().copied()).or(Some(self.month)),
            self.periods.last().and_then(|p| p.dates.last().copied()).or(Some(last_of_month(self.month))),
        ) else {
            return;
        };
        self.meetings = calendar::meeting_hours(&ics, first, last, &self.settings.meetings);
    }

    /// Days you haven't set by hand follow the calendar again.
    pub fn refill_from_rules(&mut self) {
        for p in self.periods.clone() {
            for (i, d) in p.dates.iter().enumerate() {
                if !self.settings.other.contains_key(&d.to_string()) {
                    let v = self.initial_other(&p, i);
                    self.other.insert(*d, NumberFieldState::new(Some(v)));
                }
            }
        }
    }

    /// No link saved yet (so a failure came from connecting, not from loading a saved link).
    pub fn calendar_url_missing(&self) -> bool { self.calendar_url.is_none() }

    pub fn toggle_calendar_panel(&mut self) { self.calendar_open = !self.calendar_open; }

    /// Checks the pasted link by downloading it, then keeps it in the keychain.
    pub fn connect_calendar(&mut self) {
        let url = self.calendar_link.text.trim().replace(".html", ".ics");
        if url.is_empty() { return; }
        self.calendar = Cal::Loading;
        let handle = self.handle.clone();
        std::thread::spawn(move || {
            let result = calendar::fetch(&url).and_then(|ics| store::write_calendar_url(&url).map(|_| Arc::new(ics)));
            handle.update(move |s, _| {
                if result.is_ok() {
                    s.calendar_url = Some(url);
                    s.calendar_link = TextEdit::new("");
                }
                s.calendar_loaded(Some(result));
                if s.calendar == Cal::Ready { s.refill_from_rules(); }
            });
        });
    }

    /// Opens Outlook's "Shared calendars" settings with step-by-step help; once you publish (or
    /// if it's already published) the window picks up the ICS link and Timebridge connects it.
    pub fn publish_calendar(&mut self) {
        if self.calendar_finding { return; }
        self.calendar_finding = true;
        let handle = self.handle.clone();
        std::thread::spawn(move || {
            let link = run_find_ics_window();
            handle.update(move |s, _| {
                s.calendar_finding = false;
                match link {
                    Ok(url) => {
                        s.calendar_link = TextEdit::new(&url);
                        s.connect_calendar();
                    }
                    Err(m) => s.calendar = Cal::Failed(m),
                }
            });
        });
    }

    pub fn disconnect_calendar(&mut self) {
        store::forget_calendar_url();
        self.calendar_url = None;
        self.calendar_ics = None;
        self.calendar = Cal::Off;
        self.meetings.clear();
        self.refill_from_rules();
    }

    pub fn toggle_tentative(&mut self) {
        self.settings.meetings.count_tentative = !self.settings.meetings.count_tentative;
        self.rules_changed();
    }

    pub fn ignore_changed(&mut self) {
        self.settings.meetings.ignore =
            self.calendar_ignore.text.split(',').map(|w| w.trim().to_owned()).filter(|w| !w.is_empty()).collect();
        self.rules_changed();
    }

    fn rules_changed(&mut self) {
        self.settings.save_in_background();
        self.recompute_meetings();
        self.refill_from_rules();
    }

    /// Sets "other" to the day's meetings on every editable day shown, including days you set by hand.
    pub fn fill_from_calendar(&mut self) {
        for p in self.periods.clone() {
            if !p.status().editable() { continue; }
            for d in &p.dates {
                let total = self.odoo_hours.get(d).copied().unwrap_or(0.0);
                if total <= 0.0 { continue; }
                let v = self.meeting_hours(*d).min(total);
                self.other.insert(*d, NumberFieldState::new(Some(v)));
                self.settings.other.insert(d.to_string(), v);
            }
        }
        self.settings.save_in_background();
    }

    fn init_other_fields(&mut self, p: &Period) {
        for i in 0..p.dates.len() {
            let v = self.initial_other(p, i);
            self.other.insert(p.dates[i], NumberFieldState::new(Some(v)));
        }
    }

    pub fn other_hours(&self, day: NaiveDate) -> f64 { self.other.get(&day).and_then(|f| f.value()).unwrap_or(0.0) }

    pub fn other_changed(&mut self, day: NaiveDate, v: Option<f64>) {
        self.settings.other.insert(day.to_string(), v.unwrap_or(0.0));
        self.settings.save_in_background();
    }

    /// A new default re-fills every day you haven't set yourself and MediaOcean hasn't got yet.
    pub fn default_changed(&mut self, v: Option<f64>) {
        self.settings.default_other = v.unwrap_or(0.0).max(0.0);
        self.settings.save_in_background();
        for p in self.periods.clone() {
            for (i, d) in p.dates.iter().enumerate() {
                if !self.settings.other.contains_key(&d.to_string()) {
                    let v = self.initial_other(&p, i);
                    self.other.insert(*d, NumberFieldState::new(Some(v)));
                }
            }
        }
    }

    // ---------------- pushing ----------------

    // ---------------- MediaOcean line ----------------

    /// Client rows on the weeks shown, most hours first.
    pub fn found_rows(&self) -> Vec<Found> { model::found_bookings(&self.periods) }

    /// Until a line is confirmed: adopts it once both rows are found on your timesheets, each
    /// either the saved row or the only row with the line's work code. Otherwise you choose.
    fn check_line(&mut self) {
        if self.settings.line_confirmed { return; }
        let found = self.found_rows();
        let pick = |want: &Booking| -> Option<Booking> {
            if let Some(f) = found.iter().find(|f| f.booking.same(want)) { return Some(f.booking.clone()); }
            let mut same_code = found.iter().filter(|f| f.booking.work_code == want.work_code);
            match (same_code.next(), same_code.next()) {
                (Some(only), None) => Some(only.booking.clone()),
                _ => None,
            }
        };
        let line = &self.settings.line;
        if let (Some(main), Some(other)) = (pick(&line.main), pick(&line.other)) {
            let line = Line { main, other, ..line.clone() };
            if line.problem().is_none() { self.set_line(line); }
        }
    }

    fn set_line(&mut self, line: Line) {
        self.settings.line = line;
        self.settings.line_confirmed = true;
        self.settings.save_in_background();
        for p in self.periods.clone() { self.init_other_fields(&p); }
    }

    pub fn toggle_line_panel(&mut self) {
        self.line_open = !self.line_open;
        self.line_error = None;
        if !self.line_open { return; }
        let line = self.settings.line.clone();
        let start = if self.settings.line_confirmed { line } else { guess_line(line, &self.found_rows()) };
        self.line_form = LineForm::new(&start);
    }

    /// Uses a row found on your timesheets for Coding or Other.
    pub fn pick_row(&mut self, index: usize, slot: Slot) {
        let Some(f) = self.found_rows().into_iter().nth(index) else { return };
        let form = BookingForm::new(&f.booking);
        match slot {
            Slot::Main => self.line_form.main = form,
            Slot::Other => self.line_form.other = form,
        }
        self.line_error = None;
    }

    pub fn apply_line(&mut self) {
        let line = self.line_form.line(&self.settings.line);
        if let Some(problem) = line.problem() {
            self.line_error = Some(problem);
            return;
        }
        self.set_line(line);
        self.line_open = false;
        self.line_error = None;
    }

    pub fn desired(&self, p: &Period) -> model::Desired { model::desired_hours(p, &self.odoo_hours, |d| self.other_hours(d)) }

    pub fn pending_changes(&self, p: &Period) -> usize { model::changes(p, &self.settings.line, &self.desired(p)) }

    pub fn press_submit(&mut self, number: i64) {
        if self.confirm_submit == Some(number) {
            self.confirm_submit = None;
            self.push(number, true);
        } else {
            self.confirm_submit = Some(number);
        }
    }

    pub fn save_all(&mut self) {
        let todo: Vec<i64> = self
            .periods
            .iter()
            .filter(|p| p.status().editable() && self.pending_changes(p) > 0)
            .map(|p| p.number)
            .collect();
        for n in todo { self.push(n, false); }
    }

    /// Saves (or submits) one period, then reloads it from MediaOcean.
    pub fn push(&mut self, number: i64, submit: bool) {
        let (Some(p), Some(cookie), Some(person)) =
            (self.periods.iter().find(|p| p.number == number).cloned(), self.mo_cookie.clone(), self.settings.person_code.clone())
        else {
            return;
        };
        if !p.status().editable() || self.busy.contains(&number) { return; }
        if !self.settings.line_confirmed || self.settings.line.problem().is_some() {
            self.notes.insert(number, Note::Err("Choose your MediaOcean line first".into()));
            return;
        }
        // Remember every day's "other" for this week so it survives a relaunch.
        for d in &p.dates { self.settings.other.insert(d.to_string(), self.other_hours(*d)); }
        self.settings.save_in_background();

        let body = model::build_upload(&p, &self.settings.line, &person, &self.desired(&p), submit);
        self.busy.insert(number);
        self.notes.insert(number, Note::Busy(if submit { "Submitting…" } else { "Saving…" }));
        let handle = self.handle.clone();
        let base = self.settings.mediaocean_url.clone();
        let first_day = p.dates[0];
        std::thread::spawn(move || {
            let mo = MediaOcean { base: &base, cookie: &cookie };
            let outcome = mo.upload(&body).map(|resp| model::upload_errors(&resp));
            let refreshed = mo.period(&person, first_day).ok();
            handle.update(move |s, _| {
                s.busy.remove(&number);
                if let Some(fresh) = refreshed {
                    if let Some(slot) = s.periods.iter_mut().find(|p| p.number == number) { *slot = fresh; }
                }
                s.wrote();
                let note = match outcome {
                    Ok(errors) if errors.is_empty() => Note::Ok(if submit { "Submitted".into() } else { "Saved".into() }),
                    Ok(errors) => Note::Err(errors.join(" · ")),
                    Err(ApiError::SignedOut) => {
                        s.sign_out(Site::MediaOcean);
                        Note::Err("MediaOcean session expired; sign in again".into())
                    }
                    Err(ApiError::Other(m)) => Note::Err(m),
                };
                s.notes.insert(number, note);
            });
        });
    }
}

/// A starting point for the form: for each row, the busiest found row with its work code,
/// else (for Coding) the busiest row of all.
fn guess_line(line: Line, found: &[Found]) -> Line {
    let with_code = |wc: &str| found.iter().find(|f| f.booking.work_code == wc).map(|f| f.booking.clone());
    let main = with_code(&line.main.work_code).or_else(|| found.first().map(|f| f.booking.clone())).unwrap_or_else(|| line.main.clone());
    let other = with_code(&line.other.work_code).unwrap_or_else(|| line.other.clone());
    Line { main, other, ..line }
}

// ---------------- helpers run off the UI thread ----------------

enum Verified {
    Odoo { uid: i64, name: String },
    MediaOcean { person_code: String, name: String },
}

fn verify(site: Site, settings: &Settings, cookie: &str) -> Result<Verified, ApiError> {
    match site {
        Site::Odoo => {
            let u = Odoo { base: &settings.odoo_url, cookie }.user()?;
            Ok(Verified::Odoo { uid: u.uid, name: u.name })
        }
        Site::MediaOcean => {
            let (person_code, name) = MediaOcean { base: &settings.mediaocean_url, cookie }.whoami()?;
            Ok(Verified::MediaOcean { person_code, name })
        }
    }
}

const OUTLOOK_SHARING: &str = "https://outlook.office.com/mail/options/calendar/SharedCalendars";
const ICS_PATTERN: &str = r#"https://outlook\.office(365)?\.com/owa/calendar/[^\s"'<>]+?/calendar\.ics"#;
const PUBLISH_GUIDE: &str = "Timebridge: let's publish your calendar so meetings can fill your Other hours.
1. Sign in to Outlook if it asks.
2. Under “Publish a calendar”, choose Calendar, then “Can view titles and locations”, and press Publish.
3. That's it. Timebridge picks up the link and closes this window. (Already published? It closes as soon as the links show.)";

/// Runs the helper in find mode on Outlook's sharing settings and returns the ICS link.
fn run_find_ics_window() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let helper = exe.with_file_name(if cfg!(windows) { "timebridge-login.exe" } else { "timebridge-login" });
    let out = std::process::Command::new(&helper)
        .args(["--title", "Publish your Outlook calendar", "--url", OUTLOOK_SHARING, "--find", ICS_PATTERN, "--guide", PUBLISH_GUIDE])
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|e| format!("couldn't start {}: {e}", helper.display()))?;
    let link = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if link.is_empty() { Err("Outlook window closed before the calendar link showed up".into()) } else { Ok(link) }
}

/// Runs `timebridge-login` (next to this executable) and returns the cookie header it prints.
fn run_login_window(site: Site, settings: &Settings) -> Result<String, ApiError> {
    let exe = std::env::current_exe().map_err(|e| ApiError::Other(e.to_string()))?;
    let helper = exe.with_file_name(if cfg!(windows) { "timebridge-login.exe" } else { "timebridge-login" });
    let mut cmd = std::process::Command::new(&helper);
    cmd.arg("--title").arg(format!("Sign in to {}", site.name()));
    match site {
        Site::Odoo => {
            let base = settings.odoo_url.trim_end_matches('/');
            cmd.args(["--url", &format!("{base}/web/login")])
                .args(["--done-prefix", &format!("{base}/")])
                .args(["--reject", "/web/login", "--reject", "/auth_oauth", "--reject", "/web/signup", "--reject", "/web/reset_password"])
                .args(["--cookie-url", &format!("{base}/web")]);
        }
        Site::MediaOcean => {
            let base = settings.mediaocean_url.trim_end_matches('/');
            // Open the Time app itself: MediaOcean only sets the `x-mo-context` cookie (which the
            // timesheet API needs) once an app has loaded in the portal.
            cmd.args(["--url", &format!("{base}/viewport-home/#osAppId=rod-time&osPspId=rod-time&route=time/display/myTimesheets/All")])
                .args(["--done-prefix", &format!("{base}/viewport-home")])
                .args(["--reject", "login"])
                .args(["--require-cookie", "x-mo-context", "--settle-ms", "2000"])
                .args(["--probe", &format!("{base}/rodick-services/timesheet/initial?indicator=1&overrideCreateTsFromPrior=&overrideDefaultTsDisplay=")])
                .args(["--cookie-url", &format!("{base}/rodick-services/")]);
        }
    }
    let out = cmd
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|e| ApiError::Other(format!("couldn't start {}: {e}", helper.display())))?;
    let cookie = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if cookie.is_empty() { Err(ApiError::Other("sign-in window closed before signing in".into())) } else { Ok(cookie) }
}
