//! `VEVENT`s as Tokushi events, and the editor's changes applied to them.

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use chrono_tz::Tz;

use super::time::{format_duration, parse_duration, utc_stamp, DateValue, Zones};
use super::{escape, Component, Property};
use crate::calendar::{
    Attendee, AttendeeKind, EventInput, EventKind, EventPerson, Invitee, RemoteEvent, ResponseStatus, Sensitivity, ShowAs,
};

/// Who "you" are in events: your name and addresses.
#[derive(Debug, Clone, Default)]
pub struct Identity {
    pub name:      String,
    /// The first is the one you send from; all lower-case.
    pub addresses: Vec<String>,
}

impl Identity {
    pub fn new(name: &str, address: &str) -> Self {
        Self { name: name.to_string(), addresses: vec![address.trim().to_lowercase()] }
    }

    /// Add another address of yours (e.g. from the server's principal).
    pub fn add(&mut self, address: &str) {
        let a = address.trim().to_lowercase();
        if !a.is_empty() && !self.addresses.contains(&a) {
            self.addresses.push(a);
        }
    }

    pub fn address(&self) -> &str {
        self.addresses.first().map_or("", String::as_str)
    }

    pub fn is_me(&self, address: &str) -> bool {
        let a = address.trim().to_lowercase();
        self.addresses.contains(&a)
    }
}

/// When an event is.
#[derive(Debug, Clone, PartialEq)]
pub struct EventTimes {
    pub start:     DateTime<Utc>,
    pub end:       DateTime<Utc>,
    pub all_day:   bool,
    pub time_zone: Option<String>,
}

/// A `VEVENT`'s start and end (all-day: midnight UTC of the dates).
pub fn event_times(ev: &Component, zones: &Zones) -> Option<EventTimes> {
    let dtstart = DateValue::parse(ev.get("DTSTART")?)?;
    let all_day = dtstart.is_date();
    let start = zones.instant(&dtstart);
    let end = if let Some(end) = ev.get("DTEND").and_then(DateValue::parse) {
        zones.instant(&end)
    } else if let Some(d) = ev.get("DURATION").and_then(|p| parse_duration(&p.value)) {
        start + d
    } else if all_day {
        start + Duration::days(1)
    } else {
        start
    };
    let time_zone = match &dtstart {
        DateValue::Zoned(..) => zones.zone_of(&dtstart).iana(),
        _ => None,
    };
    Some(EventTimes { start, end: end.max(start), all_day, time_zone })
}

/// A `VEVENT` as an event (the caller sets `remote_id`, `series_id`, `kind`
/// and `change_key`).
pub fn read_event(ev: &Component, times: &EventTimes, me: &Identity) -> RemoteEvent {
    let organizer = ev.get("ORGANIZER").map(person).filter(|p| !p.address.is_empty());
    let attendees: Vec<Attendee> = ev
        .all("ATTENDEE")
        .map(|p| Attendee {
            name:     p.param("CN").unwrap_or_default().to_string(),
            address:  p.address(),
            kind:     attendee_kind(p),
            response: partstat(p.param("PARTSTAT")),
        })
        .filter(|a| !a.address.is_empty())
        .filter(|a| organizer.as_ref().is_none_or(|o| !o.address.eq_ignore_ascii_case(&a.address)))
        .collect();
    let is_organizer = organizer.as_ref().is_none_or(|o| me.is_me(&o.address));
    let my_response = if is_organizer {
        ResponseStatus::Organizer
    } else {
        ev.all("ATTENDEE")
            .find(|p| me.is_me(&p.address()))
            .map_or(ResponseStatus::NotResponded, |p| partstat(p.param("PARTSTAT")))
    };
    let description = ev.text("DESCRIPTION").unwrap_or_default();
    let mut show_as = show_as(ev);
    if my_response == ResponseStatus::Tentative && show_as == ShowAs::Busy {
        show_as = ShowAs::Tentative;
    }
    RemoteEvent {
        remote_id: String::new(),
        change_key: None,
        series_id: None,
        kind: EventKind::Single,
        title: ev.text("SUMMARY").unwrap_or_default().trim().to_string(),
        location: ev.text("LOCATION").unwrap_or_default().trim().to_string(),
        start: times.start,
        end: times.end,
        all_day: times.all_day,
        time_zone: times.time_zone.clone(),
        show_as,
        sensitivity: match ev.get("CLASS").map(|p| p.value.trim().to_ascii_uppercase()).as_deref() {
            Some("PRIVATE") => Sensitivity::Private,
            Some("CONFIDENTIAL") => Sensitivity::Confidential,
            _ => Sensitivity::Normal,
        },
        categories: ev.all("CATEGORIES").flat_map(Property::texts).collect(),
        organizer,
        is_organizer,
        attendees,
        my_response,
        reminder_minutes: reminder_minutes(ev, times),
        online_url: online_url(ev, &description),
        is_cancelled: ev.get("STATUS").is_some_and(|p| p.value.trim().eq_ignore_ascii_case("CANCELLED")),
        preview: crate::preview::snippet(&description),
        has_attachments: ev.get("ATTACH").is_some(),
    }
}

fn person(p: &Property) -> EventPerson {
    EventPerson { name: p.param("CN").unwrap_or_default().to_string(), address: p.address() }
}

fn attendee_kind(p: &Property) -> AttendeeKind {
    let cutype = p.param("CUTYPE").unwrap_or_default().to_ascii_uppercase();
    if cutype == "RESOURCE" || cutype == "ROOM" {
        return AttendeeKind::Resource;
    }
    match p.param("ROLE").unwrap_or_default().to_ascii_uppercase().as_str() {
        "OPT-PARTICIPANT" | "NON-PARTICIPANT" => AttendeeKind::Optional,
        _ => AttendeeKind::Required,
    }
}

pub fn partstat(value: Option<&str>) -> ResponseStatus {
    match value.unwrap_or("NEEDS-ACTION").to_ascii_uppercase().as_str() {
        "ACCEPTED" => ResponseStatus::Accepted,
        "TENTATIVE" => ResponseStatus::Tentative,
        "DECLINED" => ResponseStatus::Declined,
        "DELEGATED" => ResponseStatus::None,
        _ => ResponseStatus::NotResponded,
    }
}

fn show_as(ev: &Component) -> ShowAs {
    let busy = ev
        .get("X-MICROSOFT-CDO-BUSYSTATUS")
        .map(|p| p.value.trim().to_ascii_uppercase());
    match busy.as_deref() {
        Some("FREE") => return ShowAs::Free,
        Some("TENTATIVE") => return ShowAs::Tentative,
        Some("OOF") => return ShowAs::Away,
        Some("WORKINGELSEWHERE") => return ShowAs::WorkingElsewhere,
        Some("BUSY") => return ShowAs::Busy,
        _ => {}
    }
    if ev.get("TRANSP").is_some_and(|p| p.value.trim().eq_ignore_ascii_case("TRANSPARENT")) {
        ShowAs::Free
    } else if ev.get("STATUS").is_some_and(|p| p.value.trim().eq_ignore_ascii_case("TENTATIVE")) {
        ShowAs::Tentative
    } else {
        ShowAs::Busy
    }
}

/// Minutes before the start of the first alarm.
fn reminder_minutes(ev: &Component, times: &EventTimes) -> Option<u32> {
    ev.children("VALARM").find_map(|alarm| {
        let trigger = alarm.get("TRIGGER")?;
        let before = if trigger.param("VALUE").is_some_and(|v| v.eq_ignore_ascii_case("DATE-TIME")) {
            times.start - Zones::default().instant(&DateValue::parse(trigger)?)
        } else {
            let d = parse_duration(&trigger.value)?;
            let related_end = trigger.param("RELATED").is_some_and(|r| r.eq_ignore_ascii_case("END"));
            let from_start = if related_end { (times.end - times.start) + d } else { d };
            -from_start
        };
        Some(before.num_minutes().max(0) as u32)
    })
}

/// A link to join an online meeting: from the properties clients put them
/// in, else the first meeting link in the location or description.
fn online_url(ev: &Component, description: &str) -> Option<String> {
    for name in ["CONFERENCE", "X-GOOGLE-CONFERENCE", "X-MICROSOFT-SKYPETEAMSMEETINGURL", "X-MICROSOFT-ONLINEMEETINGEXTERNALLINK"] {
        if let Some(url) = ev.get(name).map(|p| p.value.trim()).filter(|v| v.starts_with("https://")) {
            return Some(url.to_string());
        }
    }
    let location = ev.text("LOCATION").unwrap_or_default();
    let url = ev.get("URL").map(|p| p.value.clone()).unwrap_or_default();
    let found = [location.as_str(), url.as_str(), description].into_iter().find_map(meeting_link);
    found
}

/// Hosts of online meeting services, and the path a join link starts with.
const MEETING_LINKS: &[(&str, &str)] = &[
    ("teams.microsoft.com", "/l/meetup-join/"),
    ("teams.microsoft.com", "/meet/"),
    ("teams.live.com", "/meet/"),
    ("meet.google.com", "/"),
    ("zoom.us", "/j/"),
    ("zoom.us", "/my/"),
    ("webex.com", "/"),
    ("meet.zoho.com", "/"),
    ("meet.zoho.eu", "/"),
    ("meet.zoho.in", "/"),
    ("meet.zoho.com.au", "/"),
    ("meeting.zoho.com", "/"),
    ("meeting.zoho.eu", "/"),
    ("whereby.com", "/"),
    ("meet.jit.si", "/"),
    ("gotomeet.me", "/"),
    ("meet.goto.com", "/"),
    ("global.gotomeeting.com", "/join/"),
];

pub fn meeting_link(text: &str) -> Option<String> {
    let mut rest = text;
    while let Some(i) = rest.find("https://") {
        let candidate = &rest[i..];
        let end = candidate
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | ')' | ']'))
            .unwrap_or(candidate.len());
        let url = candidate[..end].trim_end_matches(['.', ',', ';']);
        let after_scheme = &url["https://".len()..];
        let (host, path) = after_scheme.split_at(after_scheme.find('/').unwrap_or(after_scheme.len()));
        let host = host.to_ascii_lowercase();
        let matches = MEETING_LINKS.iter().any(|(h, p)| {
            (host == *h || host.ends_with(&format!(".{h}"))) && path.starts_with(p) && path.len() > p.len().max(1)
        });
        if matches {
            return Some(url.to_string());
        }
        rest = &candidate[end.max(1)..];
    }
    None
}

/// The description as HTML: the HTML copy some clients add
/// (`X-ALT-DESC;FMTTYPE=text/html`), else the text with line breaks.
pub fn body_html(ev: &Component) -> String {
    if let Some(html) = ev
        .all("X-ALT-DESC")
        .find(|p| p.param("FMTTYPE").is_some_and(|f| f.eq_ignore_ascii_case("text/html")))
    {
        return html.text();
    }
    let text = ev.text("DESCRIPTION").unwrap_or_default();
    if text.trim().is_empty() {
        return String::new();
    }
    text_to_html(&text)
}

pub fn text_to_html(text: &str) -> String {
    let escaped = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    escaped.lines().map(|l| format!("<div>{}</div>", if l.is_empty() { "<br>" } else { l })).collect()
}

/// HTML as plain text, keeping line breaks.
pub fn html_to_plain(html: &str) -> String {
    /// Stands for a line break until the tags are gone.
    const BREAK: char = '\u{E000}';
    let mut marked = String::with_capacity(html.len());
    let lower = html.to_ascii_lowercase();
    let mut i = 0;
    while i < html.len() {
        if lower[i..].starts_with('<') {
            let end = lower[i..].find('>').map_or(html.len(), |e| i + e + 1);
            // Opening block tags and <br> start a line.
            let tag = &lower[i + 1..end.saturating_sub(1).max(i + 1)];
            let name: String = tag.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            if matches!(name.as_str(), "br" | "p" | "div" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
                marked.push(BREAK);
            }
            marked.push_str(&html[i..end]);
            i = end;
        } else {
            // Line ends in the source are just spaces.
            let c = html[i..].chars().next().unwrap_or(' ');
            marked.push(if c == '\n' || c == '\r' { ' ' } else { c });
            i += c.len_utf8();
        }
    }
    let text = crate::preview::html_to_text(&marked).replace(BREAK, "\n");
    let lines: Vec<String> = text.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    // At most one blank line in a row.
    let mut out: Vec<String> = Vec::new();
    for line in lines {
        if line.is_empty() && out.last().is_none_or(|l| l.is_empty()) {
            continue;
        }
        out.push(line);
    }
    out.join("\n").trim().to_string()
}

// ── Writing ──────────────────────────────────────────────────────────────────

/// A new `VEVENT` with its identity and stamps.
pub fn new_event(uid: &str, now: DateTime<Utc>) -> Component {
    let mut ev = Component::new("VEVENT");
    ev.push(Property::new("UID", uid));
    ev.push(Property::new("DTSTAMP", utc_stamp(now)));
    ev.push(Property::new("CREATED", utc_stamp(now)));
    ev.push(Property::new("SEQUENCE", "0"));
    ev
}

/// Mark a `VEVENT` changed (`DTSTAMP`, `LAST-MODIFIED`; `SEQUENCE` too when
/// attendees should see a new version).
pub fn touch(ev: &mut Component, bump_sequence: bool, now: DateTime<Utc>) {
    ev.set(Property::new("DTSTAMP", utc_stamp(now)));
    ev.set(Property::new("LAST-MODIFIED", utc_stamp(now)));
    if bump_sequence {
        let seq = sequence(ev);
        ev.set(Property::new("SEQUENCE", (seq + 1).to_string()));
    }
}

pub fn sequence(ev: &Component) -> u32 {
    ev.get("SEQUENCE").and_then(|p| p.value.trim().parse().ok()).unwrap_or(0)
}

/// The editor's start and end as iCalendar values: dates for all-day
/// events, wall-clock times in the event's zone (which then needs a
/// `VTIMEZONE`, returned), else UTC.
pub fn input_times(input: &EventInput) -> Result<(DateValue, DateValue, Option<Tz>), String> {
    if input.all_day {
        let date = |s: &str| {
            NaiveDate::parse_from_str(s.get(..10).unwrap_or(s), "%Y-%m-%d").map_err(|_| format!("Not a date: {s}"))
        };
        let start = date(&input.start)?;
        let end = date(&input.end)?.max(start + Duration::days(1));
        return Ok((DateValue::Date(start), DateValue::Date(end), None));
    }
    let instant = |s: &str| {
        DateTime::parse_from_rfc3339(s).map(|t| t.to_utc()).map_err(|_| format!("Not a date and time: {s}"))
    };
    let (start, end) = (instant(&input.start)?, instant(&input.end)?);
    let end = end.max(start);
    match input.time_zone.as_deref().and_then(crate::calendar::tz::zone) {
        Some(tz) if tz.name() != "UTC" && tz.name() != "Etc/UTC" => Ok((
            DateValue::Zoned(start.with_timezone(&tz).naive_local(), tz.name().to_string()),
            DateValue::Zoned(end.with_timezone(&tz).naive_local(), tz.name().to_string()),
            Some(tz),
        )),
        _ => Ok((DateValue::Utc(start), DateValue::Utc(end), None)),
    }
}

/// Apply the editor's fields to a `VEVENT`.  What the editor doesn't show
/// stays as it is.  Times: see [`input_times`] (the caller adds the zone's
/// `VTIMEZONE`).  Recurrence and attendees are set by the caller.
pub fn apply_input(ev: &mut Component, input: &EventInput, start: &DateValue, end: &DateValue) {
    ev.set_text("SUMMARY", input.title.trim());
    ev.set_text("LOCATION", input.location.trim());
    ev.set(start.to_property("DTSTART"));
    ev.set(end.to_property("DTEND"));
    ev.remove("DURATION");
    match input.sensitivity {
        Sensitivity::Private => ev.set(Property::new("CLASS", "PRIVATE")),
        Sensitivity::Confidential => ev.set(Property::new("CLASS", "CONFIDENTIAL")),
        Sensitivity::Normal | Sensitivity::Personal => ev.remove("CLASS"),
    }
    if let Some(html) = &input.body_html {
        set_description(ev, html);
    }
    apply_personal(ev, input, start.is_date());
}

/// What an attendee may change on their copy: show as, categories, reminder.
pub fn apply_personal(ev: &mut Component, input: &EventInput, all_day: bool) {
    let (transp, busy) = match input.show_as {
        ShowAs::Free => ("TRANSPARENT", "FREE"),
        ShowAs::Tentative => ("OPAQUE", "TENTATIVE"),
        ShowAs::Away => ("OPAQUE", "OOF"),
        ShowAs::WorkingElsewhere => ("OPAQUE", "WORKINGELSEWHERE"),
        ShowAs::Busy | ShowAs::Unknown => ("OPAQUE", "BUSY"),
    };
    ev.set(Property::new("TRANSP", transp));
    ev.set(Property::new("X-MICROSOFT-CDO-BUSYSTATUS", busy));
    let categories: Vec<String> = input.categories.iter().map(|c| c.trim()).filter(|c| !c.is_empty()).map(escape).collect();
    if categories.is_empty() {
        ev.remove("CATEGORIES");
    } else {
        ev.set(Property::new("CATEGORIES", categories.join(",")));
    }
    set_reminder(ev, input.reminder_minutes, all_day);
}

fn set_reminder(ev: &mut Component, minutes: Option<u32>, _all_day: bool) {
    ev.components.retain(|c| c.name != "VALARM");
    if let Some(m) = minutes {
        let mut alarm = Component::new("VALARM");
        alarm.push(Property::new("ACTION", "DISPLAY"));
        alarm.push(Property::text_value("DESCRIPTION", "Reminder"));
        alarm.push(Property::new("TRIGGER", format_duration(-Duration::minutes(m as i64))).with_param("RELATED", "START"));
        ev.components.push(alarm);
    }
}

/// The description: plain text, plus the HTML for clients that show it.
pub fn set_description(ev: &mut Component, html: &str) {
    let text = html_to_plain(html);
    ev.set_text("DESCRIPTION", &text);
    ev.properties.retain(|p| !(p.name == "X-ALT-DESC"));
    let has_markup = html.contains('<') && text_to_html(&text) != html.trim();
    if !text.is_empty() && has_markup {
        ev.push(Property::text_value("X-ALT-DESC", html).with_param("FMTTYPE", "text/html"));
    }
}

/// Set the people invited: you as organizer, each invitee as an attendee
/// (keeping the answers of those already invited).  No one: not a meeting.
pub fn set_attendees(ev: &mut Component, invitees: &[Invitee], me: &Identity) {
    let previous: Vec<Property> = ev.all("ATTENDEE").cloned().collect();
    ev.remove("ATTENDEE");
    let people: Vec<&Invitee> = invitees.iter().filter(|i| !i.address.trim().is_empty() && !me.is_me(&i.address)).collect();
    if people.is_empty() {
        ev.remove("ORGANIZER");
        return;
    }
    if ev.get("ORGANIZER").is_none_or(|o| me.is_me(&o.address())) {
        let mut organizer = Property::new("ORGANIZER", format!("mailto:{}", me.address()));
        if !me.name.trim().is_empty() {
            organizer.set_param("CN", me.name.trim());
        }
        ev.set(organizer);
    }
    for invitee in people {
        let address = invitee.address.trim();
        let mut p = Property::new("ATTENDEE", format!("mailto:{address}"));
        if !invitee.name.trim().is_empty() {
            p.set_param("CN", invitee.name.trim());
        }
        let (cutype, role) = match invitee.kind {
            AttendeeKind::Required => ("INDIVIDUAL", "REQ-PARTICIPANT"),
            AttendeeKind::Optional => ("INDIVIDUAL", "OPT-PARTICIPANT"),
            AttendeeKind::Resource => ("RESOURCE", "REQ-PARTICIPANT"),
        };
        p.set_param("CUTYPE", cutype);
        p.set_param("ROLE", role);
        let before = previous.iter().find(|b| b.address().eq_ignore_ascii_case(address));
        match before.and_then(|b| b.param("PARTSTAT")) {
            Some(answer) => p.set_param("PARTSTAT", answer.to_string()),
            None => {
                p.set_param("PARTSTAT", "NEEDS-ACTION");
                p.set_param("RSVP", "TRUE");
            }
        }
        ev.push(p);
    }
}

/// Your answer on your copy of an invitation (`ACCEPTED`, `TENTATIVE`,
/// `DECLINED`).  Adds you when the invitation reached you another way (a list).
pub fn set_partstat(ev: &mut Component, me: &Identity, answer: &str) {
    if let Some(p) = ev.properties.iter_mut().find(|p| p.name == "ATTENDEE" && me.is_me(&p.address())) {
        p.set_param("PARTSTAT", answer);
        p.remove_param("RSVP");
        return;
    }
    let mut p = Property::new("ATTENDEE", format!("mailto:{}", me.address()));
    if !me.name.is_empty() {
        p.set_param("CN", me.name.clone());
    }
    p.set_param("PARTSTAT", answer);
    ev.push(p);
}

pub fn rsvp_partstat(rsvp: crate::calendar::Rsvp) -> &'static str {
    match rsvp {
        crate::calendar::Rsvp::Accept => "ACCEPTED",
        crate::calendar::Rsvp::Tentative => "TENTATIVE",
        crate::calendar::Rsvp::Decline => "DECLINED",
    }
}

/// Tokushi sends this event's meeting emails itself (RFC 6638
/// `SCHEDULE-AGENT=CLIENT`), so a server that would also send them doesn't:
/// on the attendees when it's your meeting, else on the organizer (your
/// answers).
pub fn take_scheduling(ev: &mut Component, me: &Identity) {
    let mine = ev.get("ORGANIZER").is_none_or(|o| me.is_me(&o.address()));
    for p in ev.properties.iter_mut() {
        let applies = if mine { p.name == "ATTENDEE" } else { p.name == "ORGANIZER" };
        if applies {
            p.set_param("SCHEDULE-AGENT", "CLIENT");
        }
    }
}

/// Without the server-side scheduling parameters (for emails).
pub fn without_scheduling_params(ev: &mut Component) {
    for p in ev.properties.iter_mut().filter(|p| p.name == "ATTENDEE" || p.name == "ORGANIZER") {
        for name in ["SCHEDULE-AGENT", "SCHEDULE-STATUS", "SCHEDULE-FORCE-SEND"] {
            p.remove_param(name);
        }
    }
}

/// The addresses invited to an event (not the organizer).
pub fn attendee_addresses(ev: &Component) -> Vec<String> {
    let organizer = ev.get("ORGANIZER").map(Property::address).unwrap_or_default();
    ev.all("ATTENDEE")
        .map(Property::address)
        .filter(|a| !a.is_empty() && !a.eq_ignore_ascii_case(&organizer))
        .collect()
}

/// Midnight of a date as UTC (all-day values float).
pub fn date_instant(date: NaiveDate) -> DateTime<Utc> {
    date.and_time(NaiveTime::MIN).and_utc()
}
