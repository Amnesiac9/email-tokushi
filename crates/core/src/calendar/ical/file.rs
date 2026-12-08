//! Calendar files (`.ics`): the events in one, to add to a calendar
//! (imported, or from a file attached to an email).

use std::collections::HashSet;

use super::event::{body_html, event_times, read_event, Identity};
use super::recur::recurrence_from_rrule;
use super::time::{DateValue, Zones};
use super::Component;
use crate::calendar::{EventInput, RemoteEvent};
use crate::store::utc_text;

/// An event from a calendar file.
#[derive(Debug, Clone, PartialEq)]
pub struct FileEvent {
    pub uid:   String,
    /// As the file describes it (`remote_id` is the uid; a series has it as
    /// its `series_id`).
    pub event: RemoteEvent,
    /// To add it to a calendar: `calendar_id` empty, nobody invited
    /// (attendees left out, so no invitations go out) and no categories.
    pub input: EventInput,
}

/// Whether an attached file is a calendar file, by its name or type.
pub fn is_calendar_file(name: &str, content_type: &str) -> bool {
    let name = name.trim().to_ascii_lowercase();
    let ct = content_type.trim().to_ascii_lowercase();
    name.ends_with(".ics")
        || name.ends_with(".ical")
        || name.ends_with(".icalendar")
        || ct.starts_with("text/calendar")
        || ct.starts_with("application/ics")
}

/// A downloaded file's text when it holds events (`None` for anything else).
pub fn calendar_text(data: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(data);
    let upper = text.to_ascii_uppercase();
    (upper.contains("BEGIN:VCALENDAR") && upper.contains("BEGIN:VEVENT")).then(|| text.into_owned())
}

/// The events in a calendar file: one per series (its changed occurrences
/// aren't kept separately), cancelled ones left out.
pub fn file_events(ics: &str, me: &Identity) -> Vec<FileEvent> {
    let Some(cal) = Component::parse(ics) else { return Vec::new() };
    let zones = Zones::of(&cal);
    let uid_of = |ev: &Component| ev.get("UID").map(|p| p.value.trim().to_string()).unwrap_or_default();
    let events: Vec<&Component> = cal.children("VEVENT").collect();
    let masters: HashSet<String> = events
        .iter()
        .filter(|e| e.get("RECURRENCE-ID").is_none())
        .map(|e| uid_of(e))
        .filter(|u| !u.is_empty())
        .collect();
    events
        .into_iter()
        .filter_map(|ev| {
            let uid = uid_of(ev);
            // A changed occurrence of a series that's in the file too.
            if ev.get("RECURRENCE-ID").is_some() && masters.contains(&uid) {
                return None;
            }
            let times = event_times(ev, &zones)?;
            let mut event = read_event(ev, &times, me);
            if event.is_cancelled {
                return None;
            }
            event.remote_id = uid.clone();
            let recurrence = match (ev.get("RECURRENCE-ID"), ev.get("RRULE"), ev.get("DTSTART").and_then(DateValue::parse)) {
                (None, Some(rule), Some(start)) => recurrence_from_rrule(&rule.value, &start, &zones),
                _ => None,
            };
            if recurrence.is_some() {
                event.series_id = Some(uid.clone());
            }
            let date = |t: chrono::DateTime<chrono::Utc>| t.date_naive().format("%Y-%m-%d").to_string();
            let location = if event.location.is_empty() {
                event.online_url.clone().unwrap_or_default()
            } else {
                event.location.clone()
            };
            let input = EventInput {
                calendar_id:      String::new(),
                title:            event.title.clone(),
                location,
                start:            if event.all_day { date(event.start) } else { utc_text(event.start) },
                end:              if event.all_day { date(event.end) } else { utc_text(event.end) },
                all_day:          event.all_day,
                time_zone:        event.time_zone.clone(),
                show_as:          event.show_as,
                sensitivity:      event.sensitivity,
                categories:       Vec::new(),
                reminder_minutes: event.reminder_minutes,
                body_html:        Some(body_html(ev)),
                recurrence,
                attendees:        None,
                online_meeting:   None,
            };
            Some(FileEvent { uid, event, input })
        })
        .collect()
}
