//! Sample data for the headless `demo` scene (`--scene demo`), shaped like real responses.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use serde_json::json;

use crate::app::State;
use crate::api::OdooLine;
use crate::model::Period;

fn d(s: &str) -> NaiveDate { NaiveDate::parse_from_str(s, "%Y-%m-%d").expect("date") }

fn period(number: i64, status: i64, dates: &[&str], rows: serde_json::Value) -> Period {
    Period::from_display(&json!({
        "timesheetDetail": { "status": status, "version": "1", "periodNumber": number, "lastTimelineRowNumber": 2 },
        "timesheetDates": { "date": dates.iter().map(|s| s.replace('-', "")).collect::<Vec<_>>() },
        "timelineDetail": rows,
    }))
    .expect("sample period")
}

fn row(wc: &str, hours: &[i64]) -> serde_json::Value {
    json!({ "timeType": "N", "clientCode": "6CD", "productCode": "18", "jobCode": "Y001", "workCode": wc,
            "officeCode": "01", "officeName": "Choreograph", "rowNumber": if wc == "HE" { 1 } else { 2 },
            "hoursList": { "hours": hours } })
}

pub fn load(s: &mut State) {
    let hours: BTreeMap<NaiveDate, f64> = [
        ("2026-11-02", 0.0), ("2026-11-03", 10.0), ("2026-11-04", 9.0), ("2026-11-05", 8.0), ("2026-11-06", 8.0),
        ("2026-11-09", 6.0), ("2026-11-12", 9.0), ("2026-11-13", 8.0),
        ("2026-11-16", 8.0), ("2026-11-17", 9.0), ("2026-11-18", 8.0), ("2026-11-19", 10.0), ("2026-11-20", 3.0),
        ("2026-11-23", 8.0), ("2026-11-24", 8.5), ("2026-11-25", 10.5), ("2026-11-26", 11.0), ("2026-11-27", 9.0),
        ("2026-11-30", 8.0),
    ]
    .into_iter()
    .map(|(k, v)| (d(k), v))
    .collect();
    let week = |start: &str, n: i64| -> Vec<String> {
        (0..n).map(|i| (d(start) + chrono::Days::new(i as u64)).to_string()).collect()
    };
    let w1 = week("2026-11-01", 8);
    let w2 = week("2026-11-09", 7);
    let w3 = week("2026-11-16", 7);
    let w4 = week("2026-11-23", 7);
    let periods = vec![
        period(50, 5, &w1.iter().map(String::as_str).collect::<Vec<_>>(), json!([row("HE", &[0, 0, 800, 700, 700, 600, 0, 0]), row("HJ", &[0, 0, 200, 200, 100, 200, 0, 0])])),
        period(51, 4, &w2.iter().map(String::as_str).collect::<Vec<_>>(), json!([row("HE", &[500, 0, 0, 0, 0, 0, 0]), row("HJ", &[100, 0, 0, 0, 0, 0, 0])])),
        period(52, 2, &w3.iter().map(String::as_str).collect::<Vec<_>>(), json!([])),
        period(53, 2, &w4.iter().map(String::as_str).collect::<Vec<_>>(), json!([])),
        period(54, 2, &["2026-11-30"], json!([])),
    ];
    // Weeks already invoiced in Odoo are locked there.
    let lines = hours
        .into_iter()
        .filter(|(_, h)| *h > 0.0)
        .enumerate()
        .map(|(i, (date, h))| {
            let line = OdooLine { id: i as i64 + 1, date, hours: h, project_id: 65, task_id: Some(615), name: "/".into(), readonly: date < d("2026-11-09") };
            (date, vec![line])
        })
        .collect();
    s.show_sample(periods, lines, d("2026-11-01"));
}

/// `--scene calendar`: the demo with a connected meetings calendar and its settings open.
pub fn load_calendar(s: &mut State) {
    load(s);
    s.calendar = crate::app::Cal::Ready;
    s.calendar_open = true;
    s.settings.meetings.ignore = vec!["Coffee".into()];
    s.calendar_ignore = rune::TextEdit::new("Coffee");
    s.meetings = [
        ("2026-11-09", 1.5), ("2026-11-12", 2.25), ("2026-11-13", 0.5),
        ("2026-11-16", 2.25), ("2026-11-17", 1.25), ("2026-11-18", 1.25), ("2026-11-19", 2.5), ("2026-11-20", 0.75),
    ]
    .into_iter()
    .map(|(k, v)| (d(k), v))
    .collect();
    s.refill_from_rules();
}

/// `--scene calendar-setup`: the meetings panel before a calendar is connected.
pub fn load_calendar_setup(s: &mut State) {
    load(s);
    s.calendar_open = true;
}

/// `--scene line-setup`: someone with two jobs picking the line their hours go to.
pub fn load_line_setup(s: &mut State) {
    load(s);
    if let Some(p) = s.periods.first_mut() {
        p.rows.push(json!({ "timeType": "N", "clientCode": "4QX", "productCode": "02", "jobCode": "K210", "workCode": "DV",
                            "officeCode": "01", "officeName": "Choreograph", "rowNumber": 3, "hoursList": { "hours": [0, 400, 400, 0, 0, 0, 0] } }));
    }
    s.settings.line_confirmed = false;
    s.toggle_line_panel();
}

/// `--scene line-needed`: signed in, but no line chosen yet.
pub fn load_line_needed(s: &mut State) {
    load(s);
    s.settings.line_confirmed = false;
}

/// `--scene refreshing`: a month shown from the cache while its fresh copy loads.
pub fn load_refreshing(s: &mut State) {
    load(s);
    s.refreshing = true;
}

/// `--scene loading`: a month switch in progress.
pub fn load_loading(s: &mut State) {
    load(s);
    s.shift_month(1);
}
