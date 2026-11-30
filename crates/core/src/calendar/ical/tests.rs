use chrono::{DateTime, NaiveDate, Utc};

use super::*;
use crate::calendar::{
    AttendeeKind, DayOfWeek, EventInput, Frequency, InviteKind, Invitee, Recurrence, ResponseStatus, Rsvp, Sensitivity,
    ShowAs, WeekOfMonth,
};

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().to_utc()
}

fn me() -> Identity {
    Identity::new("Ana Example", "ana@example.com")
}

const MEETING: &str = "BEGIN:VCALENDAR\r
VERSION:2.0\r
PRODID:-//Test//EN\r
BEGIN:VTIMEZONE\r
TZID:Europe/Berlin\r
BEGIN:STANDARD\r
DTSTART:19701025T030000\r
TZOFFSETFROM:+0200\r
TZOFFSETTO:+0100\r
RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\r
END:STANDARD\r
END:VTIMEZONE\r
BEGIN:VEVENT\r
UID:abc-123@example.com\r
DTSTAMP:20261101T120000Z\r
SEQUENCE:2\r
SUMMARY:Planning\\, Q1\r
LOCATION:Room 4\r
DESCRIPTION:Agenda:\\n1. Budget\\nJoin: https://teams.microsoft.com/l/meetup-j\r
 oin/19%3ameeting_abc/0?context=x\r
DTSTART;TZID=Europe/Berlin:20261201T090000\r
DTEND;TZID=Europe/Berlin:20261201T100000\r
ORGANIZER;CN=\"Lee, Sam\":mailto:sam@example.com\r
ATTENDEE;CN=Sam;PARTSTAT=ACCEPTED:mailto:sam@example.com\r
ATTENDEE;CN=Ana Example;ROLE=REQ-PARTICIPANT;PARTSTAT=TENTATIVE;RSVP=TRUE:MAILTO:Ana@Example.com\r
ATTENDEE;CN=Bo;ROLE=OPT-PARTICIPANT;PARTSTAT=NEEDS-ACTION:mailto:bo@example.com\r
ATTENDEE;CUTYPE=ROOM;CN=Room 4:mailto:room4@example.com\r
CATEGORIES:Work,Plans\r
CLASS:PRIVATE\r
X-UNKNOWN;X-P=1:keep me\r
BEGIN:VALARM\r
ACTION:DISPLAY\r
TRIGGER:-PT10M\r
END:VALARM\r
END:VEVENT\r
END:VCALENDAR\r
";

#[test]
fn parses_folded_lines_params_and_text() {
    let cal = Component::parse(MEETING).unwrap();
    assert_eq!(cal.name, "VCALENDAR");
    let ev = cal.children("VEVENT").next().unwrap();
    assert_eq!(ev.text("SUMMARY").unwrap(), "Planning, Q1");
    assert!(ev.text("DESCRIPTION").unwrap().contains("meetup-join/19%3ameeting_abc"));
    assert_eq!(ev.get("ORGANIZER").unwrap().param("CN"), Some("Lee, Sam"));
    assert_eq!(ev.get("CATEGORIES").unwrap().texts(), ["Work", "Plans"]);
    assert_eq!(ev.children("VALARM").count(), 1);
}

#[test]
fn writes_back_what_it_read() {
    let cal = Component::parse(MEETING).unwrap();
    let written = cal.to_ics();
    assert!(written.lines().all(|l| l.len() <= 76), "folded at 75 octets");
    assert!(written.contains("ORGANIZER;CN=\"Lee, Sam\":mailto:sam@example.com"));
    assert!(written.contains("X-UNKNOWN;X-P=1:keep me"));
    assert_eq!(Component::parse(&written).unwrap(), cal);
    // Multi-byte characters aren't split by folding.
    let mut ev = Component::new("VEVENT");
    ev.set_text("SUMMARY", &"日本語のタイトル".repeat(10));
    let text = ev.to_ics();
    assert_eq!(Component::parse(&text).unwrap().text("SUMMARY").unwrap(), "日本語のタイトル".repeat(10));
}

#[test]
fn reads_a_meeting() {
    let cal = Component::parse(MEETING).unwrap();
    let zones = Zones::of(&cal);
    let ev = cal.children("VEVENT").next().unwrap();
    let times = event_times(ev, &zones).unwrap();
    assert_eq!(times.start, at("2026-12-01T08:00:00Z"));
    assert_eq!(times.end, at("2026-12-01T09:00:00Z"));
    assert_eq!(times.time_zone.as_deref(), Some("Europe/Berlin"));
    let e = read_event(ev, &times, &me());
    assert_eq!(e.title, "Planning, Q1");
    assert!(!e.is_organizer);
    assert_eq!(e.organizer.as_ref().unwrap().name, "Lee, Sam");
    // The organizer isn't listed as an attendee.
    assert_eq!(e.attendees.len(), 3);
    assert_eq!(e.attendees[0].response, ResponseStatus::Tentative);
    assert_eq!(e.attendees[1].kind, AttendeeKind::Optional);
    assert_eq!(e.attendees[2].kind, AttendeeKind::Resource);
    assert_eq!(e.my_response, ResponseStatus::Tentative);
    assert_eq!(e.show_as, ShowAs::Tentative);
    assert_eq!(e.sensitivity, Sensitivity::Private);
    assert_eq!(e.reminder_minutes, Some(10));
    assert_eq!(e.categories, ["Work", "Plans"]);
    assert_eq!(e.online_url.as_deref(), Some("https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc/0?context=x"));
    assert!(e.preview.starts_with("Agenda: 1. Budget"));
}

#[test]
fn zones_from_windows_names_paths_and_custom_definitions() {
    let ics = r#"BEGIN:VCALENDAR
BEGIN:VTIMEZONE
TZID:(UTC-05:00) Eastern Time (US & Canada)
BEGIN:STANDARD
DTSTART:16010101T020000
TZOFFSETFROM:-0400
TZOFFSETTO:-0500
RRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=1SU;BYMONTH=11
END:STANDARD
BEGIN:DAYLIGHT
DTSTART:16010101T020000
TZOFFSETFROM:-0500
TZOFFSETTO:-0400
RRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=2SU;BYMONTH=3
END:DAYLIGHT
END:VTIMEZONE
BEGIN:VEVENT
UID:1
DTSTART;TZID="(UTC-05:00) Eastern Time (US & Canada)":20260710T090000
DURATION:PT30M
END:VEVENT
BEGIN:VEVENT
UID:2
DTSTART;TZID="(UTC-05:00) Eastern Time (US & Canada)":20261210T090000
END:VEVENT
BEGIN:VEVENT
UID:3
DTSTART;TZID=W. Europe Standard Time:20260710T090000
END:VEVENT
BEGIN:VEVENT
UID:4
DTSTART;TZID=/mozilla.org/20050126_1/America/New_York:20260710T090000
END:VEVENT
END:VCALENDAR"#;
    let cal = Component::parse(ics).unwrap();
    let zones = Zones::of(&cal);
    let starts: Vec<(DateTime<Utc>, Option<String>)> = cal
        .children("VEVENT")
        .map(|e| event_times(e, &zones).unwrap())
        .map(|t| (t.start, t.time_zone))
        .collect();
    assert_eq!(starts[0].0, at("2026-07-10T13:00:00Z"), "summer: UTC-4");
    assert_eq!(starts[0].1, None, "a custom zone has no IANA name");
    assert_eq!(starts[1].0, at("2026-12-10T14:00:00Z"), "winter: UTC-5");
    assert_eq!(starts[2], (at("2026-07-10T07:00:00Z"), Some("Europe/Berlin".into())));
    assert_eq!(starts[3], (at("2026-07-10T13:00:00Z"), Some("America/New_York".into())));
    let first = cal.children("VEVENT").next().unwrap();
    let t = event_times(first, &zones).unwrap();
    assert_eq!(t.end - t.start, chrono::Duration::minutes(30));
}

#[test]
fn all_day_events_float() {
    let ics = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:d\nDTSTART;VALUE=DATE:20261224\nDTEND;VALUE=DATE:20261227\nTRANSP:TRANSPARENT\nEND:VEVENT\nEND:VCALENDAR";
    let cal = Component::parse(ics).unwrap();
    let ev = cal.children("VEVENT").next().unwrap();
    let t = event_times(ev, &Zones::of(&cal)).unwrap();
    assert!(t.all_day);
    assert_eq!((t.start, t.end), (at("2026-12-24T00:00:00Z"), at("2026-12-27T00:00:00Z")));
    let e = read_event(ev, &t, &me());
    assert!(e.is_organizer, "no organizer: your own event");
    assert_eq!(e.my_response, ResponseStatus::Organizer);
    assert_eq!(e.show_as, ShowAs::Free);
    // No DTEND: one day.
    let one = Component::parse("BEGIN:VEVENT\nDTSTART;VALUE=DATE:20261224\nEND:VEVENT").unwrap();
    let t = event_times(&one, &Zones::default()).unwrap();
    assert_eq!(t.end, at("2026-12-25T00:00:00Z"));
}

#[test]
fn generated_zones_match_the_real_ones() {
    for name in ["Europe/Berlin", "America/New_York", "Australia/Sydney", "Asia/Tokyo", "America/Sao_Paulo"] {
        let tz: chrono_tz::Tz = name.parse().unwrap();
        let mut vtz = vtimezone(tz, 2026);
        // Under another name, so it's read as a custom zone.
        vtz.set(Property::new("TZID", "Custom"));
        let mut cal = Component::new("VCALENDAR");
        cal.components.push(vtz);
        let zones = Zones::of(&cal);
        let custom = zones.resolve("Custom");
        assert!(matches!(custom, Zone::Custom(_)), "{name}");
        for month in 1..=12 {
            for hour in [0, 12] {
                let local = NaiveDate::from_ymd_opt(2027, month, 15).unwrap().and_hms_opt(hour, 30, 0).unwrap();
                let real = Zone::Iana(tz).to_utc(local);
                assert_eq!(custom.to_utc(local), real, "{name} {local}");
                assert_eq!(custom.to_local(real), local, "{name} {local}");
            }
        }
    }
    let berlin = vtimezone("Europe/Berlin".parse().unwrap(), 2026).to_ics();
    assert!(berlin.contains("RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU"), "{berlin}");
    assert!(berlin.contains("TZNAME:CEST"));
}

#[test]
fn durations() {
    assert_eq!(parse_duration("-PT15M"), Some(chrono::Duration::minutes(-15)));
    assert_eq!(parse_duration("P1W"), Some(chrono::Duration::days(7)));
    assert_eq!(parse_duration("P1DT2H"), Some(chrono::Duration::hours(26)));
    assert_eq!(parse_duration("PT"), Some(chrono::Duration::zero()));
    assert_eq!(parse_duration("15M"), None);
    assert_eq!(format_duration(chrono::Duration::minutes(-90)), "-PT1H30M");
    assert_eq!(format_duration(chrono::Duration::days(1)), "P1D");
}

fn dtstart(s: &str) -> DateValue {
    DateValue::parse(&Property::new("DTSTART", s).with_param("TZID", "Europe/Berlin")).unwrap()
}

#[test]
fn rrules_as_recurrences_and_back() {
    let zones = Zones::default();
    let start = dtstart("20261201T090000"); // a Tuesday
    let rec = |rule: &str| recurrence_from_rrule(rule, &start, &zones);

    let weekly = rec("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE;UNTIL=20270301T075959Z").unwrap();
    assert_eq!(weekly.frequency, Frequency::Weekly);
    assert_eq!(weekly.interval, 2);
    assert_eq!(weekly.days_of_week, [DayOfWeek::Monday, DayOfWeek::Wednesday]);
    assert_eq!(weekly.until.as_deref(), Some("2027-03-01"));

    let workdays = rec("FREQ=DAILY;BYDAY=MO,TU,WE,TH,FR").unwrap();
    assert_eq!((workdays.frequency, workdays.days_of_week.len()), (Frequency::Weekly, 5));

    let monthly = rec("FREQ=MONTHLY;BYDAY=TU;BYSETPOS=-1;COUNT=5").unwrap();
    assert_eq!(monthly.week_of_month, Some(WeekOfMonth::Last));
    assert_eq!(monthly.days_of_week, [DayOfWeek::Tuesday]);
    assert_eq!(monthly.count, Some(5));
    assert_eq!(rec("FREQ=MONTHLY").unwrap().day_of_month, Some(1));

    let yearly = rec("FREQ=YEARLY;BYMONTH=3;BYDAY=2SU").unwrap();
    assert_eq!((yearly.month, yearly.week_of_month), (Some(3), Some(WeekOfMonth::Second)));
    assert_eq!(rec("FREQ=YEARLY").unwrap().month, Some(12));

    assert!(rec("FREQ=HOURLY").is_none());
    assert!(rec("FREQ=MONTHLY;BYMONTHDAY=1,15").is_none());
    assert!(rec("FREQ=WEEKLY;BYHOUR=9").is_none());

    // And back.
    let mut r = Recurrence {
        frequency: Frequency::Weekly,
        interval: 1,
        days_of_week: vec![DayOfWeek::Tuesday, DayOfWeek::Thursday],
        day_of_month: None,
        week_of_month: None,
        month: None,
        until: Some("2026-12-31".into()),
        count: None,
    };
    let text = rrule_text(&r, &start, &zones);
    assert_eq!(text, "FREQ=WEEKLY;BYDAY=TU,TH;UNTIL=20261231T225959Z");
    assert_eq!(recurrence_from_rrule(&text, &start, &zones).unwrap(), r);
    r.frequency = Frequency::Monthly;
    r.week_of_month = Some(WeekOfMonth::First);
    r.until = None;
    r.count = Some(3);
    assert_eq!(rrule_text(&r, &start, &zones), "FREQ=MONTHLY;BYDAY=1TU;COUNT=3");
    let all_day = DateValue::Date(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap());
    assert_eq!(until_value(NaiveDate::from_ymd_opt(2027, 1, 5).unwrap(), &all_day, &zones), "20270105");
}

fn input() -> EventInput {
    EventInput {
        calendar_id: "c".into(),
        title: " Lunch ".into(),
        location: "Café".into(),
        start: "2026-12-03T11:30:00Z".into(),
        end: "2026-12-03T12:30:00Z".into(),
        all_day: false,
        time_zone: Some("Europe/Berlin".into()),
        show_as: ShowAs::Away,
        sensitivity: Sensitivity::Normal,
        categories: vec!["Food, mostly".into()],
        reminder_minutes: Some(30),
        body_html: Some("<div>Bring <b>cake</b></div><div>please</div>".into()),
        recurrence: None,
        attendees: None,
        online_meeting: None,
    }
}

#[test]
fn applies_the_editor_and_keeps_the_rest() {
    let cal = Component::parse(MEETING).unwrap();
    let mut ev = cal.children("VEVENT").next().unwrap().clone();
    let input = input();
    let (start, end, tz) = input_times(&input).unwrap();
    assert_eq!(tz.map(|t| t.name()), Some("Europe/Berlin"));
    apply_input(&mut ev, &input, &start, &end);
    assert_eq!(ev.get("DTSTART").unwrap().value, "20261203T123000");
    assert_eq!(ev.get("DTSTART").unwrap().param("TZID"), Some("Europe/Berlin"));
    assert_eq!(ev.text("SUMMARY").unwrap(), "Lunch");
    assert_eq!(ev.get("CATEGORIES").unwrap().texts(), ["Food, mostly"]);
    assert_eq!(ev.get("X-MICROSOFT-CDO-BUSYSTATUS").unwrap().value, "OOF");
    assert!(ev.get("CLASS").is_none());
    assert_eq!(ev.text("DESCRIPTION").unwrap(), "Bring cake\nplease");
    assert!(ev.get("X-ALT-DESC").is_some());
    assert_eq!(ev.get("X-UNKNOWN").unwrap().value, "keep me");
    let alarms: Vec<_> = ev.children("VALARM").collect();
    assert_eq!(alarms.len(), 1);
    assert_eq!(alarms[0].get("TRIGGER").unwrap().value, "-PT30M");

    // All-day.
    let mut all_day = input.clone();
    all_day.all_day = true;
    all_day.start = "2026-12-24".into();
    all_day.end = "2026-12-24".into();
    let (s, e, tz) = input_times(&all_day).unwrap();
    assert!(tz.is_none());
    assert_eq!((s.value_text(), e.value_text()), ("20261224".into(), "20261225".into()));
}

#[test]
fn invites_keep_answers_and_add_an_organizer() {
    let cal = Component::parse(MEETING).unwrap();
    let mut ev = cal.children("VEVENT").next().unwrap().clone();
    let me = Identity::new("Sam Lee", "sam@example.com");
    set_attendees(&mut ev, &[
        Invitee { name: "Bo".into(), address: "bo@example.com".into(), kind: AttendeeKind::Required },
        Invitee { name: "New".into(), address: "new@example.com".into(), kind: AttendeeKind::Optional },
        Invitee { name: "Me".into(), address: "SAM@example.com".into(), kind: AttendeeKind::Required },
    ], &me);
    let attendees: Vec<&Property> = ev.all("ATTENDEE").collect();
    assert_eq!(attendees.len(), 2, "you aren't your own attendee");
    assert_eq!(attendees[0].param("PARTSTAT"), Some("NEEDS-ACTION"));
    assert_eq!(attendees[0].param("ROLE"), Some("REQ-PARTICIPANT"));
    assert_eq!(attendees[1].param("RSVP"), Some("TRUE"));
    assert_eq!(attendee_addresses(&ev), ["bo@example.com", "new@example.com"]);
    set_attendees(&mut ev, &[], &me);
    assert!(ev.get("ORGANIZER").is_none() && ev.get("ATTENDEE").is_none());

    let mut invited = cal.children("VEVENT").next().unwrap().clone();
    set_partstat(&mut invited, &super::super::ical::Identity::new("Ana", "ana@example.com"), "ACCEPTED");
    let mine = invited.all("ATTENDEE").find(|p| p.address().eq_ignore_ascii_case("ana@example.com")).unwrap();
    assert_eq!(mine.param("PARTSTAT"), Some("ACCEPTED"));
    assert_eq!(mine.param("RSVP"), None);
}

#[test]
fn reads_invitations_from_email() {
    let request = MEETING.replace("PRODID:-//Test//EN", "PRODID:-//Test//EN\r\nMETHOD:REQUEST");
    let invite = parse_invite(&request, &me()).unwrap();
    assert_eq!((invite.kind, invite.uid.as_str(), invite.series), (InviteKind::Request, "abc-123@example.com", false));
    assert_eq!(invite.event.remote_id, "abc-123@example.com");
    assert_eq!(invite.sequence, 2);
    assert!(parse_invite(MEETING, &me()).is_none(), "no METHOD: not a meeting message");

    let reply = "BEGIN:VCALENDAR\nMETHOD:REPLY\nBEGIN:VEVENT\nUID:u1\nRECURRENCE-ID:20261208T080000Z\nDTSTART:20261208T080000Z\n\
                 ORGANIZER:mailto:ana@example.com\nATTENDEE;CN=Bo;PARTSTAT=DECLINED:mailto:bo@example.com\nEND:VEVENT\nEND:VCALENDAR";
    let invite = parse_invite(reply, &me()).unwrap();
    assert_eq!(invite.kind, InviteKind::Response);
    assert_eq!(invite.occurrence.as_deref(), Some("20261208T080000Z"));
    assert_eq!(invite.event.remote_id, "u1#20261208T080000Z");
    let answer = invite.answer.unwrap();
    assert_eq!((answer.address.as_str(), answer.response), ("bo@example.com", ResponseStatus::Declined));
}

#[test]
fn occurrence_ids() {
    let zones = Zones::default();
    let rid = DateValue::Utc(at("2026-12-08T08:00:00Z"));
    assert_eq!(occurrence_id("a#b", &rid, &zones), "a#b#20261208T080000Z");
    assert_eq!(split_occurrence("a#b#20261208T080000Z"), ("a#b", Some("20261208T080000Z")));
    assert_eq!(split_occurrence("x#20261208"), ("x", Some("20261208")));
    assert_eq!(split_occurrence("plain#uid"), ("plain#uid", None));
}

#[test]
fn writes_meeting_messages() {
    let cal = Component::parse(MEETING).unwrap();
    let ev = cal.children("VEVENT").next().unwrap();
    let now = at("2026-11-29T10:00:00Z");

    let request = itip_request(&cal);
    assert_eq!(request.get("METHOD").unwrap().value, "REQUEST");
    assert_eq!(request.children("VTIMEZONE").count(), 1);
    assert_eq!(request.children("VEVENT").next().unwrap().children("VALARM").count(), 0, "your alarms stay yours");

    let reply = itip_reply(&cal, ev, &me(), "DECLINED", "Away that week", None, now);
    let rev = reply.children("VEVENT").next().unwrap();
    assert_eq!(reply.get("METHOD").unwrap().value, "REPLY");
    assert_eq!(rev.all("ATTENDEE").count(), 1);
    assert_eq!(rev.get("ATTENDEE").unwrap().param("PARTSTAT"), Some("DECLINED"));
    assert_eq!(rev.text("COMMENT").unwrap(), "Away that week");
    assert_eq!(rev.get("UID").unwrap().value, "abc-123@example.com");

    let new_start = DateValue::Utc(at("2026-12-02T08:00:00Z"));
    let new_end = DateValue::Utc(at("2026-12-02T09:00:00Z"));
    let counter = itip_reply(&cal, ev, &me(), "TENTATIVE", "", Some((new_start, new_end)), now);
    assert_eq!(counter.get("METHOD").unwrap().value, "COUNTER");
    assert_eq!(counter.children("VEVENT").next().unwrap().get("DTSTART").unwrap().value, "20261202T080000Z");

    let one = DateValue::Zoned(NaiveDate::from_ymd_opt(2026, 12, 8).unwrap().and_hms_opt(9, 0, 0).unwrap(), "Europe/Berlin".into());
    let cancel = itip_cancel(&cal, Some(&one), Some(&["bo@example.com".into()]), "Sorry", now).unwrap();
    let cev = cancel.children("VEVENT").next().unwrap();
    assert_eq!(cev.get("STATUS").unwrap().value, "CANCELLED");
    assert_eq!(cev.get("SEQUENCE").unwrap().value, "3");
    assert_eq!(cev.get("RECURRENCE-ID").unwrap().value, "20261208T090000");
    assert_eq!(cev.get("DTEND").unwrap().value, "20261208T100000");
    assert_eq!(cev.all("ATTENDEE").count(), 1);

    let event = parse_invite(&request.to_ics(), &me()).unwrap().event;
    let mail = meeting_mail(MeetingMail::Answer(Rsvp::Decline), &event, "Ana Example", "Away that week");
    assert_eq!(mail.subject, "Declined: Planning, Q1");
    assert!(mail.text.contains("When: Tuesday 1 December 2026, 09:00–10:00 (Europe/Berlin)"), "{}", mail.text);
    assert!(mail.text.ends_with("Away that week"));
}

#[test]
fn html_descriptions_as_text() {
    assert_eq!(html_to_plain("<p>One</p><p>Two &amp; three</p>"), "One\nTwo & three");
    assert_eq!(html_to_plain("<div>a</div><div><br></div><div>b</div>"), "a\n\nb");
    assert_eq!(html_to_plain("line\none<br>two"), "line one\ntwo");
    assert_eq!(text_to_html("a <b>\n\nc"), "<div>a &lt;b&gt;</div><div><br></div><div>c</div>");
}

#[test]
fn finds_meeting_links() {
    assert_eq!(meeting_link("Join at https://us02web.zoom.us/j/123?pwd=x."), Some("https://us02web.zoom.us/j/123?pwd=x".into()));
    assert_eq!(meeting_link("https://meet.google.com/abc-defg-hij"), Some("https://meet.google.com/abc-defg-hij".into()));
    assert_eq!(meeting_link("https://example.com/zoom.us/j/1 and https://zoom.us/"), None);
}
