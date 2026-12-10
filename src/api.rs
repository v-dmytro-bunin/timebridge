//! Blocking HTTP clients for Odoo (JSON-RPC) and MediaOcean (Aura Time's internal JSON endpoints).
//! Both authenticate with the session cookies captured by the sign-in window. Call these from a
//! background thread, never from a view or handler.

use std::collections::BTreeMap;
use std::time::Duration;

use chrono::NaiveDate;
use serde_json::{Value, json};

use crate::model::{Period, mo_date, truncate};

#[derive(Debug)]
pub enum ApiError {
    /// The session cookie is missing, expired or was refused: sign in again.
    SignedOut,
    Other(String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SignedOut => f.write_str("signed out"),
            Self::Other(m) => f.write_str(m),
        }
    }
}

type Result<T> = std::result::Result<T, ApiError>;

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        // A signed-out session answers with a redirect to the login page; surface it instead of following it.
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into()
}

fn post_json(url: &str, cookie: &str, body: &Value) -> Result<Value> {
    let mut resp = agent()
        .post(url)
        .header("Cookie", cookie)
        .header("Accept", "application/json")
        .send_json(body)
        .map_err(|e| ApiError::Other(format!("{url}: {e}")))?;
    read_json(url, &mut resp)
}

fn get_json(url: &str, cookie: &str) -> Result<Value> {
    let mut resp = agent()
        .get(url)
        .header("Cookie", cookie)
        .header("Accept", "application/json")
        .call()
        .map_err(|e| ApiError::Other(format!("{url}: {e}")))?;
    read_json(url, &mut resp)
}

fn read_json(url: &str, resp: &mut ureq::http::Response<ureq::Body>) -> Result<Value> {
    let status = resp.status().as_u16();
    if matches!(status, 301 | 302 | 303 | 307 | 308 | 401 | 403) {
        return Err(ApiError::SignedOut);
    }
    let text = resp.body_mut().read_to_string().map_err(|e| ApiError::Other(format!("{url}: {e}")))?;
    if status >= 400 {
        return Err(ApiError::Other(format!("{url}: HTTP {status} {}", truncate(&text, 160))));
    }
    // An HTML login page instead of JSON also means the session is gone.
    serde_json::from_str(&text).map_err(|_| ApiError::SignedOut)
}

// ---------------- Odoo ----------------

pub struct Odoo<'a> {
    pub base: &'a str,
    pub cookie: &'a str,
}

pub struct OdooUser {
    pub uid: i64,
    pub name: String,
}

impl Odoo<'_> {
    fn rpc(&self, path: &str, params: Value) -> Result<Value> {
        let body = json!({ "jsonrpc": "2.0", "method": "call", "params": params });
        let v = post_json(&format!("{}{path}", self.base), self.cookie, &body)?;
        if let Some(err) = v.get("error") {
            let name = err["data"]["name"].as_str().unwrap_or_default();
            if name.contains("SessionExpired") { return Err(ApiError::SignedOut); }
            return Err(ApiError::Other(format!("Odoo: {}", err["data"]["message"].as_str().unwrap_or("error"))));
        }
        Ok(v["result"].clone())
    }

    pub fn user(&self) -> Result<OdooUser> {
        let info = self.rpc("/web/session/get_session_info", json!({}))?;
        let uid = info["uid"].as_i64().ok_or(ApiError::SignedOut)?;
        let name = info["name"].as_str().or(info["username"].as_str()).unwrap_or("Odoo user").to_owned();
        Ok(OdooUser { uid, name })
    }

    fn call_kw(&self, method: &str, args: Value, kwargs: Value) -> Result<Value> {
        self.rpc(
            &format!("/web/dataset/call_kw/account.analytic.line/{method}"),
            json!({ "model": "account.analytic.line", "method": method, "args": args, "kwargs": kwargs }),
        )
    }

    /// Timesheet lines logged by `uid` between `from` and `to` inclusive, grouped by day.
    pub fn lines(&self, uid: i64, from: NaiveDate, to: NaiveDate) -> Result<BTreeMap<NaiveDate, Vec<OdooLine>>> {
        let v = self.call_kw(
            "search_read",
            json!([[["user_id", "=", uid], ["date", ">=", from.to_string()], ["date", "<=", to.to_string()]]]),
            json!({ "fields": LINE_FIELDS, "order": "date asc, id asc" }),
        )?;
        let mut by_day: BTreeMap<NaiveDate, Vec<OdooLine>> = BTreeMap::new();
        for l in v.as_array().into_iter().flatten().filter_map(OdooLine::from_json) {
            by_day.entry(l.date).or_default().push(l);
        }
        Ok(by_day)
    }

    /// Your most recent line, whose project and task new lines copy.
    pub fn latest_line(&self, uid: i64) -> Result<Option<OdooLine>> {
        let v = self.call_kw("search_read", json!([[["user_id", "=", uid], ["project_id", "!=", false]]]), json!({ "fields": LINE_FIELDS, "order": "date desc, id desc", "limit": 1 }))?;
        Ok(v.as_array().and_then(|a| a.first()).and_then(OdooLine::from_json))
    }

    /// Makes `day` add up to `hours`: edits the day's last line, creates one from `template` on an
    /// empty day, or deletes the day's only line when `hours` is 0. Refuses locked days.
    pub fn set_day(&self, day: NaiveDate, lines: &[OdooLine], hours: f64, template: Option<&OdooLine>) -> Result<()> {
        if lines.iter().any(|l| l.readonly) {
            return Err(ApiError::Other("Odoo: this day is locked (invoiced or validated)".into()));
        }
        let current: f64 = lines.iter().map(|l| l.hours).sum();
        if (current - hours).abs() < 1e-6 { return Ok(()); }
        match lines {
            [] => {
                let t = template.ok_or_else(|| ApiError::Other("Odoo: no earlier entry to copy the project and task from; add the first one in Odoo".into()))?;
                let mut vals = json!({ "date": day.to_string(), "unit_amount": hours, "name": t.name, "project_id": t.project_id });
                if let Some(task) = t.task_id { vals["task_id"] = json!(task); }
                self.call_kw("create", json!([vals]), json!({}))?;
            }
            [only] if hours == 0.0 => { self.call_kw("unlink", json!([[only.id]]), json!({}))?; }
            [.., last] => {
                let new_last = last.hours + hours - current;
                if new_last < 0.0 {
                    return Err(ApiError::Other("Odoo: this day has several entries; lower it in Odoo".into()));
                }
                self.call_kw("write", json!([[last.id], { "unit_amount": new_last }]), json!({}))?;
            }
        }
        Ok(())
    }
}

const LINE_FIELDS: [&str; 6] = ["date", "unit_amount", "project_id", "task_id", "name", "readonly_timesheet"];

/// One Odoo timesheet entry.
#[derive(Clone, Debug, PartialEq)]
pub struct OdooLine {
    pub id: i64,
    pub date: NaiveDate,
    pub hours: f64,
    pub project_id: i64,
    pub task_id: Option<i64>,
    pub name: String,
    /// Odoo won't let you edit it (invoiced, validated…).
    pub readonly: bool,
}

impl OdooLine {
    fn from_json(v: &Value) -> Option<OdooLine> {
        Some(OdooLine {
            id: v["id"].as_i64()?,
            date: NaiveDate::parse_from_str(v["date"].as_str()?, "%Y-%m-%d").ok()?,
            hours: v["unit_amount"].as_f64().unwrap_or(0.0),
            project_id: v["project_id"][0].as_i64()?,
            task_id: v["task_id"][0].as_i64(),
            name: v["name"].as_str().unwrap_or("/").to_owned(),
            readonly: v["readonly_timesheet"].as_bool().unwrap_or(false),
        })
    }
}

// ---------------- MediaOcean ----------------

pub struct MediaOcean<'a> {
    pub base: &'a str,
    pub cookie: &'a str,
}

impl MediaOcean<'_> {
    fn url(&self, path: &str) -> String { format!("{}/rodick-services/{path}", self.base) }

    /// Checks the session and returns your person code (e.g. "ABCDE") and display name.
    pub fn whoami(&self) -> Result<(String, String)> {
        let v = get_json(&self.url("timesheet/initial?indicator=1&overrideCreateTsFromPrior=&overrideDefaultTsDisplay="), self.cookie)?;
        if let Some(msg) = v["falinkException"]["message"].as_str() {
            // "No User or Permissions": signed in, but the session has no Time app context.
            return Err(ApiError::Other(format!("MediaOcean: {msg}. Sign out and sign in again.")));
        }
        let init = &v["timesheetInitialResponse"];
        let code = init["timesheetInitialDetail"]["personCode"].as_str().ok_or(ApiError::SignedOut)?.to_owned();
        let detail = &init["timesheetDetail"];
        let name = match (detail["firstName"].as_str(), detail["lastName"].as_str()) {
            (Some(f), Some(l)) => format!("{f} {l}"),
            _ => code.clone(),
        };
        Ok((code, name))
    }

    /// The period containing `day`.
    pub fn period(&self, person: &str, day: NaiveDate) -> Result<Period> {
        let v = post_json(&self.url("timesheet/display"), self.cookie, &json!({ "timesheetDate": mo_date(day), "personCode": person }))?;
        if let Some(msg) = v["falinkException"]["message"].as_str() {
            return Err(ApiError::Other(format!("MediaOcean: {msg}")));
        }
        let d = v.get("timesheetDisplayResponse").filter(|d| !d.is_null()).ok_or(ApiError::SignedOut)?;
        Period::from_display(d).map_err(ApiError::Other)
    }

    /// Every period overlapping `from..=to`, in order. Periods are weeks split at month ends, so
    /// their starts aren't known up front: ask for one day per 7 in parallel, then for the first
    /// day of any gap left, until every day in the range is covered.
    pub fn periods(&self, person: &str, from: NaiveDate, to: NaiveDate) -> Result<Vec<Period>> {
        let mut found: BTreeMap<NaiveDate, Period> = BTreeMap::new();
        let mut probes: Vec<NaiveDate> = from.iter_days().step_by(7).take_while(|d| *d <= to).collect();
        for _ in 0..4 {
            if probes.is_empty() { break; }
            let results: Vec<Result<Period>> = std::thread::scope(|scope| {
                let jobs: Vec<_> = probes.iter().map(|d| scope.spawn(move || self.period(person, *d))).collect();
                jobs.into_iter()
                    .map(|j| j.join().unwrap_or_else(|_| Err(ApiError::Other("MediaOcean: a request failed".into()))))
                    .collect()
            });
            for p in results {
                let p = p?;
                if let Some(first) = p.dates.first().copied() { found.entry(first).or_insert(p); }
            }
            let covered: std::collections::BTreeSet<NaiveDate> = found.values().flat_map(|p| p.dates.iter().copied()).collect();
            probes = from
                .iter_days()
                .take_while(|d| *d <= to)
                .filter(|d| !covered.contains(d) && (*d == from || d.pred_opt().is_some_and(|y| covered.contains(&y))))
                .collect();
        }
        Ok(found.into_values().collect())
    }

    pub fn upload(&self, body: &Value) -> Result<Value> { post_json(&self.url("timesheet/upload"), self.cookie, body) }
}
