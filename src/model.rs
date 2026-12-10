//! Pure timesheet logic: MediaOcean periods, the hours we want on them, and the upload payload.
//! No I/O here, so it is unit-tested directly.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The MediaOcean line(s) Odoo time lands on. `main_work_code` gets Odoo hours minus "other";
/// `other_work_code` gets the hours you pick per day (meetings etc.).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Line {
    pub time_type: String,
    pub client_code: String,
    pub product_code: String,
    pub job_code: String,
    pub office_code: String,
    pub office_name: String,
    pub main_work_code: String,
    pub main_label: String,
    pub other_work_code: String,
    pub other_label: String,
}

/// Before you pick a line: no account yet, and the work codes most people book to.
impl Default for Line {
    fn default() -> Self {
        Self {
            time_type: "N".into(),
            client_code: String::new(),
            product_code: String::new(),
            job_code: String::new(),
            office_code: String::new(),
            office_name: String::new(),
            main_work_code: "HE".into(),
            main_label: "Coding".into(),
            other_work_code: "HJ".into(),
            other_label: "Other".into(),
        }
    }
}

impl Line {
    /// Takes the account from `a`, keeping this line's work codes and labels.
    pub fn with_account(&self, a: &Account) -> Self {
        Self {
            time_type: a.time_type.clone(),
            client_code: a.client_code.clone(),
            product_code: a.product_code.clone(),
            job_code: a.job_code.clone(),
            office_code: a.office_code.clone(),
            office_name: a.office_name.clone(),
            ..self.clone()
        }
    }

    pub fn same_account(&self, a: &Account) -> bool {
        self.client_code == a.client_code && self.product_code == a.product_code && self.job_code == a.job_code
    }

    /// Why this line can't be saved to, if it can't.
    pub fn problem(&self) -> Option<&'static str> {
        if self.client_code.is_empty() || self.product_code.is_empty() || self.job_code.is_empty() {
            Some("Fill in the client, product and job codes")
        } else if self.main_work_code.is_empty() || self.other_work_code.is_empty() {
            Some("Fill in both work codes")
        } else if self.main_work_code == self.other_work_code {
            Some("Coding and Other need different work codes")
        } else {
            None
        }
    }
}

/// A client/product/job line found on your timesheets, with the work codes booked to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub time_type: String,
    pub client_code: String,
    pub client_name: Option<String>,
    pub product_code: String,
    pub job_code: String,
    pub job_name: Option<String>,
    pub office_code: String,
    pub office_name: String,
    /// Work code, its name if MediaOcean sent one, and hours (×100) booked, most used first.
    pub work_codes: Vec<(String, Option<String>, i64)>,
    /// Hours (×100) on every work code.
    pub total: i64,
}

impl Account {
    pub fn has_work_code(&self, code: &str) -> bool { self.work_codes.iter().any(|(c, _, _)| c == code) }
}

/// Every client line on these periods, most hours first. Non-client time (holidays etc.) is left out.
pub fn accounts(periods: &[Period]) -> Vec<Account> {
    let mut found: Vec<Account> = Vec::new();
    for p in periods {
        for r in &p.rows {
            let (Some(client), Some(product), Some(job)) = (str_of(r, "clientCode"), str_of(r, "productCode"), str_of(r, "jobCode")) else {
                continue;
            };
            let idx = match found.iter().position(|a| a.client_code == client && a.product_code == product && a.job_code == job) {
                Some(i) => i,
                None => {
                    found.push(Account {
                        time_type: str_of(r, "timeType").map(|t| t[..1].to_owned()).unwrap_or_else(|| "N".into()),
                        client_code: client,
                        client_name: str_of(r, "clientName"),
                        product_code: product,
                        job_code: job,
                        job_name: str_of(r, "jobName"),
                        office_code: str_of(r, "officeCode").unwrap_or_default(),
                        office_name: str_of(r, "officeName").unwrap_or_default(),
                        work_codes: Vec::new(),
                        total: 0,
                    });
                    found.len() - 1
                }
            };
            let a = &mut found[idx];
            let hours: i64 = row_hours(r, p.dates.len()).iter().sum();
            a.total += hours;
            if let Some(wc) = str_of(r, "workCode") {
                match a.work_codes.iter_mut().find(|(c, _, _)| *c == wc) {
                    Some(entry) => entry.2 += hours,
                    None => a.work_codes.push((wc, str_of(r, "workCodeName"), hours)),
                }
            }
        }
    }
    for a in &mut found { a.work_codes.sort_by(|x, y| y.2.cmp(&x.2)); }
    found.sort_by(|x, y| y.total.cmp(&x.total));
    found
}

/// MediaOcean timesheet status codes (`TIMESHEET_DISPLAY_STATUS` in the Aura Time bundle).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    NotStarted,
    Overdue,
    InProgress,
    Submitted,
    Approved,
    Rejected,
    PartApproved,
    Other(i64),
}

impl Status {
    pub fn from_code(code: i64) -> Self {
        match code {
            2 => Self::NotStarted,
            3 => Self::Overdue,
            4 => Self::InProgress,
            5 => Self::Submitted,
            6 => Self::Approved,
            7 => Self::Rejected,
            8 => Self::PartApproved,
            n => Self::Other(n),
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::NotStarted => "Not started",
            Self::Overdue => "Overdue",
            Self::InProgress => "In progress",
            Self::Submitted => "Submitted",
            Self::Approved => "Approved",
            Self::Rejected => "Rejected",
            Self::PartApproved => "Part approved",
            Self::Other(_) => "Unknown",
        }
    }
    /// Only these can be saved or submitted; submitted and approved weeks are left alone.
    pub fn editable(self) -> bool {
        matches!(self, Self::NotStarted | Self::Overdue | Self::InProgress | Self::Rejected)
    }
}

/// One MediaOcean timesheet period (a week, cut at month boundaries).
#[derive(Clone, Debug)]
pub struct Period {
    pub number: i64,
    pub dates: Vec<NaiveDate>,
    pub status_code: i64,
    pub version: Value,
    pub last_row: i64,
    /// Raw `timelineDetail` rows that carry an account (blank placeholder rows dropped).
    pub rows: Vec<Value>,
}

impl Period {
    pub fn from_display(d: &Value) -> Result<Self, String> {
        let detail = &d["timesheetDetail"];
        let dates = d["timesheetDates"]["date"]
            .as_array()
            .ok_or("display response has no dates")?
            .iter()
            .map(|v| parse_mo_date(v.as_str().unwrap_or_default()))
            .collect::<Result<Vec<_>, _>>()?;
        let rows = d["timelineDetail"]
            .as_array()
            .map(|rows| {
                rows.iter()
                    .filter(|r| str_of(r, "clientCode").is_some() || str_of(r, "nonClientCode").is_some())
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            number: detail["periodNumber"].as_i64().unwrap_or_default(),
            dates,
            status_code: detail["status"].as_i64().unwrap_or_default(),
            version: detail["version"].clone(),
            last_row: detail["lastTimelineRowNumber"].as_i64().unwrap_or_default(),
            rows,
        })
    }

    pub fn status(&self) -> Status { Status::from_code(self.status_code) }

    /// Current hours (×100) on our account for one work code, per day.
    pub fn hours_for(&self, line: &Line, work_code: &str) -> Vec<i64> {
        self.rows
            .iter()
            .find(|r| is_our_row(r, line) && str_of(r, "workCode").as_deref() == Some(work_code))
            .map(|r| row_hours(r, self.dates.len()))
            .unwrap_or_else(|| vec![0; self.dates.len()])
    }

    /// Total hours (×100) on every line, per day.
    pub fn total_hours(&self) -> Vec<i64> {
        let mut total = vec![0; self.dates.len()];
        for r in &self.rows {
            for (t, h) in total.iter_mut().zip(row_hours(r, self.dates.len())) { *t += h; }
        }
        total
    }
}

pub fn parse_mo_date(s: &str) -> Result<NaiveDate, String> {
    NaiveDate::parse_from_str(s, "%Y%m%d").map_err(|e| format!("bad date {s:?}: {e}"))
}

pub fn mo_date(d: NaiveDate) -> String { d.format("%Y%m%d").to_string() }

/// MediaOcean stores hours ×100.
pub fn to_centi(hours: f64) -> i64 { (hours * 100.0).round() as i64 }

fn str_of(v: &Value, key: &str) -> Option<String> {
    v[key].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

fn row_hours(r: &Value, len: usize) -> Vec<i64> {
    let mut hours: Vec<i64> = r["hoursList"]["hours"]
        .as_array()
        .map(|a| a.iter().map(|h| h.as_i64().or_else(|| h.as_f64().map(|f| f as i64)).unwrap_or(0)).collect())
        .unwrap_or_default();
    hours.resize(len, 0);
    hours
}

fn is_our_row(r: &Value, line: &Line) -> bool {
    str_of(r, "clientCode").as_deref() == Some(&line.client_code)
        && str_of(r, "productCode").as_deref() == Some(&line.product_code)
        && str_of(r, "jobCode").as_deref() == Some(&line.job_code)
}

/// Hours (×100) per work code for one period. Built from Odoo totals and the per-day "other" hours.
pub fn desired_hours(
    period: &Period,
    line: &Line,
    odoo: &BTreeMap<NaiveDate, f64>,
    other: impl Fn(NaiveDate) -> f64,
) -> BTreeMap<String, Vec<i64>> {
    let mut main = Vec::with_capacity(period.dates.len());
    let mut oth = Vec::with_capacity(period.dates.len());
    for d in &period.dates {
        let total = odoo.get(d).copied().unwrap_or(0.0);
        let o = other(*d).clamp(0.0, total);
        main.push(to_centi(total - o));
        oth.push(to_centi(o));
    }
    BTreeMap::from([(line.main_work_code.clone(), main), (line.other_work_code.clone(), oth)])
}

/// Work codes whose hours a push would change.
pub fn changes(period: &Period, line: &Line, desired: &BTreeMap<String, Vec<i64>>) -> Vec<String> {
    desired.iter().filter(|(wc, after)| period.hours_for(line, wc) != **after).map(|(wc, _)| wc.clone()).collect()
}

pub const ACTION_SAVE: &str = "1";
pub const ACTION_SUBMIT: &str = "2";

/// The `/rodick-services/timesheet/upload` body, mirroring what the Aura Time page sends on Save
/// (action "1") or Submit (action "2"). Other lines already on the timesheet are sent back as is.
pub fn build_upload(
    period: &Period,
    line: &Line,
    person_code: &str,
    desired: &BTreeMap<String, Vec<i64>>,
    submit: bool,
) -> Value {
    let mut remaining = desired.clone();
    let mut timelines = Vec::new();
    let mut next_row = period.last_row.max(period.rows.iter().filter_map(|r| r["rowNumber"].as_i64()).max().unwrap_or(0)) + 1;

    for r in &period.rows {
        let wc = str_of(r, "workCode").unwrap_or_default();
        let current = row_hours(r, period.dates.len());
        let (hours, modified) = match (is_our_row(r, line), remaining.remove(&wc)) {
            (true, Some(want)) => { let m = want != current; (want, m) }
            _ => (current, false),
        };
        timelines.push(timeline(r, r["rowNumber"].as_i64().unwrap_or(next_row), hours, modified));
    }
    for (wc, hours) in remaining {
        if hours.iter().all(|h| *h == 0) { continue; }
        let r = json!({
            "timeType": line.time_type, "clientCode": line.client_code, "productCode": line.product_code,
            "jobCode": line.job_code, "workCode": wc, "officeCode": line.office_code, "officeName": line.office_name,
        });
        timelines.push(timeline(&r, next_row, hours, true));
        next_row += 1;
    }

    json!({
        "timesheetHeaderRequest": {
            "personCode": person_code,
            "date": period.dates.iter().map(|d| mo_date(*d)).collect::<Vec<_>>(),
            "periodEndDate": period.dates.last().map(|d| mo_date(*d)),
            "actionType": "2",
            "action": if submit { ACTION_SUBMIT } else { ACTION_SAVE },
            "isBackupApprover": "N",
            "index": 1,
            "currentStatus": period.status_code,
        },
        "timelineDetail": timelines,
        "timesheetTrailerRequest": { "version": period.version },
    })
}

fn timeline(r: &Value, row: i64, hours: Vec<i64>, modified: bool) -> Value {
    let s = |k: &str| str_of(r, k).map(Value::from).unwrap_or(Value::Null);
    let mut t = json!({
        "timeType": str_of(r, "timeType").map(|t| t[..1].to_owned()).unwrap_or_else(|| "N".into()),
        "clientCode": s("clientCode"), "clientId": r["clientId"].clone(),
        "nonClientCode": s("nonClientCode"), "nonClientId": r["nonClientId"].clone(),
        "productCode": s("productCode"), "productId": r["productId"].clone(),
        "jobCode": s("jobCode"), "jobId": r["jobId"].clone(),
        "workCode": s("workCode"), "workCodeId": r["workCodeId"].clone(),
        "officeCode": s("officeCode"), "officeName": s("officeName"),
        "rowNumber": row, "index": row,
        "isModified": if modified { "Y" } else { "N" },
        "timeEntryIdList": r.get("timeEntryIdList").cloned().unwrap_or_else(|| json!([])),
        "timeEntryVersionList": r.get("timeEntryVersionList").cloned().unwrap_or_else(|| json!([])),
        "hoursList": { "hours": hours },
        "itemList": { "itemDetail": [] },
    });
    if let Some(n) = str_of(r, "narrative") { t["narrative"] = n.into(); }
    t
}

/// Error messages from an upload response; empty means MediaOcean accepted it.
pub fn upload_errors(resp: &Value) -> Vec<String> {
    let u = &resp["timesheetUploadResponse"];
    if u.is_null() {
        return vec![format!("unexpected response: {}", truncate(&resp.to_string(), 200))];
    }
    let msgs = |v: &Value| -> Vec<String> {
        v.as_array().map(|a| a.iter().filter_map(|m| m.as_str().map(str::to_owned)).collect()).unwrap_or_default()
    };
    let mut out = msgs(&u["timesheetHeaderResponse"]["errorMessage"]);
    out.extend(msgs(&u["timesheetTrailerResponse"]["errorMessage"]));
    for t in u["timelineDetailResponse"].as_array().into_iter().flatten() {
        for m in msgs(&t["errorMessage"]) { out.push(format!("row {}: {m}", t["index"])); }
    }
    out
}

pub fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_owned() } else { s.chars().take(n).collect::<String>() + "…" }
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;
