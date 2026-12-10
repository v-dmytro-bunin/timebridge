//! Meeting hours from a published calendar (an Outlook "Publish a calendar" ICS link, or any
//! other iCalendar feed): expands recurring events, applies moved/cancelled occurrences, and adds
//! up busy time per local day with overlaps merged.

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

/// Which events count as meetings.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct MeetingRules {
    /// Count meetings you haven't accepted yet (Outlook publishes them as tentative).
    pub count_tentative: bool,
    /// Skip events whose title contains any of these (case-insensitive), e.g. "lunch".
    pub ignore: Vec<String>,
}

impl Default for MeetingRules {
    fn default() -> Self { Self { count_tentative: true, ignore: Vec::new() } }
}

#[derive(Clone, Debug, PartialEq)]
enum Busy {
    Busy,
    Tentative,
    Free,
    Away,
}

#[derive(Clone, Debug)]
struct Event {
    uid: String,
    summary: String,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    all_day: bool,
    busy: Busy,
    cancelled: bool,
    /// `DTSTART;TZID=…:…` and `RRULE:…` / `EXDATE…` lines rewritten for the `rrule` crate.
    recurrence: Option<String>,
    /// For a moved or edited occurrence: which original start it replaces.
    recurrence_id: Option<DateTime<Utc>>,
}

/// Downloads the feed. Call off the UI thread.
pub fn fetch(url: &str) -> Result<String, String> {
    let url = url.trim().replace("webcal://", "https://");
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30))).build().into();
    let mut resp = agent.get(&url).call().map_err(|e| format!("calendar: {e}"))?;
    let text = resp.body_mut().read_to_string().map_err(|e| format!("calendar: {e}"))?;
    if !text.trim_start().starts_with("BEGIN:VCALENDAR") {
        return Err("calendar: the link didn't return a calendar (use the .ics link)".into());
    }
    Ok(text)
}

/// Meeting hours per local day between `from` and `to` inclusive.
pub fn meeting_hours(ics: &str, from: NaiveDate, to: NaiveDate, rules: &MeetingRules) -> BTreeMap<NaiveDate, f64> {
    let events = parse(ics);
    let window_start = local_midnight(from) - chrono::Duration::days(1);
    let window_end = local_midnight(to) + chrono::Duration::days(2);

    // Occurrences replaced by an edited copy (same UID + RECURRENCE-ID).
    let replaced: HashSet<(String, i64)> =
        events.iter().filter_map(|e| e.recurrence_id.map(|r| (e.uid.clone(), r.timestamp()))).collect();

    let mut spans: Vec<(DateTime<Utc>, DateTime<Utc>)> = Vec::new();
    for e in &events {
        if !counts(e, rules) { continue; }
        let len = e.end - e.start;
        match &e.recurrence {
            Some(rule) if e.recurrence_id.is_none() => {
                for start in expand(rule, window_start, window_end) {
                    if !replaced.contains(&(e.uid.clone(), start.timestamp())) {
                        spans.push((start, start + len));
                    }
                }
            }
            _ => {
                if e.end > window_start && e.start < window_end {
                    spans.push((e.start, e.end));
                }
            }
        }
    }

    let mut out = BTreeMap::new();
    let mut day = from;
    while day <= to {
        let (d0, d1) = (local_midnight(day), local_midnight(day + chrono::Duration::days(1)));
        let mut parts: Vec<(DateTime<Utc>, DateTime<Utc>)> =
            spans.iter().filter(|(s, e)| *e > d0 && *s < d1).map(|(s, e)| ((*s).max(d0), (*e).min(d1))).collect();
        parts.sort();
        let mut total = 0i64;
        let mut cur: Option<(DateTime<Utc>, DateTime<Utc>)> = None;
        for (s, e) in parts {
            cur = match cur {
                Some((cs, ce)) if s <= ce => Some((cs, ce.max(e))),
                Some((cs, ce)) => {
                    total += (ce - cs).num_seconds();
                    Some((s, e))
                }
                None => Some((s, e)),
            };
        }
        if let Some((cs, ce)) = cur { total += (ce - cs).num_seconds(); }
        if total > 0 { out.insert(day, total as f64 / 3600.0); }
        let Some(next) = day.succ_opt() else { break };
        day = next;
    }
    out
}

fn counts(e: &Event, rules: &MeetingRules) -> bool {
    if e.all_day || e.cancelled { return false; }
    let ok_status = match e.busy {
        Busy::Busy => true,
        Busy::Tentative => rules.count_tentative,
        Busy::Free | Busy::Away => false,
    };
    if !ok_status { return false; }
    let title = e.summary.to_lowercase();
    if title.starts_with("canceled:") || title.starts_with("cancelled:") { return false; }
    !rules.ignore.iter().map(|w| w.trim().to_lowercase()).any(|w| !w.is_empty() && title.contains(&w))
}

fn local_midnight(d: NaiveDate) -> DateTime<Utc> {
    let naive = d.and_hms_opt(0, 0, 0).expect("midnight");
    Local.from_local_datetime(&naive).earliest().map(|t| t.with_timezone(&Utc)).unwrap_or_else(|| Utc.from_utc_datetime(&naive))
}

fn expand(rule: &str, from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<DateTime<Utc>> {
    let Ok(set) = rule.parse::<rrule::RRuleSet>() else { return Vec::new() };
    let tz = rrule::Tz::UTC;
    set.after(from.with_timezone(&tz)).before(to.with_timezone(&tz)).all(2000).dates.into_iter().map(|d| d.with_timezone(&Utc)).collect()
}

// ---------------- parsing ----------------

struct Prop<'a> {
    name: &'a str,
    params: Vec<(&'a str, &'a str)>,
    value: &'a str,
}

fn param<'a>(p: &Prop<'a>, key: &str) -> Option<&'a str> {
    p.params.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.trim_matches('"'))
}

fn unfold(ics: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in ics.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(rest) = raw.strip_prefix(' ').or_else(|| raw.strip_prefix('\t')) {
            if let Some(last) = lines.last_mut() { last.push_str(rest); }
        } else {
            lines.push(raw.to_owned());
        }
    }
    lines
}

fn split_prop(line: &str) -> Option<Prop<'_>> {
    // The value starts at the first ':' outside quotes.
    let mut in_quotes = false;
    let colon = line.char_indices().find(|(_, c)| {
        if *c == '"' { in_quotes = !in_quotes; }
        *c == ':' && !in_quotes
    })?.0;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let mut parts = head.split(';');
    let name = parts.next()?;
    let params = parts.filter_map(|p| p.split_once('=')).collect();
    Some(Prop { name, params, value })
}

fn parse(ics: &str) -> Vec<Event> {
    let lines = unfold(ics);
    let mut events = Vec::new();
    let mut inside = false;
    let mut block: Vec<&str> = Vec::new();
    for line in &lines {
        match line.as_str() {
            "BEGIN:VEVENT" => { inside = true; block.clear(); }
            "END:VEVENT" => {
                inside = false;
                if let Some(e) = event(&block) { events.push(e); }
            }
            l if inside => block.push(l),
            _ => {}
        }
    }
    events
}

fn event(lines: &[&str]) -> Option<Event> {
    let props: Vec<Prop> = lines.iter().filter_map(|l| split_prop(l)).collect();
    let get = |n: &str| props.iter().find(|p| p.name.eq_ignore_ascii_case(n));
    let start_p = get("DTSTART")?;
    let all_day = param(start_p, "VALUE") == Some("DATE")
        || get("X-MICROSOFT-CDO-ALLDAYEVENT").is_some_and(|p| p.value.eq_ignore_ascii_case("TRUE"));
    let start = parse_dt(start_p)?;
    let end = match get("DTEND").and_then(parse_dt) {
        Some(e) => e,
        None => start + get("DURATION").and_then(|p| parse_duration(p.value)).unwrap_or_default(),
    };
    let busy = match get("X-MICROSOFT-CDO-BUSYSTATUS").map(|p| p.value.to_ascii_uppercase()) {
        Some(s) if s == "TENTATIVE" => Busy::Tentative,
        Some(s) if s == "FREE" => Busy::Free,
        Some(s) if s == "OOF" || s == "WORKINGELSEWHERE" => Busy::Away,
        Some(_) => Busy::Busy,
        None if get("TRANSP").is_some_and(|p| p.value.eq_ignore_ascii_case("TRANSPARENT")) => Busy::Free,
        None => Busy::Busy,
    };
    let recurrence = get("RRULE").map(|r| {
        let mut s = format!("DTSTART:{}\nRRULE:{}", start.format("%Y%m%dT%H%M%SZ"), r.value);
        // Write the start in its own zone so weekly rules keep local wall-clock time across DST.
        if let (Some(tz), Some(naive)) = (param(start_p, "TZID").and_then(zone), naive_dt(start_p.value)) {
            s = format!("DTSTART;TZID={}:{}\nRRULE:{}", tz.name(), naive.format("%Y%m%dT%H%M%S"), r.value);
        }
        for ex in props.iter().filter(|p| p.name.eq_ignore_ascii_case("EXDATE")) {
            for v in ex.value.split(',') {
                let one = Prop { name: "EXDATE", params: ex.params.clone(), value: v };
                if let Some(t) = parse_dt(&one) {
                    s.push_str(&format!("\nEXDATE:{}", t.format("%Y%m%dT%H%M%SZ")));
                }
            }
        }
        s
    });
    Some(Event {
        uid: get("UID").map(|p| p.value.to_owned()).unwrap_or_default(),
        summary: get("SUMMARY").map(|p| p.value.replace("\\,", ",").replace("\\;", ";")).unwrap_or_default(),
        start,
        end,
        all_day,
        busy,
        cancelled: get("STATUS").is_some_and(|p| p.value.eq_ignore_ascii_case("CANCELLED")),
        recurrence,
        recurrence_id: get("RECURRENCE-ID").and_then(parse_dt),
    })
}

fn naive_dt(v: &str) -> Option<NaiveDateTime> {
    let v = v.trim_end_matches('Z');
    NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S")
        .ok()
        .or_else(|| NaiveDate::parse_from_str(v, "%Y%m%d").ok().and_then(|d| d.and_hms_opt(0, 0, 0)))
}

fn parse_dt(p: &Prop) -> Option<DateTime<Utc>> {
    let naive = naive_dt(p.value)?;
    if p.value.ends_with('Z') { return Some(Utc.from_utc_datetime(&naive)); }
    match param(p, "TZID").and_then(zone) {
        Some(tz) => tz.from_local_datetime(&naive).earliest().map(|t| t.with_timezone(&Utc)),
        None => Local.from_local_datetime(&naive).earliest().map(|t| t.with_timezone(&Utc)),
    }
}

fn parse_duration(v: &str) -> Option<chrono::Duration> {
    // PT1H30M, P1D, PT45M…
    let v = v.trim_start_matches(['+', 'P']);
    let (mut total, mut num) = (0i64, String::new());
    for c in v.chars() {
        match c {
            '0'..='9' => num.push(c),
            'T' => {}
            u => {
                let n: i64 = num.parse().ok()?;
                num.clear();
                total += n * match u { 'W' => 604_800, 'D' => 86_400, 'H' => 3600, 'M' => 60, 'S' => 1, _ => return None };
            }
        }
    }
    Some(chrono::Duration::seconds(total))
}

/// IANA names pass through; Windows names (what Exchange writes) map to their IANA zone.
fn zone(name: &str) -> Option<Tz> {
    if let Ok(tz) = name.parse::<Tz>() { return Some(tz); }
    let iana = match name {
        "W. Europe Standard Time" => "Europe/Berlin",
        "Romance Standard Time" => "Europe/Paris",
        "Central Europe Standard Time" => "Europe/Budapest",
        "Central European Standard Time" => "Europe/Warsaw",
        "GMT Standard Time" => "Europe/London",
        "Greenwich Standard Time" => "Atlantic/Reykjavik",
        "FLE Standard Time" => "Europe/Kyiv",
        "E. Europe Standard Time" => "Europe/Chisinau",
        "GTB Standard Time" => "Europe/Bucharest",
        "Russian Standard Time" => "Europe/Moscow",
        "Turkey Standard Time" => "Europe/Istanbul",
        "Israel Standard Time" => "Asia/Jerusalem",
        "South Africa Standard Time" => "Africa/Johannesburg",
        "Arabian Standard Time" => "Asia/Dubai",
        "India Standard Time" => "Asia/Kolkata",
        "Singapore Standard Time" => "Asia/Singapore",
        "China Standard Time" => "Asia/Shanghai",
        "Tokyo Standard Time" => "Asia/Tokyo",
        "AUS Eastern Standard Time" => "Australia/Sydney",
        "New Zealand Standard Time" => "Pacific/Auckland",
        "Eastern Standard Time" => "America/New_York",
        "Central Standard Time" => "America/Chicago",
        "Mountain Standard Time" => "America/Denver",
        "US Mountain Standard Time" => "America/Phoenix",
        "Pacific Standard Time" => "America/Los_Angeles",
        "E. South America Standard Time" => "America/Sao_Paulo",
        "UTC" | "Coordinated Universal Time" => "UTC",
        _ => return None,
    };
    iana.parse().ok()
}

#[cfg(test)]
#[path = "calendar_tests.rs"]
mod tests;
