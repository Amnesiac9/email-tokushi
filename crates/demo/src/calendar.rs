//! The demo's calendars: a work week of meetings, a shared team calendar and
//! a few personal plans, dated around today.  Everything is fictional.
//! Editing works until the app quits (a new series gets ten occurrences).

use std::collections::HashMap;
use std::sync::Mutex;

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use chrono::{DateTime, Datelike, Duration, Local, Months, NaiveDate, NaiveTime, TimeZone, Utc};
use tokushi_core::calendar::{
    Attendee, AttendeeKind, BusySlot, CalendarProvider, CalendarSink, CalendarSyncRequest, DayOfWeek, EventInput,
    EventKind, EventPerson, FreeBusy, Frequency, Recurrence, RemoteCalendar, RemoteEvent, RemoteSeries, ResponseStatus,
    Rsvp, RsvpInput, Sensitivity, ShowAs,
};

const ME: (&str, &str) = ("Alex Rivera", "alex@kumostudio.example");
const MINA: (&str, &str) = ("Mina Sato", "mina@kumostudio.example");
const JUN: (&str, &str) = ("Theo Lindqvist", "theo@kumostudio.example");
const PRIYA: (&str, &str) = ("Priya Raman", "priya@kumostudio.example");
/// People the demo suggests when inviting.
const PEOPLE: [(&str, &str); 6] = [
    MINA, JUN, PRIYA, HARBOR,
    ("Lena Fischer", "lena@kumostudio.example"),
    ("Big room", "bigroom@kumostudio.example"),
];
const HARBOR: (&str, &str) = ("Dana Whitfield", "dana@harborandpine.example");
const TEAMS: &str = "https://meet.kumostudio.example/j/";

pub struct DemoCalendar {
    calendars: Vec<RemoteCalendar>,
    events:    HashMap<String, Vec<RemoteEvent>>,
    /// The seeded series' patterns.
    patterns:  HashMap<String, Recurrence>,
    /// What editing changed: the state served once anything was edited.
    edited:    Mutex<Option<Edited>>,
}

#[derive(Clone)]
struct Edited {
    calendars: Vec<RemoteCalendar>,
    events:    HashMap<String, Vec<RemoteEvent>>,
    /// Series id → (first start, first end, pattern).
    series:    HashMap<String, (DateTime<Utc>, DateTime<Utc>, Option<Recurrence>)>,
    next:      u32,
}

impl DemoCalendar {
    /// Calendars of a demo account (empty for accounts without any).
    pub fn new(account_id: &str) -> Self {
        let mut demo = Self { calendars: Vec::new(), events: HashMap::new(), patterns: HashMap::new(), edited: Mutex::new(None) };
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
            online_meetings: can_edit,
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
        let weekly = |days: Vec<DayOfWeek>| Recurrence {
            frequency: Frequency::Weekly, interval: 1, days_of_week: days,
            day_of_month: None, week_of_month: None, month: None, until: None, count: None,
        };
        use DayOfWeek::*;
        self.patterns.insert("standup".into(), weekly(vec![Monday, Tuesday, Wednesday, Thursday, Friday]));
        self.patterns.insert("review".into(), weekly(vec![Tuesday]));
        self.patterns.insert("yoga".into(), weekly(vec![Wednesday]));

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

impl DemoCalendar {
    /// Change the demo's state (copied from the seed on the first edit).
    fn edit<T>(&self, f: impl FnOnce(&mut Edited) -> Result<T>) -> Result<T> {
        let mut edited = self.edited.lock().unwrap();
        let state = edited.get_or_insert_with(|| {
            let mut series = HashMap::new();
            for e in self.events.values().flatten() {
                if let Some(id) = &e.series_id {
                    let first = series.entry(id.clone()).or_insert((e.start, e.end, self.patterns.get(id).cloned()));
                    if e.start < first.0 {
                        (first.0, first.1) = (e.start, e.end);
                    }
                }
            }
            Edited { calendars: self.calendars.clone(), events: self.events.clone(), series, next: 0 }
        });
        f(state)
    }

    fn snapshot(&self) -> (Vec<RemoteCalendar>, HashMap<String, Vec<RemoteEvent>>) {
        match &*self.edited.lock().unwrap() {
            Some(e) => (e.calendars.clone(), e.events.clone()),
            None => (self.calendars.clone(), self.events.clone()),
        }
    }
}

fn from_input(id: &str, input: &EventInput) -> Result<RemoteEvent> {
    let parse = |s: &str| -> Result<DateTime<Utc>> {
        if input.all_day {
            let date = NaiveDate::parse_from_str(s.get(..10).unwrap_or(s), "%Y-%m-%d")?;
            Ok(date.and_time(NaiveTime::MIN).and_utc())
        } else {
            Ok(DateTime::parse_from_rfc3339(s)?.to_utc())
        }
    };
    let start = parse(&input.start)?;
    let end = parse(&input.end)?.max(if input.all_day { start + Duration::days(1) } else { start });
    let attendees: Vec<Attendee> = input
        .attendees
        .iter()
        .flatten()
        .map(|a| Attendee { name: a.name.clone(), address: a.address.clone(), kind: a.kind, response: ResponseStatus::None })
        .collect();
    Ok(RemoteEvent {
        my_response: if attendees.is_empty() { ResponseStatus::None } else { ResponseStatus::Organizer },
        attendees,
        online_url: input.online_meeting.unwrap_or(false).then(|| format!("{TEAMS}{id}")),
        title: input.title.trim().to_string(),
        location: input.location.trim().to_string(),
        start,
        end,
        all_day: input.all_day,
        time_zone: input.time_zone.clone(),
        show_as: input.show_as,
        sensitivity: input.sensitivity,
        categories: input.categories.clone(),
        reminder_minutes: input.reminder_minutes,
        change_key: Some(format!("{}", Utc::now().timestamp_nanos_opt().unwrap_or_default())),
        ..single(id, "", start, 0)
    })
}

/// A series' occurrences: ten rounds (weeks for weekly), or up to its
/// count / end date.  Monthly and yearly repeat the first date.
fn occurrences(master: &RemoteEvent, r: &Recurrence) -> Vec<RemoteEvent> {
    let until = r.until.as_deref().and_then(|u| NaiveDate::parse_from_str(u, "%Y-%m-%d").ok());
    let interval = r.interval.max(1);
    let first_day = master.start.weekday().num_days_from_monday() as i64;
    let mut shifts: Vec<Duration> = Vec::new();
    for n in 0..10u32 {
        let n = n * interval;
        match r.frequency {
            Frequency::Daily => shifts.push(Duration::days(n as i64)),
            Frequency::Weekly if !r.days_of_week.is_empty() => {
                for day in &r.days_of_week {
                    let offset = *day as i64 - first_day + 7 * n as i64;
                    if offset >= 0 {
                        shifts.push(Duration::days(offset));
                    }
                }
            }
            Frequency::Weekly => shifts.push(Duration::weeks(n as i64)),
            Frequency::Monthly => shifts.extend(master.start.checked_add_months(Months::new(n)).map(|t| t - master.start)),
            Frequency::Yearly => shifts.extend(master.start.checked_add_months(Months::new(12 * n)).map(|t| t - master.start)),
        }
    }
    shifts.sort();
    shifts
        .into_iter()
        .take(r.count.unwrap_or(u32::MAX) as usize)
        .enumerate()
        .map(|(i, shift)| {
            let mut e = master.clone();
            e.remote_id = format!("{}-{i}", master.remote_id);
            e.series_id = Some(master.remote_id.clone());
            e.kind = EventKind::Occurrence;
            e.start += shift;
            e.end += shift;
            e
        })
        .filter(|e| until.is_none_or(|u| e.start.date_naive() <= u))
        .collect()
}

#[async_trait]
impl CalendarProvider for DemoCalendar {
    async fn list_calendars(&self) -> Result<Vec<RemoteCalendar>> {
        Ok(self.snapshot().0)
    }

    async fn sync_calendar(&self, req: CalendarSyncRequest<'_>, sink: &mut dyn CalendarSink) -> Result<serde_json::Value> {
        let events: Vec<RemoteEvent> = self
            .snapshot()
            .1
            .remove(req.calendar_id)
            .into_iter()
            .flatten()
            .filter(|e| e.start < req.window.end && e.end > req.window.start)
            .collect();
        sink.upsert(events).await?;
        sink.remove_unseen().await?;
        Ok(serde_json::json!({}))
    }

    async fn event_body(&self, _calendar_id: &str, remote_id: &str) -> Result<String> {
        let (_, events) = self.snapshot();
        let preview = events.values().flatten().find(|e| e.remote_id == remote_id).map(|e| e.preview.clone()).unwrap_or_default();
        Ok(if preview.is_empty() { String::new() } else { format!("<p>{preview}</p>") })
    }

    async fn series(&self, _calendar_id: &str, series_id: &str) -> Result<RemoteSeries> {
        self.edit(|state| {
            let (start, end, recurrence) = state.series.get(series_id).cloned().ok_or_else(|| anyhow!("no series {series_id}"))?;
            Ok(RemoteSeries { start, end, recurrence })
        })
    }

    async fn create_event(&self, calendar_id: &str, input: &EventInput) -> Result<RemoteEvent> {
        self.edit(|state| {
            state.next += 1;
            let id = format!("new-{}", state.next);
            let event = from_input(&id, input)?;
            let list = state.events.entry(calendar_id.into()).or_default();
            match &input.recurrence {
                Some(r) => {
                    list.extend(occurrences(&event, r));
                    state.series.insert(id, (event.start, event.end, Some(r.clone())));
                }
                None => list.push(event.clone()),
            }
            Ok(event)
        })
    }

    async fn update_event(&self, calendar_id: &str, remote_id: &str, input: &EventInput) -> Result<RemoteEvent> {
        self.edit(|state| {
            let list = state.events.entry(calendar_id.into()).or_default();
            if let Some((_, _, old_pattern)) = state.series.get(remote_id).cloned() {
                // The whole series.
                let master = from_input(remote_id, input)?;
                let pattern = input.recurrence.clone().or(old_pattern);
                list.retain(|e| e.series_id.as_deref() != Some(remote_id));
                if let Some(r) = &pattern {
                    list.extend(occurrences(&master, r));
                }
                state.series.insert(remote_id.into(), (master.start, master.end, pattern));
                return Ok(master);
            }
            let old = list.iter().position(|e| e.remote_id == remote_id).ok_or_else(|| anyhow!("no event {remote_id}"))?;
            let mut event = from_input(remote_id, input)?;
            event.series_id = list[old].series_id.clone();
            event.kind = if event.series_id.is_some() { EventKind::Exception } else { EventKind::Single };
            event.preview = list[old].preview.clone();
            match &input.recurrence {
                Some(r) if event.series_id.is_none() => {
                    list.remove(old);
                    list.extend(occurrences(&event, r));
                    state.series.insert(remote_id.into(), (event.start, event.end, Some(r.clone())));
                }
                _ => list[old] = event.clone(),
            }
            Ok(event)
        })
    }

    async fn delete_event(&self, calendar_id: &str, remote_id: &str) -> Result<()> {
        self.edit(|state| {
            let list = state.events.entry(calendar_id.into()).or_default();
            list.retain(|e| e.remote_id != remote_id && e.series_id.as_deref() != Some(remote_id));
            state.series.remove(remote_id);
            Ok(())
        })
    }

    async fn update_personal(&self, calendar_id: &str, remote_id: &str, input: &EventInput) -> Result<RemoteEvent> {
        self.edit(|state| {
            let list = state.events.entry(calendar_id.into()).or_default();
            let mut changed = None;
            for e in list.iter_mut().filter(|e| e.remote_id == remote_id || e.series_id.as_deref() == Some(remote_id)) {
                e.reminder_minutes = input.reminder_minutes;
                e.categories = input.categories.clone();
                e.show_as = input.show_as;
                e.change_key = Some(format!("{}", Utc::now().timestamp_nanos_opt().unwrap_or_default()));
                changed.get_or_insert_with(|| e.clone());
            }
            changed.ok_or_else(|| anyhow!("no event {remote_id}"))
        })
    }

    async fn set_recurrence(
        &self,
        calendar_id: &str,
        series_id: &str,
        recurrence: &Recurrence,
        _first_date: NaiveDate,
        _time_zone: Option<&str>,
    ) -> Result<()> {
        self.edit(|state| {
            let until = recurrence.until.as_deref().and_then(|u| NaiveDate::parse_from_str(u, "%Y-%m-%d").ok());
            let list = state.events.entry(calendar_id.into()).or_default();
            list.retain(|e| e.series_id.as_deref() != Some(series_id) || until.is_none_or(|u| e.start.date_naive() <= u));
            if let Some(series) = state.series.get_mut(series_id) {
                series.2 = Some(recurrence.clone());
            }
            Ok(())
        })
    }

    async fn respond(&self, calendar_id: &str, remote_id: &str, rsvp: &RsvpInput) -> Result<()> {
        self.edit(|state| {
            let list = state.events.entry(calendar_id.into()).or_default();
            let mine = |e: &RemoteEvent| e.remote_id == remote_id || e.series_id.as_deref() == Some(remote_id);
            if rsvp.response == Rsvp::Decline {
                list.retain(|e| !mine(e));
                return Ok(());
            }
            for e in list.iter_mut().filter(|e| mine(e)) {
                e.my_response = if rsvp.response == Rsvp::Accept { ResponseStatus::Accepted } else { ResponseStatus::Tentative };
                e.show_as = if rsvp.response == Rsvp::Accept { ShowAs::Busy } else { ShowAs::Tentative };
                e.change_key = Some(format!("{}", Utc::now().timestamp_nanos_opt().unwrap_or_default()));
            }
            Ok(())
        })
    }

    async fn free_busy(&self, addresses: &[String], start: DateTime<Utc>, end: DateTime<Utc>) -> Result<Vec<FreeBusy>> {
        let (_, events) = self.snapshot();
        Ok(addresses
            .iter()
            .map(|address| {
                let theirs = |e: &&RemoteEvent| {
                    e.organizer.as_ref().is_some_and(|o| o.address.eq_ignore_ascii_case(address))
                        || e.attendees.iter().any(|a| a.address.eq_ignore_ascii_case(address))
                };
                let busy = events
                    .values()
                    .flatten()
                    .filter(|e| !e.all_day && e.start < end && e.end > start)
                    .filter(theirs)
                    .map(|e| BusySlot {
                        start: e.start.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                        end: e.end.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                        status: ShowAs::Busy,
                    })
                    .collect();
                let known = PEOPLE.iter().any(|(_, a)| a.eq_ignore_ascii_case(address)) || address == ME.1;
                FreeBusy { address: address.clone(), busy, error: (!known).then(|| "No free/busy information".to_string()) }
            })
            .collect())
    }

    async fn search_people(&self, query: &str) -> Result<Vec<EventPerson>> {
        let q = query.to_lowercase();
        Ok(PEOPLE
            .iter()
            .filter(|(name, address)| name.to_lowercase().contains(&q) || address.contains(&q))
            .map(|p| person(*p))
            .collect())
    }

    async fn create_calendar(&self, name: &str) -> Result<RemoteCalendar> {
        self.edit(|state| {
            state.next += 1;
            let calendar = RemoteCalendar {
                id: format!("calendar-{}", state.next),
                name: name.into(),
                color: None,
                can_edit: true,
                is_default: false,
                owner: Some(person(ME)),
                online_meetings: true,
            };
            state.calendars.push(calendar.clone());
            Ok(calendar)
        })
    }

    async fn rename_calendar(&self, calendar_id: &str, name: &str) -> Result<()> {
        self.edit(|state| {
            let c = state.calendars.iter_mut().find(|c| c.id == calendar_id).ok_or_else(|| anyhow!("no calendar"))?;
            c.name = name.into();
            Ok(())
        })
    }

    async fn delete_calendar(&self, calendar_id: &str) -> Result<()> {
        self.edit(|state| {
            state.calendars.retain(|c| c.id != calendar_id);
            state.events.remove(calendar_id);
            Ok(())
        })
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
