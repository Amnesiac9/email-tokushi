//! A calendar object's events within the sync window: single events, and
//! the occurrences of series expanded here (CalDAV servers store the rule).

use std::collections::{BTreeSet, HashMap};

use chrono::{DateTime, Duration, NaiveDateTime, NaiveTime, TimeZone, Utc};
use rrule::{RRule, RRuleSet, Unvalidated};
use tokushi_core::calendar::ical::{
    event_times, read_event, recurrence_key, Component, DateValue, EventTimes, Identity, Zone, Zones,
};
use tokushi_core::calendar::{EventKind, RemoteEvent, SyncWindow};

/// At most this many occurrences of one series are kept.
const MAX_OCCURRENCES: usize = 3000;

/// The events of a calendar object (one `VCALENDAR`) that overlap the
/// window, by UID.  `etag` becomes every event's change key.
pub fn events_in(cal: &Component, etag: Option<&str>, window: SyncWindow, me: &Identity) -> Vec<(String, Vec<RemoteEvent>)> {
    let zones = Zones::of(cal);
    let mut by_uid: Vec<(String, Vec<&Component>)> = Vec::new();
    for ev in cal.children("VEVENT") {
        let Some(uid) = ev.get("UID").map(|p| p.value.trim().to_string()).filter(|u| !u.is_empty()) else { continue };
        match by_uid.iter_mut().find(|(u, _)| *u == uid) {
            Some((_, list)) => list.push(ev),
            None => by_uid.push((uid, vec![ev])),
        }
    }
    by_uid
        .into_iter()
        .map(|(uid, comps)| {
            let mut events = series_events(&uid, &comps, &zones, window, me);
            for e in &mut events {
                e.change_key = etag.map(str::to_string);
            }
            (uid, events)
        })
        .collect()
}

fn overlaps(start: DateTime<Utc>, end: DateTime<Utc>, window: SyncWindow) -> bool {
    end > window.start && start < window.end || (start == end && start >= window.start && start < window.end)
}

fn series_events(uid: &str, comps: &[&Component], zones: &Zones, window: SyncWindow, me: &Identity) -> Vec<RemoteEvent> {
    let master = comps.iter().find(|c| c.get("RECURRENCE-ID").is_none()).copied();
    let recurring = master.is_some_and(|m| m.get("RRULE").is_some() || m.get("RDATE").is_some());
    let series_id = recurring.then(|| uid.to_string());
    // Occurrences changed on their own, by original start.
    let mut overrides: HashMap<String, &Component> = HashMap::new();
    for c in comps.iter().filter(|c| c.get("RECURRENCE-ID").is_some()) {
        if let Some(rid) = c.get("RECURRENCE-ID").and_then(DateValue::parse) {
            overrides.insert(recurrence_key(&rid, zones), c);
        }
    }
    let exception = |key: &str, c: &Component| -> Option<RemoteEvent> {
        let times = event_times(c, zones)?;
        if !overlaps(times.start, times.end, window) {
            return None;
        }
        let mut e = read_event(c, &times, me);
        e.remote_id = format!("{uid}#{key}");
        e.series_id = series_id.clone();
        e.kind = EventKind::Exception;
        Some(e)
    };
    let mut out = Vec::new();
    match master {
        Some(m) if recurring => {
            let Some(times) = event_times(m, zones) else { return out };
            let Some(dtstart) = m.get("DTSTART").and_then(DateValue::parse) else { return out };
            let length = times.end - times.start;
            for original in instances(m, &dtstart, zones, window, length) {
                let key = recurrence_key(&original, zones);
                if let Some(c) = overrides.remove(&key) {
                    out.extend(exception(&key, c));
                    continue;
                }
                let start = zones.instant(&original);
                let end = start + length;
                if !overlaps(start, end, window) {
                    continue;
                }
                let t = EventTimes { start, end, all_day: times.all_day, time_zone: times.time_zone.clone() };
                let mut e = read_event(m, &t, me);
                e.remote_id = format!("{uid}#{key}");
                e.series_id = Some(uid.to_string());
                e.kind = EventKind::Occurrence;
                out.push(e);
            }
        }
        Some(m) => {
            if let Some(times) = event_times(m, zones) {
                if overlaps(times.start, times.end, window) {
                    let mut e = read_event(m, &times, me);
                    e.remote_id = uid.to_string();
                    out.push(e);
                }
            }
        }
        None => {}
    }
    // Moved here from outside the window, or with no series to belong to.
    let mut rest: Vec<(String, &Component)> = overrides.into_iter().collect();
    rest.sort_by(|a, b| a.0.cmp(&b.0));
    for (key, c) in rest {
        out.extend(exception(&key, c));
    }
    out
}

/// A wall-clock time as rrule wants it (we expand in wall-clock time, so
/// the pattern keeps its local time across daylight-saving changes).
fn wall(t: NaiveDateTime) -> DateTime<rrule::Tz> {
    rrule::Tz::UTC.from_utc_datetime(&t)
}

/// The original starts of a series' occurrences near the window, as values
/// of DTSTART's kind.  DTSTART always counts (RFC 5545).
fn instances(master: &Component, dtstart: &DateValue, zones: &Zones, window: SyncWindow, length: Duration) -> Vec<DateValue> {
    let zone = match dtstart {
        DateValue::Date(_) => Zone::Utc,
        other => zones.zone_of(other),
    };
    let first = dtstart.local();
    // In wall-clock time, with room for long events and zone offsets.
    let from = zone.to_local(window.start) - length - Duration::days(1);
    let to = zone.to_local(window.end) + Duration::days(1);
    // Other values (EXDATE / RDATE) in the series' wall-clock time.
    let local_of = |v: &DateValue| -> NaiveDateTime {
        match v {
            DateValue::Date(d) => d.and_time(if dtstart.is_date() { NaiveTime::MIN } else { first.time() }),
            DateValue::Floating(t) => *t,
            DateValue::Utc(_) | DateValue::Zoned(..) => match dtstart {
                DateValue::Date(_) => zones.instant(v).naive_utc(),
                _ => zone.to_local(zones.instant(v)),
            },
        }
    };
    let mut rules = Vec::new();
    for p in master.all("RRULE") {
        match rule(&p.value, dtstart, &zone, first) {
            Some(r) => rules.push(r),
            None => tracing::debug!(rule = %p.value, "unsupported repeat rule; showing the first occurrence"),
        }
    }
    let exdates: BTreeSet<NaiveDateTime> = master.all("EXDATE").flat_map(DateValue::parse_list).map(|v| local_of(&v)).collect();
    let rdates: Vec<NaiveDateTime> = master.all("RDATE").flat_map(DateValue::parse_list).map(|v| local_of(&v)).collect();
    let set = RRuleSet::new(wall(first))
        .set_rrules(rules)
        .set_rdates(rdates.iter().map(|t| wall(*t)).collect())
        .set_exdates(exdates.iter().map(|t| wall(*t)).collect())
        .limit();
    let mut starts: BTreeSet<NaiveDateTime> = BTreeSet::new();
    if !exdates.contains(&first) && first <= to && first >= from {
        starts.insert(first);
    }
    for dt in &set {
        let t = dt.naive_utc();
        if t > to || starts.len() >= MAX_OCCURRENCES {
            break;
        }
        if t >= from {
            starts.insert(t);
        }
    }
    starts.into_iter().map(|t| dtstart.with_local(t)).collect()
}

/// One RRULE for rrule, with UNTIL moved into wall-clock time.
fn rule(value: &str, dtstart: &DateValue, zone: &Zone, first: NaiveDateTime) -> Option<rrule::RRule> {
    let mut until = None;
    let parts: Vec<&str> = value
        .split(';')
        .filter(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            if k.trim().eq_ignore_ascii_case("UNTIL") {
                until = Some(v.trim().to_string());
                false
            } else {
                !p.trim().is_empty()
            }
        })
        .collect();
    let mut r: RRule<Unvalidated> = parts.join(";").parse().ok()?;
    if let Some(u) = until {
        let value = DateValue::parse(&tokushi_core::calendar::ical::Property::new("UNTIL", u))?;
        let local = match &value {
            DateValue::Date(d) => d.and_time(NaiveTime::from_hms_opt(23, 59, 59)?),
            DateValue::Utc(t) if !dtstart.is_date() => zone.to_local(*t),
            other => other.local(),
        };
        if local < first {
            return None;
        }
        r = r.until(wall(local));
    }
    r.validate(wall(first)).ok()
}

#[cfg(test)]
mod tests {
    use tokushi_core::calendar::ical::Component;
    use tokushi_core::calendar::EventKind;

    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().to_utc()
    }

    fn window() -> SyncWindow {
        SyncWindow { start: at("2026-10-01T00:00:00Z"), end: at("2027-04-01T00:00:00Z") }
    }

    fn me() -> Identity {
        Identity::new("Me", "me@example.com")
    }

    const SERIES: &str = "BEGIN:VCALENDAR
BEGIN:VEVENT
UID:standup
DTSTART;TZID=Europe/Berlin:20260921T093000
DTEND;TZID=Europe/Berlin:20260921T094500
RRULE:FREQ=WEEKLY;BYDAY=MO;UNTIL=20261102T083000Z
EXDATE;TZID=Europe/Berlin:20261012T093000
SUMMARY:Standup
END:VEVENT
BEGIN:VEVENT
UID:standup
RECURRENCE-ID;TZID=Europe/Berlin:20261019T093000
DTSTART;TZID=Europe/Berlin:20261020T100000
DTEND;TZID=Europe/Berlin:20261020T101500
SUMMARY:Standup (moved)
END:VEVENT
END:VCALENDAR";

    #[test]
    fn expands_series_with_exceptions() {
        let cal = Component::parse(SERIES).unwrap();
        let found = events_in(&cal, Some("\"e1\""), window(), &me());
        assert_eq!(found.len(), 1);
        let (uid, events) = &found[0];
        assert_eq!(uid, "standup");
        let summary: Vec<(String, String, EventKind)> =
            events.iter().map(|e| (e.remote_id.clone(), e.start.to_rfc3339(), e.kind)).collect();
        assert_eq!(summary, [
            // Sep 28 is before the window; Oct 12 was deleted; Oct 19 moved.
            ("standup#20261005T073000Z".into(), "2026-10-05T07:30:00+00:00".into(), EventKind::Occurrence),
            ("standup#20261019T073000Z".into(), "2026-10-20T08:00:00+00:00".into(), EventKind::Exception),
            // The clocks went back on Oct 25: still 09:30 in Berlin.
            ("standup#20261026T083000Z".into(), "2026-10-26T08:30:00+00:00".into(), EventKind::Occurrence),
            ("standup#20261102T083000Z".into(), "2026-11-02T08:30:00+00:00".into(), EventKind::Occurrence),
        ]);
        assert!(events.iter().all(|e| e.series_id.as_deref() == Some("standup")));
        assert!(events.iter().all(|e| e.change_key.as_deref() == Some("\"e1\"")));
        assert_eq!(events[1].title, "Standup (moved)");
        assert_eq!(events[0].end - events[0].start, Duration::minutes(15));
    }

    #[test]
    fn all_day_series_and_counts() {
        let ics = "BEGIN:VCALENDAR
BEGIN:VEVENT
UID:bday
DTSTART;VALUE=DATE:20200315
DTEND;VALUE=DATE:20200316
RRULE:FREQ=YEARLY
SUMMARY:Birthday
END:VEVENT
BEGIN:VEVENT
UID:three
DTSTART:20261201T100000Z
DURATION:PT1H
RRULE:FREQ=DAILY;COUNT=3
END:VEVENT
BEGIN:VEVENT
UID:single
DTSTART:20261224T180000Z
DTEND:20261224T200000Z
END:VEVENT
BEGIN:VEVENT
UID:old
DTSTART:20250101T180000Z
END:VEVENT
END:VCALENDAR";
        let cal = Component::parse(ics).unwrap();
        let found = events_in(&cal, None, window(), &me());
        let ids: Vec<Vec<String>> = found.iter().map(|(_, e)| e.iter().map(|e| e.remote_id.clone()).collect()).collect();
        assert_eq!(ids[0], ["bday#20270315"]);
        assert_eq!(ids[1], ["three#20261201T100000Z", "three#20261202T100000Z", "three#20261203T100000Z"]);
        assert_eq!(ids[2], ["single"]);
        assert!(ids[3].is_empty(), "outside the window");
        let bday = &found[0].1[0];
        assert!(bday.all_day);
        assert_eq!((bday.start, bday.end), (at("2027-03-15T00:00:00Z"), at("2027-03-16T00:00:00Z")));
        assert_eq!(found[2].1[0].kind, EventKind::Single);
    }

    #[test]
    fn dtstart_counts_even_off_pattern() {
        // Starts on a Wednesday but repeats on Mondays.
        let ics = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:x\nDTSTART:20261007T090000Z\nRRULE:FREQ=WEEKLY;BYDAY=MO;COUNT=2\nEND:VEVENT\nEND:VCALENDAR";
        let cal = Component::parse(ics).unwrap();
        let found = events_in(&cal, None, window(), &me());
        let starts: Vec<String> = found[0].1.iter().map(|e| e.start.format("%m-%d").to_string()).collect();
        assert_eq!(starts[0], "10-07");
        assert!(starts.contains(&"10-12".to_string()));
    }
}
