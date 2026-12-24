//! Calendar editing through `MailService`, against a fake provider.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};

use crate::account::{preset_config, Account, ProviderKind};
use crate::calendar::*;
use crate::error::ErrorKind;
use crate::events::{CoreEvent, EventSink};
use crate::provider::*;
use crate::secrets::MemorySecrets;
use crate::service::{MailService, ProviderFactory};
use crate::store::{utc_text, Store};
use crate::types::Folder;

struct NoEvents;

impl EventSink for NoEvents {
    fn emit(&self, _: CoreEvent) {}
}

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().to_utc()
}

/// A server with calendars "main", "other" and read-only "team".  A series
/// has three weekly occurrences, `<series>-0` to `-2`.
#[derive(Default)]
struct FakeCalendars {
    /// (calendar, remote id) → event; series masters are kept here too.
    events:      Mutex<BTreeMap<(String, String), RemoteEvent>>,
    recurrences: Mutex<BTreeMap<String, Recurrence>>,
    next:        Mutex<u32>,
    body_reads:  Mutex<u32>,
    /// Meeting calls: "respond <id> <response>", "cancel <id> <comment>", "personal <id>".
    calls:       Mutex<Vec<String>>,
    /// Like Graph: emailed invitations can't be answered here.
    no_email_answers: std::sync::atomic::AtomicBool,
}

impl FakeCalendars {
    fn new_id(&self) -> String {
        let mut n = self.next.lock().unwrap();
        *n += 1;
        format!("e{n}")
    }

    fn to_event(id: &str, input: &EventInput) -> RemoteEvent {
        let at = |s: &str| match chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d") {
            Ok(day) => day.and_time(chrono::NaiveTime::MIN).and_utc(),
            Err(_) => at(s),
        };
        RemoteEvent {
            remote_id:        id.into(),
            change_key:       Some(format!("{}{}", input.title, input.start)),
            series_id:        None,
            kind:             EventKind::Single,
            title:            input.title.clone(),
            location:         input.location.clone(),
            start:            at(&input.start),
            end:              at(&input.end),
            all_day:          input.all_day,
            time_zone:        input.time_zone.clone(),
            show_as:          input.show_as,
            sensitivity:      input.sensitivity,
            categories:       input.categories.clone(),
            organizer:        None,
            is_organizer:     true,
            attendees:        vec![],
            my_response:      ResponseStatus::Organizer,
            reminder_minutes: input.reminder_minutes,
            online_url:       None,
            is_cancelled:     false,
            preview:          String::new(),
            has_attachments:  false,
        }
    }

    /// Replace a series' occurrences with three weekly ones from its master.
    fn expand(&self, calendar: &str, master: &RemoteEvent) {
        let mut events = self.events.lock().unwrap();
        events.retain(|(c, _), e| !(c == calendar && e.series_id.as_deref() == Some(&master.remote_id)));
        for week in 0..3 {
            let mut e = master.clone();
            e.remote_id = format!("{}-{week}", master.remote_id);
            e.series_id = Some(master.remote_id.clone());
            e.kind = EventKind::Occurrence;
            e.start += Duration::weeks(week);
            e.end += Duration::weeks(week);
            events.insert((calendar.into(), e.remote_id.clone()), e);
        }
    }

    fn titles(&self, calendar: &str) -> Vec<String> {
        let events = self.events.lock().unwrap();
        events.iter().filter(|((c, _), e)| c == calendar && e.kind != EventKind::SeriesMaster).map(|(_, e)| e.title.clone()).collect()
    }
}

#[async_trait]
impl CalendarProvider for FakeCalendars {
    async fn list_calendars(&self) -> Result<Vec<RemoteCalendar>> {
        let cal = |id: &str, can_edit| RemoteCalendar {
            id: id.into(), name: id.into(), color: None, can_edit, is_default: id == "main", owner: None, online_meetings: false,
        };
        Ok(vec![cal("main", true), cal("other", true), cal("team", false)])
    }

    async fn sync_calendar(&self, req: CalendarSyncRequest<'_>, sink: &mut dyn CalendarSink) -> Result<serde_json::Value> {
        let events: Vec<RemoteEvent> = self
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|((c, _), e)| c == req.calendar_id && e.kind != EventKind::SeriesMaster)
            .map(|(_, e)| e.clone())
            .collect();
        sink.upsert(events).await?;
        sink.remove_unseen().await?;
        Ok(serde_json::json!({}))
    }

    async fn event_body(&self, _calendar_id: &str, _remote_id: &str) -> Result<String> {
        *self.body_reads.lock().unwrap() += 1;
        Ok("<p>Agenda</p>".into())
    }

    async fn series(&self, calendar_id: &str, series_id: &str) -> Result<RemoteSeries> {
        let events = self.events.lock().unwrap();
        let master = events.get(&(calendar_id.into(), series_id.into())).ok_or_else(|| anyhow!("no series {series_id}"))?;
        Ok(RemoteSeries { start: master.start, end: master.end, recurrence: self.recurrences.lock().unwrap().get(series_id).cloned() })
    }

    async fn create_event(&self, calendar_id: &str, input: &EventInput) -> Result<RemoteEvent> {
        let id = self.new_id();
        let mut e = Self::to_event(&id, input);
        if let Some(r) = &input.recurrence {
            e.kind = EventKind::SeriesMaster;
            self.recurrences.lock().unwrap().insert(id.clone(), r.clone());
            self.events.lock().unwrap().insert((calendar_id.into(), id.clone()), e.clone());
            self.expand(calendar_id, &e);
        } else {
            self.events.lock().unwrap().insert((calendar_id.into(), id), e.clone());
        }
        Ok(e)
    }

    async fn update_event(&self, calendar_id: &str, remote_id: &str, input: &EventInput) -> Result<RemoteEvent> {
        let key = (calendar_id.to_string(), remote_id.to_string());
        let old = self.events.lock().unwrap().get(&key).cloned().ok_or_else(|| anyhow!("no event {remote_id}"))?;
        let mut e = Self::to_event(remote_id, input);
        e.series_id = old.series_id.clone();
        e.kind = match old.kind {
            EventKind::Occurrence => EventKind::Exception,
            EventKind::Single if input.recurrence.is_some() => EventKind::SeriesMaster,
            kind => kind,
        };
        self.events.lock().unwrap().insert(key, e.clone());
        if e.kind == EventKind::SeriesMaster {
            if let Some(r) = &input.recurrence {
                self.recurrences.lock().unwrap().insert(remote_id.into(), r.clone());
            }
            self.expand(calendar_id, &e);
        }
        Ok(e)
    }

    async fn update_personal(&self, calendar_id: &str, remote_id: &str, input: &EventInput) -> Result<RemoteEvent> {
        self.calls.lock().unwrap().push(format!("personal {remote_id}"));
        let key = (calendar_id.to_string(), remote_id.to_string());
        let mut events = self.events.lock().unwrap();
        let e = events.get_mut(&key).ok_or_else(|| anyhow!("no event {remote_id}"))?;
        e.reminder_minutes = input.reminder_minutes;
        e.categories = input.categories.clone();
        e.change_key = Some(format!("{:?}", input.reminder_minutes));
        Ok(e.clone())
    }

    async fn set_recurrence(
        &self,
        calendar_id: &str,
        series_id: &str,
        recurrence: &Recurrence,
        first_date: chrono::NaiveDate,
        _time_zone: Option<&str>,
    ) -> Result<()> {
        self.calls.lock().unwrap().push(format!("recurrence {series_id} from {first_date} until {:?}", recurrence.until));
        self.recurrences.lock().unwrap().insert(series_id.into(), recurrence.clone());
        let until = recurrence.until.clone().unwrap_or_else(|| "9999-12-31".into());
        self.events.lock().unwrap().retain(|(c, _), e| {
            !(c == calendar_id && e.series_id.as_deref() == Some(series_id) && e.start.date_naive().to_string() > until)
        });
        Ok(())
    }

    async fn respond(&self, _calendar_id: &str, remote_id: &str, rsvp: &RsvpInput) -> Result<()> {
        self.calls.lock().unwrap().push(format!("respond {remote_id} {:?} {}", rsvp.response, rsvp.send));
        Ok(())
    }

    fn answers_by_email(&self) -> bool {
        !self.no_email_answers.load(std::sync::atomic::Ordering::Relaxed)
    }

    async fn add_invitation(&self, calendar_id: &str, ics: &str, rsvp: &RsvpInput) -> Result<()> {
        let title = ics.lines().find_map(|l| l.strip_prefix("SUMMARY:")).unwrap_or_default().trim();
        self.calls.lock().unwrap().push(format!("invite {calendar_id} {title} {:?}", rsvp.response));
        Ok(())
    }

    async fn apply_reply(&self, calendar_id: &str, _ics: &str) -> Result<bool> {
        self.calls.lock().unwrap().push(format!("reply {calendar_id}"));
        Ok(true)
    }

    async fn cancel_event(&self, calendar_id: &str, remote_id: &str, comment: &str) -> Result<()> {
        self.calls.lock().unwrap().push(format!("cancel {remote_id} {comment}"));
        self.delete_event(calendar_id, remote_id).await
    }

    async fn delete_event(&self, calendar_id: &str, remote_id: &str) -> Result<()> {
        self.events
            .lock()
            .unwrap()
            .retain(|(c, id), e| !(c == calendar_id && (id == remote_id || e.series_id.as_deref() == Some(remote_id))));
        Ok(())
    }
}

/// Mail is never used here; the account only needs a calendar.
struct CalendarOnly(Arc<FakeCalendars>);

#[async_trait]
impl MailProvider for CalendarOnly {
    async fn verify(&self) -> Result<()> { Ok(()) }
    async fn list_folders(&self) -> Result<Vec<Folder>> { Ok(vec![]) }
    async fn sync_folder(&self, _: SyncRequest<'_>, _: &mut dyn SyncSink) -> Result<serde_json::Value> { Ok(serde_json::json!({})) }
    async fn fetch_body(&self, _: &MessageRef) -> Result<FetchedBody> { Err(anyhow!("no mail")) }
    async fn set_flag(&self, _: &MessageRef, _: FlagChange) -> Result<()> { Ok(()) }
    async fn mark_folder_read(&self, _: &str, _: &dyn JobProgress) -> Result<()> { Ok(()) }
    async fn move_message(&self, _: &MessageRef, _: &str) -> Result<Option<String>> { Ok(None) }
    async fn delete_permanently(&self, _: &MessageRef) -> Result<()> { Ok(()) }
    async fn save_draft(&self, _: &str, _: &str, _: Option<&str>, _: &OutgoingMessage) -> Result<Option<String>> { Ok(None) }
    async fn send(&self, _: &OutgoingMessage, _: Option<&str>) -> Result<()> { Ok(()) }
    fn calendar(&self) -> Option<Arc<dyn CalendarProvider>> {
        Some(self.0.clone())
    }
}

struct Factory(Arc<FakeCalendars>);

impl ProviderFactory for Factory {
    fn create(&self, _: &Account) -> Result<Arc<dyn MailProvider>> {
        Ok(Arc::new(CalendarOnly(self.0.clone())))
    }
}

async fn setup() -> (MailService, Arc<FakeCalendars>) {
    let (service, fake, _) = setup_with_store().await;
    (service, fake)
}

async fn setup_with_store() -> (MailService, Arc<FakeCalendars>, Store) {
    let store = Store::in_memory().await.unwrap();
    let account = Account {
        id: "a".into(),
        email: "a@x.example".into(),
        display_name: "A".into(),
        provider: ProviderKind::Outlook,
        config: preset_config(ProviderKind::Outlook),
        label: None,
        use_mail: true,
        use_calendar: true,
    };
    store.insert_account(&account).await.unwrap();
    let fake = Arc::new(FakeCalendars::default());
    let service =
        MailService::new(store.clone(), Arc::new(NoEvents), Arc::new(MemorySecrets::default()), Arc::new(Factory(fake.clone())));
    service.start().await;
    // The first sync lists the calendars.
    for _ in 0..200 {
        if service.calendars().await.unwrap().len() == 3 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(service.calendars().await.unwrap().len(), 3);
    (service, fake, store)
}

fn input(calendar: &str, title: &str, start: &str, minutes: i64) -> EventInput {
    EventInput {
        calendar_id:      calendar.into(),
        title:            title.into(),
        location:         String::new(),
        start:            start.into(),
        end:              utc_text(at(start) + Duration::minutes(minutes)),
        all_day:          false,
        time_zone:        Some("America/New_York".into()),
        show_as:          ShowAs::Busy,
        sensitivity:      Sensitivity::Normal,
        categories:       vec![],
        reminder_minutes: Some(15),
        body_html:        None,
        recurrence:       None,
        attendees:        None,
        online_meeting:   None,
    }
}

fn weekly() -> Recurrence {
    Recurrence {
        frequency: Frequency::Weekly,
        interval: 1,
        days_of_week: vec![DayOfWeek::Tuesday],
        day_of_month: None,
        week_of_month: None,
        month: None,
        until: None,
        count: None,
    }
}

async fn cached(service: &MailService) -> Vec<CalendarEvent> {
    service.calendar_events("2026-01-01T00:00:00Z", "2028-01-01T00:00:00Z").await.unwrap()
}

#[tokio::test]
async fn single_events_are_created_changed_and_deleted() {
    let (service, fake) = setup().await;
    let created = service.create_event("a", input("main", "Lunch", "2026-12-01T17:00:00Z", 60)).await.unwrap().unwrap();
    assert_eq!((created.title.as_str(), created.start.as_str()), ("Lunch", "2026-12-01T17:00:00Z"));

    let mut changed = input("main", "Lunch with Priya", "2026-12-01T17:30:00Z", 60);
    changed.body_html = Some("<p>Bento</p>".into());
    service.update_event(created.id, changed, EditScope::Occurrence).await.unwrap();
    let after = cached(&service).await;
    assert_eq!(after.len(), 1);
    assert_eq!((after[0].title.as_str(), after[0].start.as_str()), ("Lunch with Priya", "2026-12-01T17:30:00Z"));

    service.delete_event(created.id, EditScope::Occurrence, None).await.unwrap();
    assert!(cached(&service).await.is_empty());
    assert!(fake.titles("main").is_empty());
}

#[tokio::test]
async fn read_only_calendars_refuse_changes() {
    let (service, _) = setup().await;
    let err = service.create_event("a", input("team", "Nope", "2026-12-01T17:00:00Z", 30)).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
}

#[tokio::test]
async fn series_edits_apply_to_one_occurrence_or_all() {
    let (service, fake) = setup().await;
    let mut standup = input("main", "Standup", "2026-12-01T14:30:00Z", 15);
    standup.recurrence = Some(weekly());
    assert!(service.create_event("a", standup).await.unwrap().is_none(), "series come back through the cache");
    let occurrences = cached(&service).await;
    assert_eq!(occurrences.len(), 3);
    assert!(occurrences.iter().all(|e| e.kind == EventKind::Occurrence && e.series_id.is_some()));

    // Just the second one.
    let second = &occurrences[1];
    service.update_event(second.id, input("main", "Standup (moved)", "2026-12-08T15:00:00Z", 15), EditScope::Occurrence).await.unwrap();
    let titles: Vec<String> = cached(&service).await.into_iter().map(|e| e.title).collect();
    assert_eq!(titles, ["Standup", "Standup (moved)", "Standup"]);

    // The whole series, from the third: half an hour later, 30 minutes long.
    let third = cached(&service).await[2].clone();
    let details = service.event_details(third.id).await.unwrap();
    assert_eq!(details.recurrence, Some(weekly()));
    assert_eq!(details.series_start.as_deref(), Some("2026-12-01T14:30:00Z"));
    let mut later = input("main", "Daily sync", "2026-12-15T15:00:00Z", 30);
    later.recurrence = details.recurrence;
    service.update_event(third.id, later, EditScope::Series).await.unwrap();
    let after = cached(&service).await;
    let starts: Vec<&str> = after.iter().map(|e| e.start.as_str()).collect();
    assert_eq!(starts, ["2026-12-01T15:00:00Z", "2026-12-08T15:00:00Z", "2026-12-15T15:00:00Z"], "the series moved, from its first");
    assert!(after.iter().all(|e| e.title == "Daily sync" && e.end > e.start));

    // Delete one, then the rest.
    service.delete_event(after[0].id, EditScope::Occurrence, None).await.unwrap();
    assert_eq!(cached(&service).await.len(), 2);
    let left = cached(&service).await[0].id;
    service.delete_event(left, EditScope::Series, None).await.unwrap();
    assert!(cached(&service).await.is_empty());
    assert!(fake.titles("main").is_empty());
}

#[tokio::test]
async fn a_single_event_can_become_a_series_or_move_calendars() {
    let (service, fake) = setup().await;
    let created = service.create_event("a", input("main", "Review", "2026-12-02T19:00:00Z", 60)).await.unwrap().unwrap();
    let mut repeating = input("main", "Review", "2026-12-02T19:00:00Z", 60);
    repeating.recurrence = Some(weekly());
    service.update_event(created.id, repeating, EditScope::Occurrence).await.unwrap();
    assert_eq!(cached(&service).await.len(), 3);

    let moved = service.create_event("a", input("main", "Dentist", "2026-12-03T13:00:00Z", 45)).await.unwrap().unwrap();
    service.update_event(moved.id, input("other", "Dentist", "2026-12-03T13:00:00Z", 45), EditScope::Occurrence).await.unwrap();
    assert_eq!(fake.titles("other"), ["Dentist"]);
    let dentist: Vec<CalendarEvent> = cached(&service).await.into_iter().filter(|e| e.title == "Dentist").collect();
    assert_eq!(dentist.len(), 1);
    assert_eq!(dentist[0].calendar_id, "other");
    assert_eq!(*fake.body_reads.lock().unwrap(), 1, "its description went along");

    // A series can't move.
    let occurrence = cached(&service).await.into_iter().find(|e| e.title == "Review").unwrap();
    let err = service.update_event(occurrence.id, input("other", "Review", "2026-12-02T19:00:00Z", 60), EditScope::Occurrence).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
}

#[tokio::test]
async fn descriptions_are_fetched_once() {
    let (service, fake) = setup().await;
    let created = service.create_event("a", input("main", "Plan", "2026-12-04T15:00:00Z", 30)).await.unwrap().unwrap();
    assert_eq!(service.event_details(created.id).await.unwrap().body_html, "<p>Agenda</p>");
    assert_eq!(service.event_details(created.id).await.unwrap().recurrence, None);
    assert_eq!(*fake.body_reads.lock().unwrap(), 1);
}

/// Put a meeting on the fake server (organised by you or someone else) and list it.
async fn meeting(service: &MailService, fake: &FakeCalendars, id: &str, organizer: bool) -> CalendarEvent {
    let mut e = FakeCalendars::to_event(id, &input("main", "Planning", "2026-12-09T15:00:00Z", 60));
    e.is_organizer = organizer;
    e.my_response = if organizer { ResponseStatus::Organizer } else { ResponseStatus::NotResponded };
    e.attendees = vec![Attendee { name: "Sam".into(), address: "sam@x.example".into(), kind: AttendeeKind::Required, response: ResponseStatus::None }];
    fake.events.lock().unwrap().insert(("main".into(), id.into()), e);
    service.sync_calendars(Some("a")).await.unwrap();
    for _ in 0..200 {
        if let Some(found) = cached(service).await.into_iter().find(|e| e.title == "Planning") {
            return found;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the meeting never synced");
}

#[tokio::test]
async fn this_and_following_splits_the_series() {
    let (service, fake) = setup().await;
    let mut standup = input("main", "Standup", "2026-12-01T14:30:00Z", 15);
    standup.recurrence = Some(weekly());
    service.create_event("a", standup).await.unwrap();
    let second = cached(&service).await[1].clone();

    let mut changed = input("main", "Standup v2", "2026-12-08T15:00:00Z", 15);
    changed.recurrence = None; // keep the pattern
    service.update_event(second.id, changed, EditScope::Following).await.unwrap();
    let calls = fake.calls.lock().unwrap().clone();
    assert!(calls.iter().any(|c| c.contains("from 2026-12-01 until Some(\"2026-12-07\")")), "{calls:?}");
    let titles: Vec<String> = cached(&service).await.into_iter().map(|e| e.title).collect();
    assert_eq!(titles, ["Standup", "Standup v2", "Standup v2", "Standup v2"]);

    // Delete from the third on: the second series ends before it.
    let third = cached(&service).await[2].clone();
    service.delete_event(third.id, EditScope::Following, None).await.unwrap();
    let titles: Vec<String> = cached(&service).await.into_iter().map(|e| e.title).collect();
    assert_eq!(titles, ["Standup", "Standup v2"]);

    // From the first occurrence it's the whole series.
    let first = cached(&service).await[0].clone();
    service.delete_event(first.id, EditScope::Following, None).await.unwrap();
    assert_eq!(cached(&service).await.len(), 1);
}

#[tokio::test]
async fn invited_meetings_change_only_your_settings_and_answer() {
    let (service, fake) = setup().await;
    let invited = meeting(&service, &fake, "m1", false).await;
    let mut mine = input("main", "Renamed by me", "2026-12-09T16:00:00Z", 30);
    mine.reminder_minutes = Some(5);
    service.update_event(invited.id, mine, EditScope::Occurrence).await.unwrap();
    let after = cached(&service).await.into_iter().find(|e| e.id == invited.id).unwrap();
    assert_eq!((after.title.as_str(), after.reminder_minutes), ("Planning", Some(5)), "only the reminder changed");

    let rsvp = RsvpInput { response: Rsvp::Tentative, comment: String::new(), send: true, proposed_start: None, proposed_end: None };
    service.respond_to_event(invited.id, rsvp, EditScope::Occurrence).await.unwrap();
    let calls = fake.calls.lock().unwrap().clone();
    assert!(calls.contains(&"personal m1".to_string()) && calls.contains(&"respond m1 Tentative true".to_string()), "{calls:?}");
}

#[tokio::test]
async fn deleting_your_meeting_cancels_it_with_a_note() {
    let (service, fake) = setup().await;
    let ours = meeting(&service, &fake, "m2", true).await;
    let rsvp = RsvpInput { response: Rsvp::Accept, comment: String::new(), send: true, proposed_start: None, proposed_end: None };
    assert_eq!(service.respond_to_event(ours.id, rsvp, EditScope::Occurrence).await.unwrap_err().kind, ErrorKind::Invalid);
    service.delete_event(ours.id, EditScope::Occurrence, Some("Moving to next week".into())).await.unwrap();
    assert!(fake.calls.lock().unwrap().contains(&"cancel m2 Moving to next week".to_string()));
    assert!(cached(&service).await.is_empty());
}

/// An email in the Inbox carrying a meeting message.
async fn meeting_email(store: &Store, remote_id: &str, ics: &str) -> i64 {
    meeting_email_in(store, "a", remote_id, ics).await
}

async fn meeting_email_in(store: &Store, account_id: &str, remote_id: &str, ics: &str) -> i64 {
    let inbox = Folder {
        id: "inbox".into(),
        name: "Inbox".into(),
        delimiter: Some("/".into()),
        special_use: Some("Inbox".into()),
        unread_count: None,
        total_count: None,
        system: true,
    };
    store.replace_folders(account_id, &[inbox]).await.unwrap();
    let msg = RemoteMessage {
        remote_id: remote_id.into(),
        subject: "Invitation".into(),
        from_name: "Kim".into(),
        from_address: "kim@other.example".into(),
        date: "2026-11-29T10:00:00+00:00".into(),
        flags: crate::types::Flags::default(),
        has_attachments: true,
        preview: String::new(),
        internet_message_id: None,
        categories: None,
        conversation_id: None,
        to: None,
        cc: None,
    };
    let ids = store.upsert_remote(account_id, "inbox", &[msg]).await.unwrap();
    let id = ids[0].1;
    store.set_calendar_data(id, ics).await.unwrap();
    id
}

#[tokio::test]
async fn emailed_invitations_are_shown_and_answered() {
    let (service, fake, store) = setup_with_store().await;
    let ics = "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:their-1\r\nDTSTART:20261210T150000Z\r\n\
               DTEND:20261210T160000Z\r\nSUMMARY:Their meeting\r\nORGANIZER:mailto:kim@other.example\r\n\
               ATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:a@x.example\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let id = meeting_email(&store, "1", ics).await;
    let invite = service.meeting_invite(id).await.unwrap().expect("a meeting email");
    assert_eq!(invite.kind, InviteKind::Request);
    assert!(!invite.in_calendar);
    let event = invite.event.unwrap();
    assert_eq!((event.id, event.title.as_str(), event.start.as_str()), (0, "Their meeting", "2026-12-10T15:00:00Z"));
    assert_eq!(event.my_response, ResponseStatus::NotResponded);

    let rsvp = RsvpInput { response: Rsvp::Accept, comment: String::new(), send: true, proposed_start: None, proposed_end: None };
    service.respond_to_invite(id, rsvp).await.unwrap();
    assert!(fake.calls.lock().unwrap().contains(&"invite main Their meeting Accept".to_string()), "into the main calendar");
}

#[tokio::test]
async fn answers_to_your_meetings_are_recorded() {
    let (service, fake, store) = setup_with_store().await;
    let mine = meeting(&service, &fake, "m9", true).await;
    let ics = "BEGIN:VCALENDAR\r\nMETHOD:REPLY\r\nBEGIN:VEVENT\r\nUID:m9\r\nDTSTART:20261209T150000Z\r\n\
               ORGANIZER:mailto:a@x.example\r\nATTENDEE;PARTSTAT=ACCEPTED:mailto:sam@x.example\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let id = meeting_email(&store, "2", ics).await;
    let invite = service.meeting_invite(id).await.unwrap().unwrap();
    assert_eq!(invite.kind, InviteKind::Response);
    assert!(invite.in_calendar);
    assert_eq!(invite.event.unwrap().id, mine.id);
    assert!(fake.calls.lock().unwrap().contains(&"reply main".to_string()));
    // Not a meeting email: nothing.
    let plain = meeting_email(&store, "3", "").await;
    assert!(service.meeting_invite(plain).await.unwrap().is_none());
}

#[tokio::test]
async fn invitations_are_found_in_another_account_with_the_same_address() {
    let (service, fake, store) = setup_with_store().await;
    let theirs = meeting(&service, &fake, "m7", false).await;
    // A Zoho mailbox with the same address as the Microsoft account "a".
    let zoho = Account {
        id: "z".into(),
        email: "A@x.example".into(),
        display_name: "A".into(),
        provider: ProviderKind::Zoho,
        config: preset_config(ProviderKind::Zoho),
        label: None,
        use_mail: true,
        use_calendar: false,
    };
    store.insert_account(&zoho).await.unwrap();
    let ics = "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:m7\r\nDTSTART:20261209T150000Z\r\n\
               SUMMARY:Planning\r\nORGANIZER:mailto:sam@x.example\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let id = meeting_email_in(&store, "z", "1", ics).await;
    let invite = service.meeting_invite(id).await.unwrap().unwrap();
    assert!(invite.in_calendar);
    assert_eq!(invite.event.unwrap().id, theirs.id);
    // Answering into the Zoho account's own calendar needs it turned on.
    let rsvp = RsvpInput { response: Rsvp::Accept, comment: String::new(), send: true, proposed_start: None, proposed_end: None };
    let err = service.respond_to_invite(id, rsvp).await.unwrap_err();
    assert!(err.message.contains("turned off"), "{}", err.message);
}

#[tokio::test]
async fn turning_an_accounts_calendar_off_and_on() {
    let (service, _fake) = setup().await;
    let off = crate::account::AccountOptions { label: Some("Teams".into()), use_mail: true, use_calendar: false };
    let account = service.set_account_options("a", off).await.unwrap();
    assert_eq!((account.label.as_deref(), account.use_calendar), (Some("Teams"), false));
    assert!(service.calendars().await.unwrap().is_empty(), "its calendars are gone");
    assert!(service.calendar_statuses().await.unwrap().is_empty());
    let neither = crate::account::AccountOptions { label: None, use_mail: false, use_calendar: false };
    assert!(service.set_account_options("a", neither).await.is_err(), "an account is used for something");

    service.set_account_options("a", crate::account::AccountOptions::default()).await.unwrap();
    for _ in 0..200 {
        if service.calendars().await.unwrap().len() == 3 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the calendars didn't come back");
}

const PUBLISHED: &str = "BEGIN:VCALENDAR\r\nMETHOD:PUBLISH\r\nBEGIN:VEVENT\r\nUID:zoom-1\r\nDTSTART:20261210T170000Z\r\n\
                         DTEND:20261210T180000Z\r\nSUMMARY:Design review\r\nLOCATION:https://zoom.us/j/123\r\n\
                         DESCRIPTION:Join: https://zoom.us/j/123\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

#[tokio::test]
async fn calendar_files_in_email_are_offered_to_add() {
    let (service, _fake, store) = setup_with_store().await;
    let id = meeting_email(&store, "1", PUBLISHED).await;
    let invite = service.meeting_invite(id).await.unwrap().expect("a calendar file");
    assert_eq!((invite.kind, invite.source, invite.in_calendar), (InviteKind::Request, InviteSource::File, false));
    assert_eq!(invite.service.as_deref(), Some("Zoom"));
    assert_eq!(invite.event.as_ref().unwrap().title, "Design review");

    let input = service.event_from_message(id).await.unwrap();
    assert_eq!((input.title.as_str(), input.start.as_str()), ("Design review", "2026-12-10T17:00:00Z"));
    assert_eq!((input.location.as_str(), input.attendees.is_none()), ("https://zoom.us/j/123", true));
    let added = service.create_event("a", EventInput { calendar_id: "main".into(), ..input }).await.unwrap().unwrap();

    // Added: the email now points at it.
    let invite = service.meeting_invite(id).await.unwrap().unwrap();
    assert!(invite.in_calendar);
    assert_eq!(invite.event.unwrap().id, added.id);
}

#[tokio::test]
async fn invitations_an_account_cant_answer_are_events_to_add() {
    let (service, fake, store) = setup_with_store().await;
    fake.no_email_answers.store(true, std::sync::atomic::Ordering::Relaxed);
    let request = PUBLISHED.replace("METHOD:PUBLISH", "METHOD:REQUEST");
    let id = meeting_email(&store, "1", &request).await;
    assert_eq!(service.meeting_invite(id).await.unwrap().unwrap().source, InviteSource::File);
    let cancel = PUBLISHED.replace("METHOD:PUBLISH", "METHOD:CANCEL");
    let id = meeting_email(&store, "2", &cancel).await;
    assert!(service.meeting_invite(id).await.unwrap().is_none(), "nothing to add");
}

const ZOOM_TEXT: &str = "<p>John is inviting you to a scheduled Zoom meeting.</p><p>Topic: Planning</p>\
                         <p>Time: Dec 10, 2026 09:30 AM Pacific Time (US and Canada)</p>\
                         <p>Join Zoom Meeting<br>https://us05web.zoom.us/j/81009647265?pwd=x</p>";

#[tokio::test]
async fn meetings_in_an_emails_text() {
    let (service, _fake, store) = setup_with_store().await;
    let id = meeting_email(&store, "1", "").await;
    // Read from the cached body only.
    assert!(service.meeting_invite(id).await.unwrap().is_none());
    let body = crate::types::MessageBody { html: Some(ZOOM_TEXT.into()), text: None };
    store.cache_body(id, &body, &Default::default()).await.unwrap();

    let invite = service.meeting_invite(id).await.unwrap().expect("a Zoom meeting");
    assert_eq!((invite.source, invite.service.as_deref(), invite.in_calendar), (InviteSource::Text, Some("Zoom"), false));
    let event = invite.event.unwrap();
    assert_eq!((event.title.as_str(), event.start.as_str(), event.end.as_str()), ("Planning", "2026-12-10T17:30:00Z", "2026-12-10T18:30:00Z"));

    let input = service.event_from_message(id).await.unwrap();
    assert_eq!((input.title.as_str(), input.start.as_str()), ("Planning", "2026-12-10T17:30:00Z"));
    assert_eq!(input.location, "https://us05web.zoom.us/j/81009647265?pwd=x");
    assert_eq!(input.time_zone.as_deref(), Some("America/Los_Angeles"));
    assert!(input.body_html.as_deref().unwrap_or_default().contains("Topic: Planning"));
    service.create_event("a", EventInput { calendar_id: "main".into(), ..input }).await.unwrap();
    assert!(service.meeting_invite(id).await.unwrap().unwrap().in_calendar);

    // Any other email: its subject and text, no time.
    let plain = meeting_email(&store, "2", "").await;
    let body = crate::types::MessageBody { html: None, text: Some("See you there".into()) };
    store.cache_body(plain, &body, &Default::default()).await.unwrap();
    assert!(service.meeting_invite(plain).await.unwrap().is_none());
    let input = service.event_from_message(plain).await.unwrap();
    assert_eq!((input.title.as_str(), input.start.as_str(), input.location.as_str()), ("Invitation", "", ""));
    assert_eq!(input.body_html.as_deref(), Some("<div>See you there</div>"));
}

/// An email with this text, sent at `date`.
async fn text_email(store: &Store, remote_id: &str, from: &str, date: chrono::DateTime<chrono::Utc>, text: &str) -> i64 {
    let id = meeting_email(store, remote_id, "").await;
    let msg = RemoteMessage {
        remote_id: remote_id.into(),
        subject: "Re: Roadmap".into(),
        from_name: "Kim".into(),
        from_address: from.into(),
        date: date.to_rfc3339(),
        flags: crate::types::Flags::default(),
        has_attachments: false,
        preview: String::new(),
        internet_message_id: None,
        categories: None,
        conversation_id: None,
        to: None,
        cc: None,
    };
    store.upsert_remote("a", "inbox", &[msg]).await.unwrap();
    let body = crate::types::MessageBody { html: None, text: Some(text.into()) };
    store.cache_body(id, &body, &Default::default()).await.unwrap();
    id
}

#[tokio::test]
async fn times_suggested_in_an_emails_text() {
    let (service, _fake, store) = setup_with_store().await;
    let now = chrono::Utc::now();
    let text = "How about 1pm UTC tomorrow?";
    let start = format!("{}T13:00:00Z", (now + chrono::Duration::days(1)).format("%Y-%m-%d"));
    let id = text_email(&store, "1", "kim@other.example", now, text).await;

    let invite = service.meeting_invite(id).await.unwrap().expect("a suggestion");
    assert_eq!((invite.source, invite.service, invite.in_calendar), (InviteSource::Suggested, None, false));
    let event = invite.event.unwrap();
    assert_eq!((event.title.as_str(), event.start.as_str(), event.online_url), ("Roadmap", start.as_str(), None));

    let input = service.event_from_message(id).await.unwrap();
    assert_eq!((input.title.as_str(), input.start.as_str(), input.location.as_str()), ("Roadmap", start.as_str(), ""));
    assert!(input.attendees.is_none(), "nobody is invited");
    service.create_event("a", EventInput { calendar_id: "main".into(), ..input }).await.unwrap();
    assert!(service.meeting_invite(id).await.unwrap().unwrap().in_calendar);

    // One you sent too.
    let id = text_email(&store, "2", "A@x.example", now, "How about 3pm UTC tomorrow?").await;
    assert_eq!(service.meeting_invite(id).await.unwrap().unwrap().source, InviteSource::Suggested);
    // An automatic one, and times gone by (whoever sent it): not suggested.
    let old = now - chrono::Duration::days(7);
    for (n, from, sent) in [("3", "no-reply@shop.example", now), ("4", "kim@other.example", old), ("6", "a@x.example", old)] {
        let id = text_email(&store, n, from, sent, text).await;
        assert!(service.meeting_invite(id).await.unwrap().is_none(), "{from}");
    }
    // With a join link too.
    let id = text_email(&store, "5", "kim@other.example", now, "How about 2pm UTC tomorrow? https://zoom.us/j/5").await;
    let invite = service.meeting_invite(id).await.unwrap().unwrap();
    assert_eq!((invite.source, invite.service.as_deref()), (InviteSource::Suggested, Some("Zoom")));
}

#[tokio::test]
async fn a_reply_is_read_with_the_email_it_answers() {
    let (service, _fake, store) = setup_with_store().await;
    let now = chrono::Utc::now();
    let ago = |hours: i64| now - chrono::Duration::hours(hours);
    // In the conversation "c", with its preview.
    let email = async |n: &str, from: &str, sent: chrono::DateTime<chrono::Utc>, text: &str| {
        let id = text_email(&store, n, from, sent, text).await;
        let msg = RemoteMessage {
            remote_id: n.into(),
            subject: "Re: Roadmap".into(),
            from_name: String::new(),
            from_address: from.into(),
            date: sent.to_rfc3339(),
            flags: crate::types::Flags::default(),
            has_attachments: false,
            preview: text.replace('\n', " "),
            internet_message_id: None,
            categories: None,
            conversation_id: Some("c".into()),
            to: None,
            cc: None,
        };
        store.upsert_remote("a", "inbox", &[msg]).await.unwrap();
        id
    };
    let time = async |id: i64| {
        let invite = service.meeting_invite(id).await.unwrap()?;
        Some((invite.source, invite.event.unwrap().start))
    };
    // Days count from when the time was proposed, not from the reply.
    let day = (ago(30) + chrono::Duration::days(3)).format("%Y-%m-%d");
    let proposal = "How about 1pm UTC on ".to_string() + &(ago(30) + chrono::Duration::days(3)).format("%B %-d").to_string() + "?";
    email("1", "a@x.example", ago(30), &proposal).await;
    let yes = email("2", "kim@other.example", ago(5), "That works for me").await;
    assert_eq!(time(yes).await, Some((InviteSource::Answered, format!("{day}T13:00:00Z"))));
    assert_eq!(service.event_from_message(yes).await.unwrap().start, format!("{day}T13:00:00Z"));
    let other = email("3", "kim@other.example", ago(4), "Sorry, could we do 4pm UTC?").await;
    assert_eq!(time(other).await, Some((InviteSource::Suggested, format!("{day}T16:00:00Z"))));
    // The latest one is what's answered, unless an older one is quoted.
    let latest = email("4", "a@x.example", ago(3), "Sure").await;
    assert_eq!(time(latest).await, Some((InviteSource::Answered, format!("{day}T16:00:00Z"))));
    let quoting = format!("Fine by me\n\nOn Mon, someone wrote:\n> {proposal}");
    let quoting = email("5", "lee@other.example", ago(2), &quoting).await;
    assert_eq!(time(quoting).await, Some((InviteSource::Answered, format!("{day}T13:00:00Z"))));
    // The email just before has no time.
    let nothing = email("6", "kim@other.example", ago(1), "Great").await;
    assert_eq!(time(nothing).await, None);

    // Forwarded, not answered.
    let forward = email("9", "kim@other.example", ago(1), &format!("FYI\n\n---------- Forwarded message ---------\nFrom: Alex <a@x.example>\nDate: Mon, Dec 21, 2026 at 9:00 AM\nSubject: Roadmap\n\n{proposal}")).await;
    assert_eq!(time(forward).await, None);

    // Not in the cache: from what it quotes.
    let header = now.with_timezone(&chrono::Local).format("%a, %b %-d, %Y at %-I:%M %p");
    let text = format!("Works for me!\n\nOn {header} Alex <a@x.example> wrote:\n\n> How about 1pm UTC on {}?\n", (now + chrono::Duration::days(2)).format("%B %-d"));
    let id = text_email(&store, "7", "kim@other.example", now, &text).await;
    let start = format!("{}T13:00:00Z", (now + chrono::Duration::days(2)).format("%Y-%m-%d"));
    assert_eq!(time(id).await, Some((InviteSource::Answered, start)));

    // A time gone by.
    let text = "Sounds good\n\nFrom: Alex <a@x.example>\nSent: Tuesday, January 6, 2026 9:00 AM\nTo: Kim\nSubject: Roadmap\n\nHow about 1pm today?";
    let id = text_email(&store, "8", "kim@other.example", now, text).await;
    assert_eq!(time(id).await, None);
}

#[tokio::test]
async fn calendar_files_are_imported_once() {
    let (service, fake) = setup().await;
    let ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:s1\r\nDTSTART:20261208T150000Z\r\nDTEND:20261208T160000Z\r\n\
               SUMMARY:Standup\r\nRRULE:FREQ=WEEKLY;BYDAY=TU\r\nORGANIZER:mailto:kim@other.example\r\n\
               ATTENDEE:mailto:sam@other.example\r\nEND:VEVENT\r\n\
               BEGIN:VEVENT\r\nUID:s1\r\nRECURRENCE-ID:20261215T150000Z\r\nDTSTART:20261215T160000Z\r\nSUMMARY:Standup (moved)\r\nEND:VEVENT\r\n\
               BEGIN:VEVENT\r\nUID:h1\r\nDTSTART;VALUE=DATE:20261225\r\nDTEND;VALUE=DATE:20261226\r\nSUMMARY:Holiday\r\nEND:VEVENT\r\n\
               BEGIN:VEVENT\r\nUID:c1\r\nDTSTART:20261209T150000Z\r\nSUMMARY:Gone\r\nSTATUS:CANCELLED\r\nEND:VEVENT\r\n\
               END:VCALENDAR\r\n";
    let events = service.read_calendar_file(ics).unwrap();
    let titles: Vec<&str> = events.iter().map(|e| e.title.as_str()).collect();
    assert_eq!(titles, ["Standup", "Holiday"], "one per series, not cancelled ones");
    assert_eq!(events[0].recurrence.as_ref().map(|r| r.frequency), Some(Frequency::Weekly));
    assert_eq!((events[1].all_day, events[1].start.as_str(), events[1].end.as_str()), (true, "2026-12-25", "2026-12-26"));
    assert!(service.read_calendar_file("not a calendar").is_err());

    let result = service.import_events("a", "main", events.clone()).await.unwrap();
    assert_eq!((result.added, result.skipped, result.failed.len()), (2, 0, 0));
    assert!(fake.titles("main").contains(&"Holiday".to_string()));
    assert!(fake.calls.lock().unwrap().is_empty(), "nobody invited");
    let again = service.import_events("a", "main", events).await.unwrap();
    assert_eq!((again.added, again.skipped), (0, 2));
    assert_eq!(service.import_events("a", "team", vec![]).await.unwrap_err().kind, ErrorKind::Invalid, "read-only");
}
