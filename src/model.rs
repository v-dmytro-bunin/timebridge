//! Pure timesheet logic: MediaOcean periods, the hours we want on them, and the upload payload.
//! No I/O here, so it is unit-tested directly.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// One MediaOcean timesheet row: the account and work code hours are booked to.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Booking {
    pub time_type: String,
    pub client_code: String,
    pub product_code: String,
    pub job_code: String,
    pub work_code: String,
    pub office_code: String,
    pub office_name: String,
    /// MediaOcean's ids for the codes, copied from a row on your timesheets. A new row is sent
    /// with them, as the Aura Time page does.
    pub client_id: Value,
    pub product_id: Value,
    pub job_id: Value,
    pub work_code_id: Value,
}

impl Booking {
    fn with_work_code(work_code: &str) -> Self { Self { time_type: "N".into(), work_code: work_code.into(), ..Self::default() } }

    /// A client row with a work code; non-client time (holidays etc.) isn't a booking.
    fn from_row(r: &Value) -> Option<Self> {
        Some(Self {
            time_type: str_of(r, "timeType").map(|t| t[..1].to_owned()).unwrap_or_else(|| "N".into()),
            client_code: str_of(r, "clientCode")?,
            product_code: str_of(r, "productCode")?,
            job_code: str_of(r, "jobCode")?,
            work_code: str_of(r, "workCode")?,
            office_code: str_of(r, "officeCode").unwrap_or_default(),
            office_name: str_of(r, "officeName").unwrap_or_default(),
            client_id: r["clientId"].clone(),
            product_id: r["productId"].clone(),
            job_id: r["jobId"].clone(),
            work_code_id: r["workCodeId"].clone(),
        })
    }

    /// Same client, product, job and work code.
    pub fn same(&self, o: &Booking) -> bool {
        self.client_code == o.client_code && self.product_code == o.product_code && self.job_code == o.job_code && self.work_code == o.work_code
    }

    fn matches(&self, r: &Value) -> bool { Booking::from_row(r).is_some_and(|b| self.same(&b)) }

    /// "6CD · 18 · Y001 · HJ"
    pub fn label(&self) -> String { format!("{} · {} · {} · {}", self.client_code, self.product_code, self.job_code, self.work_code) }

    fn complete(&self) -> bool {
        [&self.client_code, &self.product_code, &self.job_code, &self.work_code].iter().all(|c| !c.is_empty())
    }
}

/// Where Odoo time lands in MediaOcean: Odoo hours minus "other" on `main`, the "other" hours
/// you pick per day on `other`. The two rows can be on different products or jobs.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Line {
    pub main: Booking,
    pub main_label: String,
    pub other: Booking,
    pub other_label: String,
}

/// Before you pick: no account yet, and the work codes most people book to.
impl Default for Line {
    fn default() -> Self {
        Self {
            main: Booking::with_work_code("HE"),
            main_label: "Coding".into(),
            other: Booking::with_work_code("HJ"),
            other_label: "Other".into(),
        }
    }
}

impl Line {
    /// Why hours can't be saved to this line, if they can't.
    pub fn problem(&self) -> Option<&'static str> {
        if !self.main.complete() || !self.other.complete() {
            Some("Fill in client, product, job and work code for both rows")
        } else if self.main.same(&self.other) {
            Some("Coding and Other need different rows")
        } else {
            None
        }
    }
}

/// A row found on your timesheets, with the names MediaOcean sent and hours booked to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub booking: Booking,
    pub client_name: Option<String>,
    pub job_name: Option<String>,
    pub work_code_name: Option<String>,
    /// Hours (×100) on the periods searched.
    pub total: i64,
}

/// Every client row on these periods, one per client/product/job/work code, most hours first.
pub fn found_bookings(periods: &[Period]) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    for p in periods {
        for r in &p.rows {
            let Some(b) = Booking::from_row(r) else { continue };
            let hours: i64 = row_hours(r, p.dates.len()).iter().sum();
            match found.iter_mut().find(|f| f.booking.same(&b)) {
                Some(f) => {
                    f.total += hours;
                    // Keep the first ids MediaOcean gave for this row.
                    for (mine, theirs) in [
                        (&mut f.booking.client_id, b.client_id),
                        (&mut f.booking.product_id, b.product_id),
                        (&mut f.booking.job_id, b.job_id),
                        (&mut f.booking.work_code_id, b.work_code_id),
                    ] {
                        if mine.is_null() { *mine = theirs; }
                    }
                }
                None => found.push(Found {
                    booking: b,
                    client_name: str_of(r, "clientName"),
                    job_name: str_of(r, "jobName"),
                    work_code_name: str_of(r, "workCodeName"),
                    total: hours,
                }),
            }
        }
    }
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
#[derive(Clone, Debug, PartialEq)]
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

    /// Current hours (×100) on one row, per day.
    pub fn hours_for(&self, booking: &Booking) -> Vec<i64> {
        self.rows
            .iter()
            .find(|r| booking.matches(r))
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

/// Hours (×100) per day for the two rows of a line.
#[derive(Clone, Debug, PartialEq)]
pub struct Desired {
    pub main: Vec<i64>,
    pub other: Vec<i64>,
}

/// One period's hours, from Odoo totals and the per-day "other" hours.
pub fn desired_hours(period: &Period, odoo: &BTreeMap<NaiveDate, f64>, other: impl Fn(NaiveDate) -> f64) -> Desired {
    let mut main = Vec::with_capacity(period.dates.len());
    let mut oth = Vec::with_capacity(period.dates.len());
    for d in &period.dates {
        let total = odoo.get(d).copied().unwrap_or(0.0);
        let o = other(*d).clamp(0.0, total);
        main.push(to_centi(total - o));
        oth.push(to_centi(o));
    }
    Desired { main, other: oth }
}

/// How many of the line's two rows a push would change.
pub fn changes(period: &Period, line: &Line, desired: &Desired) -> usize {
    usize::from(period.hours_for(&line.main) != desired.main) + usize::from(period.hours_for(&line.other) != desired.other)
}

pub const ACTION_SAVE: &str = "1";
pub const ACTION_SUBMIT: &str = "2";

/// The `/rodick-services/timesheet/upload` body, mirroring what the Aura Time page sends on Save
/// (action "1") or Submit (action "2"). Other lines already on the timesheet are sent back as is.
pub fn build_upload(period: &Period, line: &Line, person_code: &str, desired: &Desired, submit: bool) -> Value {
    let mut todo = vec![(&line.main, desired.main.clone()), (&line.other, desired.other.clone())];
    let mut timelines = Vec::new();
    let mut next_row = period.last_row.max(period.rows.iter().filter_map(|r| r["rowNumber"].as_i64()).max().unwrap_or(0)) + 1;

    for r in &period.rows {
        let current = row_hours(r, period.dates.len());
        let (hours, modified) = match todo.iter().position(|(b, _)| b.matches(r)) {
            Some(i) => {
                let (_, want) = todo.remove(i);
                let m = want != current;
                (want, m)
            }
            None => (current, false),
        };
        timelines.push(timeline(r, r["rowNumber"].as_i64().unwrap_or(next_row), hours, modified));
    }
    for (b, hours) in todo {
        if hours.iter().all(|h| *h == 0) { continue; }
        let r = json!({
            "timeType": b.time_type, "clientCode": b.client_code, "clientId": b.client_id,
            "productCode": b.product_code, "productId": b.product_id, "jobCode": b.job_code, "jobId": b.job_id,
            "workCode": b.work_code, "workCodeId": b.work_code_id, "officeCode": b.office_code, "officeName": b.office_name,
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
