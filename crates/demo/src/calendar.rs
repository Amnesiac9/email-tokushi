//! The demo's calendars: a work week of meetings, a shared team calendar and
//! a few personal plans, dated around today.  Everything is fictional.

use std::collections::HashMap;

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveTime, TimeZone, Utc};
use tokushi_core::calendar::{
    Attendee, AttendeeKind, CalendarProvider, CalendarSink, CalendarSyncRequest, EventKind, EventPerson, RemoteCalendar,
    RemoteEvent, ResponseStatus, Sensitivity, ShowAs,
};

const ME: (&str, &str) = ("Alex Rivera", "alex@kumostudio.example");
const MINA: (&str, &str) = ("Mina Okada", "mina@kumostudio.example");
const JUN: (&str, &str) = ("Jun Sato", "jun@kumostudio.example");
const PRIYA: (&str, &str) = ("Priya Nair", "priya@kumostudio.example");
const HARBOR: (&str, &str) = ("Dana Whitfield", "dana@harborandpine.example");
const TEAMS: &str = "https://meet.kumostudio.example/j/";

pub struct DemoCalendar {
    calendars: Vec<RemoteCalendar>,
    events:    HashMap<String, Vec<RemoteEvent>>,
}

impl DemoCalendar {
    /// Calendars of a demo account (empty for accounts without any).
    pub fn new(account_id: &str) -> Self {
        let mut demo = Self { calendars: Vec::new(), events: HashMap::new() };
        if account_id == "demo-work" {
            demo.work();
        }
        demo
    }

    fn calendar(&mut self, id: &str, name: &str, color: Option<&str>, can_edit: bool, owner: (&str, &str)) {
        self.calendars.push(RemoteCalendar {
            id:         id.into(),
            name:       name.into(),
            color:      color.map(Into::into),
            can_edit,
            is_default: self.calendars.is_empty(),
            owner:      Some(person(owner)),
        });
    }

    fn add(&mut self, calendar: &str, event: RemoteEvent) {
        self.events.entry(calendar.into()).or_default().push(event);
    }

    fn work(&mut self) {
        self.calendar("calendar", "Calendar", None, true, ME);
        self.calendar("team", "Kumo team", Some("#36a39d"), false, MINA);
        self.calendar("personal", "Personal", Some("#d6679c"), true, ME);
        let monday = this_monday();

        // Weekday standups and the weekly design review, two weeks back to six ahead.
        for week in -2..6 {
            let start = monday + Duration::weeks(week);
            for day in 0..5 {
                let date = start + Duration::days(day);
                let mut e = meeting(&format!("standup-{date}"), "Daily standup", at(date, 9, 30), 15, MINA);
                e.series_id = Some("standup".into());
                e.kind = EventKind::Occurrence;
                e.online_url = Some(format!("{TEAMS}standup"));
                e.preview = "Yesterday, today, blockers. Keep it to fifteen minutes.".into();
                self.add("calendar", e);
            }
            let date = start + Duration::days(1);
            let mut e = meeting(&format!("review-{date}"), "Design review", at(date, 14, 0), 60, ME);
            e.series_id = Some("review".into());
            e.kind = EventKind::Occurrence;
            e.location = "Studio 2".into();
            e.categories = vec!["Design".into()];
            e.attendees.push(attendee(PRIYA, AttendeeKind::Optional, ResponseStatus::Tentative));
            self.add("calendar", e);
        }

        let day = |n: i64| monday + Duration::days(n);
        let mut lunch = single("lunch", "Lunch with Priya", at(day(2), 12, 30), 60);
        lunch.location = "Bento & Co.".into();
        self.add("calendar", lunch);

        let mut workshop = meeting("workshop", "Brand workshop: Harbor & Pine", at(day(2), 13, 0), 90, HARBOR);
        workshop.attendees.push(attendee(HARBOR, AttendeeKind::Required, ResponseStatus::Organizer));
        workshop.my_response = ResponseStatus::Accepted;
        workshop.is_organizer = false;
        workshop.location = "Harbor & Pine office, 4th floor".into();
        workshop.categories = vec!["Client".into()];
        workshop.preview = "Agenda: mood boards, type pairings, and the logo shortlist. Bring the printed proofs.".into();
        self.add("calendar", workshop);

        let mut call = meeting("client-call", "Harbor & Pine check-in", at(day(3), 11, 0), 30, ME);
        call.attendees.push(attendee(HARBOR, AttendeeKind::Required, ResponseStatus::Accepted));
        call.online_url = Some(format!("{TEAMS}harbor"));
        call.categories = vec!["Client".into()];
        self.add("calendar", call);

        let mut vendor = meeting("vendor", "Print vendor sync", at(day(3), 15, 0), 30, JUN);
        vendor.is_cancelled = true;
        vendor.is_organizer = false;
        vendor.my_response = ResponseStatus::Accepted;
        self.add("calendar", vendor);

        let mut retro = meeting("retro", "Sprint retro", at(day(4), 16, 0), 60, JUN);
        retro.is_organizer = false;
        retro.my_response = ResponseStatus::Tentative;
        retro.show_as = ShowAs::Tentative;
        self.add("calendar", retro);

        let mut focus = single("focus", "Focus time", at(day(1), 9, 45), 135);
        focus.show_as = ShowAs::Busy;
        focus.reminder_minutes = None;
        self.add("calendar", focus);

        let mut budget = meeting("budget", "Q1 budget", at(day(8), 10, 0), 60, MINA);
        budget.is_organizer = false;
        budget.my_response = ResponseStatus::NotResponded;
        budget.categories = vec!["Finance".into()];
        self.add("calendar", budget);

        let mut planning = all_day("planning", "Quarterly planning", day(7), 1);
        planning.show_as = ShowAs::Busy;
        self.add("calendar", planning);

        let mut offsite = all_day("offsite", "Team offsite: Hakone", day(9), 3);
        offsite.show_as = ShowAs::Away;
        offsite.location = "Hakone".into();
        self.add("calendar", offsite);

        // Shared team calendar (read-only).
        self.add("team", all_day("jun-off", "Jun: day off", day(4), 1));
        self.add("team", all_day("release", "Release 2.4", day(10), 1));
        self.add("team", all_day("mina-trip", "Mina travelling", day(-3), 2));

        // Personal.
        let mut dentist = single("dentist", "Dentist", at(day(1), 8, 0), 45);
        dentist.sensitivity = Sensitivity::Private;
        self.add("personal", dentist);
        for week in -2..6 {
            let mut yoga = single(&format!("yoga-{week}"), "Yoga", at(monday + Duration::weeks(week) + Duration::days(2), 18, 30), 60);
            yoga.series_id = Some("yoga".into());
            yoga.kind = EventKind::Occurrence;
            yoga.show_as = ShowAs::Free;
            self.add("personal", yoga);
        }
    }
}

#[async_trait]
impl CalendarProvider for DemoCalendar {
    async fn list_calendars(&self) -> Result<Vec<RemoteCalendar>> {
        Ok(self.calendars.clone())
    }

    async fn sync_calendar(&self, req: CalendarSyncRequest<'_>, sink: &mut dyn CalendarSink) -> Result<serde_json::Value> {
        let events: Vec<RemoteEvent> = self
            .events
            .get(req.calendar_id)
            .into_iter()
            .flatten()
            .filter(|e| e.start < req.window.end && e.end > req.window.start)
            .cloned()
            .collect();
        sink.upsert(events).await?;
        sink.remove_unseen().await?;
        Ok(serde_json::json!({}))
    }
}

fn this_monday() -> NaiveDate {
    let today = Local::now().date_naive();
    today - Duration::days(today.weekday().num_days_from_monday() as i64)
}

/// `h:m` local time on `date`, as UTC.
fn at(date: NaiveDate, h: u32, m: u32) -> DateTime<Utc> {
    let local = date.and_hms_opt(h, m, 0).expect("valid time");
    Local.from_local_datetime(&local).earliest().map_or_else(|| local.and_utc(), |t| t.to_utc())
}

fn person((name, address): (&str, &str)) -> EventPerson {
    EventPerson { name: name.into(), address: address.into() }
}

fn attendee(who: (&str, &str), kind: AttendeeKind, response: ResponseStatus) -> Attendee {
    Attendee { name: who.0.into(), address: who.1.into(), kind, response }
}

fn single(id: &str, title: &str, start: DateTime<Utc>, minutes: i64) -> RemoteEvent {
    RemoteEvent {
        remote_id:        id.into(),
        change_key:       Some("1".into()),
        series_id:        None,
        kind:             EventKind::Single,
        title:            title.into(),
        location:         String::new(),
        start,
        end:              start + Duration::minutes(minutes),
        all_day:          false,
        time_zone:        None,
        show_as:          ShowAs::Busy,
        sensitivity:      Sensitivity::Normal,
        categories:       Vec::new(),
        organizer:        Some(person(ME)),
        is_organizer:     true,
        attendees:        Vec::new(),
        my_response:      ResponseStatus::None,
        reminder_minutes: Some(15),
        online_url:       None,
        is_cancelled:     false,
        preview:          String::new(),
        has_attachments:  false,
    }
}

/// A meeting with the team; you organise it when `organizer` is you.
fn meeting(id: &str, title: &str, start: DateTime<Utc>, minutes: i64, organizer: (&str, &str)) -> RemoteEvent {
    let mine = organizer == ME;
    RemoteEvent {
        organizer: Some(person(organizer)),
        is_organizer: mine,
        my_response: if mine { ResponseStatus::Organizer } else { ResponseStatus::Accepted },
        attendees: [MINA, JUN, ME]
            .into_iter()
            .filter(|who| *who != organizer)
            .map(|who| attendee(who, AttendeeKind::Required, ResponseStatus::Accepted))
            .collect(),
        ..single(id, title, start, minutes)
    }
}

fn all_day(id: &str, title: &str, first: NaiveDate, days: i64) -> RemoteEvent {
    let midnight = |d: NaiveDate| d.and_time(NaiveTime::MIN).and_utc();
    RemoteEvent {
        all_day: true,
        reminder_minutes: None,
        show_as: ShowAs::Free,
        end: midnight(first + Duration::days(days)),
        ..single(id, title, midnight(first), 0)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn events_are_fictional_with_unique_ids() {
        let demo = DemoCalendar::new("demo-work");
        let calendars: HashSet<&str> = demo.calendars.iter().map(|c| c.id.as_str()).collect();
        let mut ids = HashSet::new();
        for (calendar, events) in &demo.events {
            assert!(calendars.contains(calendar.as_str()));
            for e in events {
                assert!(ids.insert(&e.remote_id), "duplicate id {}", e.remote_id);
                assert!(e.end >= e.start);
                let people = e.organizer.iter().map(|p| &p.address).chain(e.attendees.iter().map(|a| &a.address));
                for address in people {
                    assert!(address.ends_with(".example"), "{address} isn't fictional");
                }
            }
        }
        assert!(DemoCalendar::new("demo-home").calendars.is_empty());
    }
}
