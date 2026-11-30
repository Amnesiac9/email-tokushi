//! Meeting messages by email (iTIP, RFC 5546): reading invitations, and
//! writing requests, cancellations and answers.

use chrono::{DateTime, Duration, Utc};

use super::event::{event_times, read_event, sequence, touch, without_scheduling_params, Identity};
use super::time::{DateValue, Zones};
use super::{new_calendar, Component, Property};
use crate::calendar::{Attendee, InviteKind, RemoteEvent, Rsvp};

/// The id of one occurrence of a series: `uid#20261201T090000Z` (the
/// original start in UTC; all-day: `uid#20261201`).
pub fn occurrence_id(uid: &str, original_start: &DateValue, zones: &Zones) -> String {
    format!("{uid}#{}", recurrence_key(original_start, zones))
}

/// `20261201T090000Z` / `20261201`: how an occurrence's original start is
/// written in ids.
pub fn recurrence_key(original_start: &DateValue, zones: &Zones) -> String {
    match original_start {
        DateValue::Date(d) => d.format("%Y%m%d").to_string(),
        other => format!("{}Z", zones.instant(other).format("%Y%m%dT%H%M%S")),
    }
}

/// `uid#key` → (`uid`, `Some(key)`); a plain uid → (`uid`, `None`).
pub fn split_occurrence(remote_id: &str) -> (&str, Option<&str>) {
    if let Some((uid, key)) = remote_id.rsplit_once('#') {
        let valid = match key.len() {
            8 => key.bytes().all(|b| b.is_ascii_digit()),
            16 => key.ends_with('Z') && key.as_bytes()[8] == b'T',
            _ => false,
        };
        if valid && !uid.is_empty() {
            return (uid, Some(key));
        }
    }
    (remote_id, None)
}

/// An invitation (or cancellation, or answer) found in an email.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedInvite {
    pub kind:     InviteKind,
    /// `METHOD` (`REQUEST`, `CANCEL`, `REPLY`, ...).
    pub method:   String,
    pub uid:      String,
    /// One occurrence of a series: its key (see [`recurrence_key`]).
    pub occurrence: Option<String>,
    /// It's a series.
    pub series:   bool,
    pub sequence: u32,
    /// The meeting as the email describes it (`remote_id` is the uid, or
    /// the occurrence id).
    pub event:    RemoteEvent,
    /// An answer: who answered, and how.
    pub answer:   Option<Attendee>,
}

/// The meeting message in an email's `text/calendar` part.
pub fn parse_invite(ics: &str, me: &Identity) -> Option<ParsedInvite> {
    let cal = Component::parse(ics)?;
    let method = cal.get("METHOD").map(|p| p.value.trim().to_ascii_uppercase())?;
    let kind = match method.as_str() {
        "REQUEST" | "ADD" | "PUBLISH" => InviteKind::Request,
        "CANCEL" => InviteKind::Cancelled,
        "REPLY" | "COUNTER" => InviteKind::Response,
        _ => return None,
    };
    let zones = Zones::of(&cal);
    let events: Vec<&Component> = cal.children("VEVENT").collect();
    // The series (no RECURRENCE-ID) first.
    let ev = events.iter().find(|e| e.get("RECURRENCE-ID").is_none()).or(events.first())?;
    let uid = ev.get("UID")?.value.trim().to_string();
    let times = event_times(ev, &zones)?;
    let occurrence = ev
        .get("RECURRENCE-ID")
        .and_then(DateValue::parse)
        .map(|rid| recurrence_key(&rid, &zones));
    let series = ev.get("RRULE").is_some() || ev.get("RDATE").is_some();
    let mut event = read_event(ev, &times, me);
    event.remote_id = match &occurrence {
        Some(key) => format!("{uid}#{key}"),
        None => uid.clone(),
    };
    if series || occurrence.is_some() {
        event.series_id = Some(uid.clone());
    }
    let answer = (kind == InviteKind::Response)
        .then(|| {
            ev.all("ATTENDEE").next().map(|p| Attendee {
                name:     p.param("CN").unwrap_or_default().to_string(),
                address:  p.address(),
                kind:     crate::calendar::AttendeeKind::Required,
                response: super::event::partstat(p.param("PARTSTAT")),
            })
        })
        .flatten();
    Some(ParsedInvite { kind, method, uid, occurrence, series, sequence: sequence(ev), event, answer })
}

/// Copy the `VTIMEZONE`s `from` has into `to` (for the zones `to`'s events use).
fn copy_zones(from: &Component, to: &mut Component) {
    for vtz in from.children("VTIMEZONE") {
        to.components.push(vtz.clone());
    }
}

/// Events as an attendee should get them: without your alarms or the
/// server's scheduling parameters.
fn without_alarms(ev: &Component) -> Component {
    let mut ev = ev.clone();
    ev.components.retain(|c| c.name != "VALARM");
    without_scheduling_params(&mut ev);
    ev
}

/// An invitation (or update) for a calendar object's events.
pub fn itip_request(object: &Component) -> Component {
    let mut msg = new_calendar();
    msg.push(Property::new("METHOD", "REQUEST"));
    copy_zones(object, &mut msg);
    for ev in object.children("VEVENT") {
        msg.components.push(without_alarms(ev));
    }
    msg
}

/// A cancellation: of the whole meeting, or (with `occurrence`, the
/// occurrence's original start) one occurrence.  `to` limits it to some
/// attendees (people taken off the meeting).
pub fn itip_cancel(
    object: &Component,
    occurrence: Option<&DateValue>,
    to: Option<&[String]>,
    comment: &str,
    now: DateTime<Utc>,
) -> Option<Component> {
    let master = object
        .children("VEVENT")
        .find(|e| e.get("RECURRENCE-ID").is_none())
        .or_else(|| object.children("VEVENT").next())?;
    let mut ev = without_alarms(master);
    if let Some(rid) = occurrence {
        // Just that one: its own copy when it has one, at its original time otherwise.
        let zones = Zones::of(object);
        let key = recurrence_key(rid, &zones);
        let own = object.children("VEVENT").find(|e| {
            e.get("RECURRENCE-ID").and_then(DateValue::parse).is_some_and(|r| recurrence_key(&r, &zones) == key)
        });
        match own {
            Some(own) => ev = without_alarms(own),
            None => {
                let length = event_times(master, &zones).map(|t| t.end - t.start).unwrap_or_default();
                ev.remove("RRULE");
                ev.remove("RDATE");
                ev.remove("EXDATE");
                ev.set(rid.to_property("DTSTART"));
                ev.set(rid.with_local(rid.local() + length).to_property("DTEND"));
                ev.remove("DURATION");
            }
        }
        ev.set(rid.to_property("RECURRENCE-ID"));
    }
    if let Some(to) = to {
        ev.properties.retain(|p| p.name != "ATTENDEE" || to.iter().any(|a| a.eq_ignore_ascii_case(&p.address())));
    }
    ev.set(Property::new("STATUS", "CANCELLED"));
    ev.set(Property::new("SEQUENCE", (sequence(master) + 1).to_string()));
    ev.remove("COMMENT");
    if !comment.trim().is_empty() {
        ev.push(Property::text_value("COMMENT", comment.trim()));
    }
    touch(&mut ev, false, now);
    let mut msg = new_calendar();
    msg.push(Property::new("METHOD", "CANCEL"));
    copy_zones(object, &mut msg);
    msg.components.push(ev);
    Some(msg)
}

/// Your answer to an invitation: `event` is your copy of the meeting (or
/// one occurrence), `answer` `ACCEPTED` / `TENTATIVE` / `DECLINED`.  With a
/// proposed time it's a counter-proposal (`METHOD:COUNTER`).
pub fn itip_reply(
    object: &Component,
    event: &Component,
    me: &Identity,
    answer: &str,
    comment: &str,
    proposed: Option<(DateValue, DateValue)>,
    now: DateTime<Utc>,
) -> Component {
    let mut ev = Component::new("VEVENT");
    for name in ["UID", "RECURRENCE-ID", "SEQUENCE", "ORGANIZER", "SUMMARY", "DTSTART", "DTEND", "DURATION", "LOCATION"] {
        for p in event.all(name) {
            ev.push(p.clone());
        }
    }
    let mut attendee = event
        .all("ATTENDEE")
        .find(|p| me.is_me(&p.address()))
        .cloned()
        .unwrap_or_else(|| {
            let mut p = Property::new("ATTENDEE", format!("mailto:{}", me.address()));
            if !me.name.is_empty() {
                p.set_param("CN", me.name.clone());
            }
            p
        });
    attendee.set_param("PARTSTAT", answer);
    attendee.remove_param("RSVP");
    ev.push(attendee);
    if !comment.trim().is_empty() {
        ev.push(Property::text_value("COMMENT", comment.trim()));
    }
    let method = match proposed {
        Some((start, end)) => {
            ev.set(start.to_property("DTSTART"));
            ev.set(end.to_property("DTEND"));
            ev.remove("DURATION");
            "COUNTER"
        }
        None => "REPLY",
    };
    ev.push(Property::new("DTSTAMP", super::time::utc_stamp(now)));
    without_scheduling_params(&mut ev);
    let mut msg = new_calendar();
    msg.push(Property::new("METHOD", method));
    copy_zones(object, &mut msg);
    msg.components.push(ev);
    msg
}

// ── The email around it ──────────────────────────────────────────────────────

/// What a meeting email says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeetingMail {
    Invitation,
    Update,
    Cancellation,
    Answer(Rsvp),
    /// An answer proposing another time.
    Proposal(Rsvp),
}

/// Subject, text and HTML of a meeting email.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeetingMailText {
    pub subject: String,
    pub text:    String,
    pub html:    String,
}

pub fn meeting_mail(kind: MeetingMail, event: &RemoteEvent, from_name: &str, comment: &str) -> MeetingMailText {
    let title = if event.title.trim().is_empty() { "(No title)" } else { event.title.trim() };
    let who = if from_name.trim().is_empty() { "The organizer".to_string() } else { from_name.trim().to_string() };
    let (subject, intro) = match kind {
        MeetingMail::Invitation => (format!("Invitation: {title}"), format!("{who} invited you to {title}.")),
        MeetingMail::Update => (format!("Updated invitation: {title}"), format!("{who} changed {title}.")),
        MeetingMail::Cancellation => (format!("Cancelled: {title}"), format!("{who} cancelled {title}.")),
        MeetingMail::Answer(r) | MeetingMail::Proposal(r) => {
            let (word, verb) = match r {
                Rsvp::Accept => ("Accepted", "accepted"),
                Rsvp::Tentative => ("Tentative", "tentatively accepted"),
                Rsvp::Decline => ("Declined", "declined"),
            };
            let proposal = matches!(kind, MeetingMail::Proposal(_));
            let subject = if proposal { format!("New time proposed: {title}") } else { format!("{word}: {title}") };
            let intro = if proposal {
                format!("{who} {verb} {title} and proposed a new time.")
            } else {
                format!("{who} {verb} {title}.")
            };
            (subject, intro)
        }
    };
    let when = describe_when(event);
    let mut lines = vec![intro.clone(), String::new(), format!("When: {when}")];
    if !event.location.trim().is_empty() {
        lines.push(format!("Where: {}", event.location.trim()));
    }
    if let Some(url) = &event.online_url {
        lines.push(format!("Join: {url}"));
    }
    if !comment.trim().is_empty() {
        lines.push(String::new());
        lines.push(comment.trim().to_string());
    }
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let mut html = format!("<p>{}</p><p><b>When:</b> {}", esc(&intro), esc(&when));
    if !event.location.trim().is_empty() {
        html.push_str(&format!("<br><b>Where:</b> {}", esc(event.location.trim())));
    }
    if let Some(url) = &event.online_url {
        html.push_str(&format!("<br><b>Join:</b> <a href=\"{0}\">{0}</a>", esc(url)));
    }
    html.push_str("</p>");
    if !comment.trim().is_empty() {
        html.push_str(&super::event::text_to_html(comment.trim()));
    }
    MeetingMailText { subject, text: lines.join("\n"), html }
}

/// "Tuesday 1 December 2026, 09:00–10:00 (Europe/Berlin)".
pub fn describe_when(event: &RemoteEvent) -> String {
    if event.all_day {
        let first = event.start.date_naive();
        let last = (event.end - Duration::days(1)).date_naive().max(first);
        let day = |d: chrono::NaiveDate| d.format("%A %-d %B %Y").to_string();
        return if first == last { format!("{} (all day)", day(first)) } else { format!("{} – {} (all day)", day(first), day(last)) };
    }
    let zone = event.time_zone.as_deref().and_then(crate::calendar::tz::zone);
    let (start, end, label) = match zone {
        Some(tz) => (event.start.with_timezone(&tz).naive_local(), event.end.with_timezone(&tz).naive_local(), tz.name().to_string()),
        None => (event.start.naive_utc(), event.end.naive_utc(), "UTC".to_string()),
    };
    if start.date() == end.date() {
        format!("{}, {}–{} ({label})", start.format("%A %-d %B %Y"), start.format("%H:%M"), end.format("%H:%M"))
    } else {
        format!("{} – {} ({label})", start.format("%a %-d %b %Y %H:%M"), end.format("%a %-d %b %Y %H:%M"))
    }
}
