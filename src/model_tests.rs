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

/// Coding on `HE` and Other on `HJ`, each on its own product of the same client and job.
fn line_on(main_product: &str, other_product: &str) -> Line {
    let b = |product: &str, wc: &str| Booking {
        time_type: "N".into(), client_code: "6CD".into(), product_code: product.into(), job_code: "Y001".into(),
        work_code: wc.into(), ..Booking::default()
    };
    Line { main: b(main_product, "HE"), other: b(other_product, "HJ"), ..Line::default() }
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
    let p = not_started_week();
    let want = desired_hours(&p, &odoo(), |day| if day == d("2026-11-24") { 2.0 } else { 1.0 });
    assert_eq!(want.main, vec![700, 650, 950, 0, 0, 0, 0]);
    assert_eq!(want.other, vec![100, 200, 100, 0, 0, 0, 0]);
}

#[test]
fn other_never_exceeds_the_day() {
    let p = not_started_week();
    let want = desired_hours(&p, &odoo(), |_| 99.0);
    assert_eq!(want.main, vec![0; 7]);
    assert_eq!(want.other[1], 850);
}

#[test]
fn upload_adds_new_rows_after_the_last_row() {
    let line = line_on("18", "18");
    let p = not_started_week();
    let want = desired_hours(&p, &odoo(), |_| 1.0);
    let body = build_upload(&p, &line, "PERSON", &want, false);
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
    let line = line_on("18", "18");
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
    let want = desired_hours(&p, &odoo(), |_| 0.0);
    let body = build_upload(&p, &line, "PERSON", &want, true);
    let rows = body["timelineDetail"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "HJ is all zero so it is not added");
    assert_eq!(rows[0]["hoursList"]["hours"], json!([800, 850, 1050]));
    assert_eq!(rows[0]["timeEntryIdList"], json!(["x"]));
    assert_eq!(rows[1]["nonClientCode"], "HOL");
    assert_eq!(rows[1]["isModified"], "N");
    assert_eq!(body["timesheetHeaderRequest"]["action"], "2");
    assert_eq!(p.total_hours(), vec![800, 800, 0]);
    assert_eq!(changes(&p, &line, &want), 1);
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

/// Coding and Other on different products, as on some people's timesheets.
fn split_week() -> Period {
    let row = |n: i64, product: &str, wc: &str, h: [i64; 3]| {
        json!({ "timeType": "N", "clientCode": "6CD", "clientId": 11, "productCode": product, "productId": 20 + n,
                "jobCode": "Y001", "jobId": 33, "workCode": wc, "workCodeId": 40 + n, "officeCode": "01", "officeName": "Office",
                "rowNumber": n, "hoursList": { "hours": h } })
    };
    Period::from_display(&json!({
        "timesheetDetail": { "status": 4, "version": "2", "periodNumber": 55, "lastTimelineRowNumber": 3 },
        "timesheetDates": { "date": ["20261123","20261124","20261125"] },
        "timelineDetail": [
            row(1, "17", "HE", [0, 0, 0]),
            row(2, "18", "HJ", [100, 100, 100]),
            { "timeType": "H", "nonClientCode": "HOL", "workCode": "HO", "rowNumber": 3, "hoursList": { "hours": [0, 0, 800] } },
        ]
    }))
    .unwrap()
}

#[test]
fn coding_and_other_can_sit_on_different_products() {
    let p = split_week();
    let line = line_on("17", "18");
    let want = desired_hours(&p, &odoo(), |_| 1.0);
    assert_eq!(p.hours_for(&line.other), vec![100, 100, 100]);
    assert_eq!(changes(&p, &line, &want), 1, "only Coding differs");

    let body = build_upload(&p, &line, "PERSON", &want, false);
    let rows = body["timelineDetail"].as_array().unwrap();
    assert_eq!(rows.len(), 3, "both rows exist, so none are added");
    assert_eq!((rows[0]["productCode"].as_str(), rows[0]["workCode"].as_str()), (Some("17"), Some("HE")));
    assert_eq!(rows[0]["hoursList"]["hours"], json!([700, 750, 950]));
    assert_eq!(rows[0]["isModified"], "Y");
    assert_eq!(rows[1]["isModified"], "N");
}

#[test]
fn found_rows_carry_their_ids_for_new_rows() {
    let found = found_bookings(&[split_week()]);
    assert_eq!(found.len(), 2, "non-client time is left out");
    assert_eq!(found[0].booking.label(), "6CD · 18 · Y001 · HJ", "most hours first");
    let line = Line { main: found[1].booking.clone(), other: found[0].booking.clone(), ..Line::default() };
    assert_eq!(line.problem(), None);

    // A week without those rows gets them added, with MediaOcean's ids.
    let body = build_upload(&not_started_week(), &line, "PERSON", &desired_hours(&not_started_week(), &odoo(), |_| 1.0), false);
    let rows = body["timelineDetail"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!((rows[0]["productId"].clone(), rows[0]["workCodeId"].clone()), (json!(21), json!(41)));
    assert_eq!(rows[1]["clientId"], 11);
}

#[test]
fn a_line_needs_two_different_complete_rows() {
    assert!(Line::default().problem().is_some(), "no account picked yet");
    assert_eq!(line_on("17", "18").problem(), None);
    let mut same = line_on("18", "18");
    same.other.work_code = "HE".into();
    assert!(same.problem().is_some());
}
