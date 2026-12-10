use super::*;

fn d(s: &str) -> NaiveDate { NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap() }

/// Shapes copied from real `/timesheet/display` responses.
fn not_started_week() -> Period {
    Period::from_display(&json!({
        "timesheetDetail": { "status": 2, "version": "0", "periodNumber": 53, "lastTimelineRowNumber": 0 },
        "timesheetDates": { "date": ["20261123","20261124","20261125","20261126","20261127","20261128","20261129"] },
        "timelineDetail": [{ "timeType": "E", "clientCode": null, "rowNumber": 1, "isRealTimeline": "N",
                              "hoursList": { "hours": [0,0,0,0,0,0,0] } }]
    }))
    .unwrap()
}

fn odoo() -> BTreeMap<NaiveDate, f64> {
    BTreeMap::from([(d("2026-11-23"), 8.0), (d("2026-11-24"), 8.5), (d("2026-11-25"), 10.5)])
}

#[test]
fn blank_placeholder_rows_are_dropped() {
    let p = not_started_week();
    assert_eq!(p.number, 53);
    assert_eq!(p.dates.len(), 7);
    assert!(p.rows.is_empty());
    assert_eq!(p.status(), Status::NotStarted);
}

#[test]
fn other_hours_come_out_of_the_odoo_total() {
    let line = Line::default();
    let p = not_started_week();
    let want = desired_hours(&p, &line, &odoo(), |day| if day == d("2026-11-24") { 2.0 } else { 1.0 });
    assert_eq!(want["HE"], vec![700, 650, 950, 0, 0, 0, 0]);
    assert_eq!(want["HJ"], vec![100, 200, 100, 0, 0, 0, 0]);
}

#[test]
fn other_never_exceeds_the_day() {
    let line = Line::default();
    let p = not_started_week();
    let want = desired_hours(&p, &line, &odoo(), |_| 99.0);
    assert_eq!(want["HE"], vec![0; 7]);
    assert_eq!(want["HJ"][1], 850);
}

#[test]
fn upload_adds_new_rows_after_the_last_row() {
    let line = Line::default();
    let p = not_started_week();
    let want = desired_hours(&p, &line, &odoo(), |_| 1.0);
    let body = build_upload(&p, &line, "DBUNI", &want, false);
    let rows = body["timelineDetail"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["workCode"], "HE");
    assert_eq!(rows[0]["rowNumber"], 1);
    assert_eq!(rows[1]["rowNumber"], 2);
    assert_eq!(rows[0]["isModified"], "Y");
    assert_eq!(body["timesheetHeaderRequest"]["action"], "1");
    assert_eq!(body["timesheetHeaderRequest"]["periodEndDate"], "20261129");
    assert_eq!(body["timesheetTrailerRequest"]["version"], "0");
}

#[test]
fn upload_updates_our_rows_and_keeps_foreign_ones() {
    let line = Line::default();
    let p = Period::from_display(&json!({
        "timesheetDetail": { "status": 4, "version": "3", "periodNumber": 53, "lastTimelineRowNumber": 3 },
        "timesheetDates": { "date": ["20261123","20261124","20261125"] },
        "timelineDetail": [
            { "timeType": "N", "clientCode": "6CD", "productCode": "18", "jobCode": "Y001", "workCode": "HE",
              "rowNumber": 1, "timeEntryIdList": ["x"], "hoursList": { "hours": [800, 0, 0] } },
            { "timeType": "N", "nonClientCode": "HOL", "workCode": null,
              "rowNumber": 3, "hoursList": { "hours": [0, 800, 0] } },
        ]
    }))
    .unwrap();
    let want = desired_hours(&p, &line, &odoo(), |_| 0.0);
    let body = build_upload(&p, &line, "DBUNI", &want, true);
    let rows = body["timelineDetail"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "HJ is all zero so it is not added");
    assert_eq!(rows[0]["hoursList"]["hours"], json!([800, 850, 1050]));
    assert_eq!(rows[0]["timeEntryIdList"], json!(["x"]));
    assert_eq!(rows[1]["nonClientCode"], "HOL");
    assert_eq!(rows[1]["isModified"], "N");
    assert_eq!(body["timesheetHeaderRequest"]["action"], "2");
    assert_eq!(p.total_hours(), vec![800, 800, 0]);
    assert_eq!(changes(&p, &line, &want).len(), 1);
}

#[test]
fn upload_errors_are_collected() {
    let resp = json!({ "timesheetUploadResponse": {
        "timesheetHeaderResponse": { "errorMessage": ["Timesheet locked"] },
        "timelineDetailResponse": [{ "index": "2", "errorMessage": ["Job closed"] }]
    }});
    assert_eq!(upload_errors(&resp), vec!["Timesheet locked".to_owned(), "row \"2\": Job closed".to_owned()]);
    assert!(upload_errors(&json!({ "timesheetUploadResponse": {} })).is_empty());
}
