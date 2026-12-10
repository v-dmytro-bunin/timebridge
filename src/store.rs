//! Persistence: settings as JSON in the OS config dir, session cookies in the OS keychain
//! (macOS Keychain, Windows Credential Manager, Secret Service on Linux) via `rune::credentials`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::calendar::MeetingRules;
use crate::model::Line;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub odoo_url: String,
    pub mediaocean_url: String,
    /// Filled in from MediaOcean after sign-in.
    pub person_code: Option<String>,
    /// Saved under a new key: the old single-account `line` is ignored and found again.
    #[serde(rename = "mediaocean_line")]
    pub line: Line,
    /// You confirmed `line` (or it was found on your timesheets). Saving is off until then, so
    /// hours never land on someone else's job.
    pub line_confirmed: bool,
    /// "Other" hours a day gets until you change it.
    pub default_other: f64,
    /// Days with fewer Odoo hours than this get no default "other" time.
    pub min_day_for_default: f64,
    /// "Other" hours you picked, by ISO date. Wins over the default and over MediaOcean.
    pub other: BTreeMap<String, f64>,
    /// Which calendar events count as meetings ("other" time).
    pub meetings: MeetingRules,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            odoo_url: "https://metosin.sprintit.fi".into(),
            mediaocean_url: "https://go.mediaocean.com".into(),
            person_code: None,
            line: Line::default(),
            line_confirmed: false,
            default_other: 1.0,
            min_day_for_default: 4.0,
            other: BTreeMap::new(),
            meetings: MeetingRules::default(),
        }
    }
}

fn settings_path() -> Option<PathBuf> { dirs::config_dir().map(|d| d.join("timebridge").join("settings.json")) }

impl Settings {
    pub fn load() -> Self {
        settings_path()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Writes on a background thread so handlers never touch the disk.
    pub fn save_in_background(&self) {
        let json = match serde_json::to_vec_pretty(self) { Ok(j) => j, Err(_) => return };
        std::thread::spawn(move || {
            let Some(path) = settings_path() else { return };
            if let Some(dir) = path.parent() { let _ = std::fs::create_dir_all(dir); }
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() { let _ = std::fs::rename(tmp, path); }
        });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Site {
    Odoo,
    MediaOcean,
}

impl Site {
    pub fn name(self) -> &'static str {
        match self {
            Site::Odoo => "Odoo",
            Site::MediaOcean => "MediaOcean",
        }
    }
    fn service(self) -> &'static str {
        match self {
            Site::Odoo => "timebridge.odoo.session",
            Site::MediaOcean => "timebridge.mediaocean.session",
        }
    }
}

pub fn read_cookie(site: Site) -> Option<String> {
    let cred = rune::credentials::Credentials::system().read(site.service()).ok()??;
    String::from_utf8(cred.secret().to_vec()).ok().filter(|s| !s.is_empty())
}

pub fn write_cookie(site: Site, cookie: &str) -> Result<(), String> {
    rune::credentials::Credentials::system()
        .write(site.service(), "session", cookie.as_bytes())
        .map_err(|e| format!("keychain: {e:?}"))
}

pub fn forget_cookie(site: Site) { let _ = rune::credentials::Credentials::system().delete(site.service()); }

// The published calendar link works without signing in, so it's a secret: keep it in the keychain.
const CALENDAR_SERVICE: &str = "timebridge.calendar.url";

pub fn read_calendar_url() -> Option<String> {
    let cred = rune::credentials::Credentials::system().read(CALENDAR_SERVICE).ok()??;
    String::from_utf8(cred.secret().to_vec()).ok().filter(|s| !s.is_empty())
}

pub fn write_calendar_url(url: &str) -> Result<(), String> {
    rune::credentials::Credentials::system()
        .write(CALENDAR_SERVICE, "ics", url.as_bytes())
        .map_err(|e| format!("keychain: {e:?}"))
}

pub fn forget_calendar_url() { let _ = rune::credentials::Credentials::system().delete(CALENDAR_SERVICE); }
