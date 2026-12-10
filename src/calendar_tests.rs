use super::*;

fn d(s: &str) -> NaiveDate { NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap() }

const SAMPLE: &str = "BEGIN:VCALENDAR\r
BEGIN:VEVENT\r
UID:standup\r
SUMMARY:Daily stand\r
 up\r
DTSTART;TZID=UTC:20261207T090000\r
DTEND;TZID=UTC:20261207T093000\r
RRULE:FREQ=WEEKLY;UNTIL=20261231T000000Z;INTERVAL=1;BYDAY=MO,TU,WE,TH,FR;WKST=MO\r
EXDATE;TZID=UTC:20261209T090000\r
X-MICROSOFT-CDO-BUSYSTATUS:TENTATIVE\r
END:VEVENT\r
BEGIN:VEVENT\r
UID:standup\r
SUMMARY:Daily standup (moved)\r
RECURRENCE-ID;TZID=UTC:20261208T090000\r
DTSTART;TZID=UTC:20261208T140000\r
DTEND;TZID=UTC:20261208T150000\r
X-MICROSOFT-CDO-BUSYSTATUS:BUSY\r
END:VEVENT\r
BEGIN:VEVENT\r
UID:overlap\r
SUMMARY:Review\r
DTSTART:20261207T091500Z\r
DTEND:20261207T100000Z\r
X-MICROSOFT-CDO-BUSYSTATUS:BUSY\r
END:VEVENT\r
BEGIN:VEVENT\r
UID:lunch\r
SUMMARY:Lunch\r
DTSTART:20261207T110000Z\r
DTEND:20261207T120000Z\r
X-MICROSOFT-CDO-BUSYSTATUS:BUSY\r
END:VEVENT\r
BEGIN:VEVENT\r
UID:focus\r
SUMMARY:Focus time\r
DTSTART:20261210T120000Z\r
DTEND:20261210T150000Z\r
X-MICROSOFT-CDO-BUSYSTATUS:FREE\r
END:VEVENT\r
END:VCALENDAR\r
";

/// Hours per UTC day: the test runs with whatever local zone the machine has, so compare sums
/// over the whole week (no event here sits near midnight).
fn week(rules: &MeetingRules) -> f64 { meeting_hours(SAMPLE, d("2026-12-06"), d("2026-12-12"), rules).values().sum() }

#[test]
fn expands_recurrence_with_exdate_override_and_overlap() {
    let rules = MeetingRules { count_tentative: true, ignore: vec![] };
    // Mon: standup 9:00–9:30 ∪ review 9:15–10:00 = 1h, + lunch 1h = 2h.
    // Tue: moved occurrence 14–15 = 1h. Wed: excluded. Thu, Fri: 0.5h each. Free focus time ignored.
    assert!((week(&rules) - 4.0).abs() < 1e-9, "{}", week(&rules));
}

#[test]
fn ignores_tentative_and_keywords_when_asked() {
    let rules = MeetingRules { count_tentative: false, ignore: vec!["lunch".into()] };
    // Mon review 0.75h + Tue moved (busy) 1h.
    assert!((week(&rules) - 1.75).abs() < 1e-9, "{}", week(&rules));
}

#[test]
fn windows_zone_names_map() {
    assert_eq!(zone("W. Europe Standard Time").map(|z| z.name()), Some("Europe/Berlin"));
    assert_eq!(zone("Europe/Helsinki").map(|z| z.name()), Some("Europe/Helsinki"));
}

/// `cargo test real_feed -- --ignored --nocapture` with a downloaded feed at /tmp/tb-ics/cal.ics.
#[test]
#[ignore]
fn real_feed() {
    let ics = std::fs::read_to_string("/tmp/tb-ics/cal.ics").unwrap();
    for (day, h) in meeting_hours(&ics, d("2026-11-30"), d("2026-12-12"), &MeetingRules::default()) {
        println!("{day} {h:.2}h");
    }
}
