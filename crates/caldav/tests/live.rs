//! Against a real CalDAV server (not run by default):
//!
//!   TOKUSHI_CALDAV_URL=http://127.0.0.1:5232/ TOKUSHI_CALDAV_USER=tester \
//!   TOKUSHI_CALDAV_PASSWORD=pw cargo test -p tokushi-caldav --test live -- --ignored --nocapture
//!
//! It makes a calendar, works in it, and deletes it.  The meeting emails
//! (Tokushi sends them itself) are caught here instead of sent.  Passes
//! against Radicale (see the run-tokushi skill) and Xandikos
//! (`docker run -p 127.0.0.1:8090:8000 ghcr.io/jelmer/xandikos --listen-address 0.0.0.0
//! --port 8000 -d /data --defaults`, URL `http://127.0.0.1:8090/`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use tokushi_caldav::CalDavCalendar;
use tokushi_core::account::{preset_config, Account, ProviderKind};
use tokushi_core::calendar::*;
use tokushi_core::provider::*;
use tokushi_core::types::Folder;

struct Password(String);

#[async_trait]
impl CredentialSource for Password {
    async fn credential(&self) -> Result<Credential> {
        Ok(Credential::Password(self.0.clone()))
    }
}

/// Catches the meeting emails.
#[derive(Default)]
struct Outbox(Mutex<Vec<OutgoingMessage>>);

#[async_trait]
impl MailProvider for Outbox {
    async fn verify(&self) -> Result<()> {
        Ok(())
    }
    async fn list_folders(&self) -> Result<Vec<Folder>> {
        Ok(Vec::new())
    }
    async fn sync_folder(&self, _req: SyncRequest<'_>, _sink: &mut dyn SyncSink) -> Result<serde_json::Value> {
        unimplemented!()
    }
    async fn fetch_body(&self, _msg: &MessageRef) -> Result<FetchedBody> {
        unimplemented!()
    }
    async fn set_flag(&self, _msg: &MessageRef, _change: FlagChange) -> Result<()> {
        Ok(())
    }
    async fn mark_folder_read(&self, _folder_id: &str, _job: &dyn JobProgress) -> Result<()> {
        Ok(())
    }
    async fn move_message(&self, _msg: &MessageRef, _to: &str) -> Result<Option<String>> {
        Ok(None)
    }
    async fn delete_permanently(&self, _msg: &MessageRef) -> Result<()> {
        Ok(())
    }
    async fn save_draft(&self, _f: &str, _d: &str, _r: Option<&str>, _m: &OutgoingMessage) -> Result<Option<String>> {
        Ok(None)
    }
    async fn send(&self, msg: &OutgoingMessage, _draft: Option<&str>) -> Result<()> {
        self.0.lock().unwrap().push(msg.clone());
        Ok(())
    }
}

impl Outbox {
    fn take(&self) -> Vec<(String, String, String)> {
        self.0
            .lock()
            .unwrap()
            .drain(..)
            .map(|m| (m.to_address, m.subject, m.calendar.map(|c| c.method).unwrap_or_default()))
            .collect()
    }
}

/// The cache, as a map.
#[derive(Default)]
struct Cache {
    events: HashMap<String, RemoteEvent>,
    seen:   Vec<String>,
    writes: usize,
}

#[async_trait]
impl CalendarSink for Cache {
    async fn upsert(&mut self, events: Vec<RemoteEvent>) -> Result<()> {
        for e in events {
            self.seen.push(e.remote_id.clone());
            self.writes += 1;
            self.events.insert(e.remote_id.clone(), e);
        }
        Ok(())
    }
    async fn remove(&mut self, ids: Vec<String>) -> Result<()> {
        for id in ids {
            self.events.remove(&id);
        }
        Ok(())
    }
    async fn remove_unseen(&mut self) -> Result<()> {
        let seen = std::mem::take(&mut self.seen);
        self.events.retain(|id, _| seen.contains(id));
        Ok(())
    }
}

impl Cache {
    fn titles(&self) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = self.events.values().map(|e| (e.start.to_rfc3339(), e.title.clone())).collect();
        v.sort();
        v
    }
}

fn input(calendar: &str, title: &str, start: DateTime<Utc>, minutes: i64) -> EventInput {
    EventInput {
        calendar_id: calendar.into(),
        title: title.into(),
        location: String::new(),
        start: start.to_rfc3339(),
        end: (start + Duration::minutes(minutes)).to_rfc3339(),
        all_day: false,
        time_zone: Some("Europe/Berlin".into()),
        show_as: ShowAs::Busy,
        sensitivity: Sensitivity::Normal,
        categories: Vec::new(),
        reminder_minutes: Some(15),
        body_html: None,
        recurrence: None,
        attendees: None,
        online_meeting: None,
    }
}

#[tokio::test]
#[ignore]
async fn works_against_a_real_server() {
    let url = std::env::var("TOKUSHI_CALDAV_URL").expect("TOKUSHI_CALDAV_URL");
    let user = std::env::var("TOKUSHI_CALDAV_USER").unwrap_or_else(|_| "tester".into());
    let password = std::env::var("TOKUSHI_CALDAV_PASSWORD").unwrap_or_else(|_| "pw".into());
    let mut config = preset_config(ProviderKind::Imap);
    config.username = user.clone();
    config.calendar_url = Some(url);
    let account = Account { id: "a".into(), email: "me@example.com".into(), display_name: "Me".into(), provider: ProviderKind::Imap, config, label: None, use_mail: true, use_calendar: true };
    let outbox = Arc::new(Outbox::default());
    let cal = CalDavCalendar::new(&account, Arc::new(Password(password)), outbox.clone());

    let before = cal.list_calendars().await.unwrap();
    println!("calendars before: {:?}", before.iter().map(|c| &c.name).collect::<Vec<_>>());
    let made = cal.create_calendar("Tokushi test").await.unwrap();
    let id = made.id.clone();
    let listed = cal.list_calendars().await.unwrap();
    let mine = listed.iter().find(|c| c.id == id).expect("the new calendar is listed");
    assert_eq!(mine.name, "Tokushi test");
    assert!(mine.can_edit);

    let now = Utc::now();
    let base = (now + Duration::days(7)).date_naive().and_hms_opt(8, 0, 0).unwrap().and_utc();
    let window = SyncWindow::around(now);

    // A meeting: the attendee gets an invitation.
    let mut meeting = input(&id, "Planning", base, 60);
    meeting.attendees = Some(vec![Invitee { name: "Bo".into(), address: "bo@example.org".into(), kind: AttendeeKind::Required }]);
    let created = cal.create_event(&id, &meeting).await.unwrap();
    assert_eq!(created.kind, EventKind::Single);
    assert!(created.is_organizer);
    assert_eq!(outbox.take(), [("bo@example.org".into(), "Invitation: Planning".into(), "REQUEST".into())]);

    // A weekly series of five.
    let mut weekly = input(&id, "Standup", base + Duration::hours(2), 15);
    weekly.recurrence = Some(Recurrence {
        frequency: Frequency::Weekly,
        interval: 1,
        days_of_week: Vec::new(),
        day_of_month: None,
        week_of_month: None,
        month: None,
        until: None,
        count: Some(5),
    });
    let series = cal.create_event(&id, &weekly).await.unwrap();
    assert_eq!(series.kind, EventKind::SeriesMaster);
    let uid = series.remote_id.clone();

    let mut cache = Cache::default();
    let cursor = cal
        .sync_calendar(CalendarSyncRequest { calendar_id: &id, cursor: None, window }, &mut cache)
        .await
        .unwrap();
    assert_eq!(cache.events.len(), 6, "{:#?}", cache.titles());
    let occurrences: Vec<&RemoteEvent> = {
        let mut v: Vec<&RemoteEvent> = cache.events.values().filter(|e| e.series_id.as_deref() == Some(uid.as_str())).collect();
        v.sort_by_key(|e| e.start);
        v
    };
    assert_eq!(occurrences.len(), 5);
    assert_eq!(occurrences[0].reminder_minutes, Some(15));
    let second = occurrences[1].remote_id.clone();
    let third = occurrences[2].remote_id.clone();
    let second_start = occurrences[1].start;

    // Nothing changed: no rewrite.
    let mut again = Cache::default();
    let cursor = cal
        .sync_calendar(CalendarSyncRequest { calendar_id: &id, cursor: Some(cursor), window }, &mut again)
        .await
        .unwrap();
    assert_eq!(again.writes, 0, "an unchanged calendar isn't listed again");

    // Move one occurrence an hour later; delete another.
    let mut moved = input(&id, "Standup (late)", second_start + Duration::hours(1), 15);
    moved.reminder_minutes = None;
    let changed = cal.update_event(&id, &second, &moved).await.unwrap();
    assert_eq!(changed.kind, EventKind::Exception);
    assert_eq!(changed.remote_id, second);
    cal.delete_event(&id, &third).await.unwrap();
    let cursor = cal
        .sync_calendar(CalendarSyncRequest { calendar_id: &id, cursor: Some(cursor), window }, &mut cache)
        .await
        .unwrap();
    let late = &cache.events[&second];
    assert_eq!((late.title.as_str(), late.start, late.kind), ("Standup (late)", second_start + Duration::hours(1), EventKind::Exception));
    assert!(!cache.events.contains_key(&third));
    assert_eq!(cache.events.len(), 5);

    // The series' details: its pattern reads back.
    let read = cal.series(&id, &uid).await.unwrap();
    assert_eq!(read.recurrence.as_ref().map(|r| (r.frequency, r.count)), Some((Frequency::Weekly, Some(5))));

    // Rename the whole series: the moved one keeps its own title.
    let mut renamed = input(&id, "Daily sync", base + Duration::hours(2), 15);
    renamed.recurrence = None;
    cal.update_event(&id, &uid, &renamed).await.unwrap();
    let cursor = cal
        .sync_calendar(CalendarSyncRequest { calendar_id: &id, cursor: Some(cursor), window }, &mut cache)
        .await
        .unwrap();
    let titles: Vec<String> = cache.titles().into_iter().map(|(_, t)| t).collect();
    assert_eq!(titles.iter().filter(|t| *t == "Daily sync").count(), 3, "{titles:?}");
    assert!(titles.contains(&"Standup (late)".to_string()));

    // End the series after its second week ("this and following" does this).
    let mut ended = read.recurrence.clone().unwrap();
    ended.count = None;
    ended.until = Some((base + Duration::days(7)).format("%Y-%m-%d").to_string());
    cal.set_recurrence(&id, &uid, &ended, base.date_naive(), Some("Europe/Berlin")).await.unwrap();
    let cursor = cal
        .sync_calendar(CalendarSyncRequest { calendar_id: &id, cursor: Some(cursor), window }, &mut cache)
        .await
        .unwrap();
    let left: Vec<&RemoteEvent> = cache.events.values().filter(|e| e.series_id.as_deref() == Some(uid.as_str())).collect();
    assert_eq!(left.len(), 2, "{:#?}", cache.titles());
    assert_eq!(cal.series(&id, &uid).await.unwrap().recurrence.unwrap().until, ended.until);

    // An invitation that came by email: accept it.
    let invite = format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:invite-{}\r\nDTSTAMP:20261101T000000Z\r\nSEQUENCE:0\r\n\
         DTSTART:{}\r\nDTEND:{}\r\nSUMMARY:Their meeting\r\nORGANIZER;CN=Kim:mailto:kim@example.net\r\n\
         ATTENDEE;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:me@example.com\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
        now.timestamp(),
        (base + Duration::days(1)).format("%Y%m%dT%H%M%SZ"),
        (base + Duration::days(1) + Duration::hours(1)).format("%Y%m%dT%H%M%SZ"),
    );
    let accept = RsvpInput { response: Rsvp::Accept, comment: "See you".into(), send: true, proposed_start: None, proposed_end: None };
    cal.add_invitation(&id, &invite, &accept).await.unwrap();
    assert_eq!(outbox.take(), [("kim@example.net".into(), "Accepted: Their meeting".into(), "REPLY".into())]);
    let cursor = cal
        .sync_calendar(CalendarSyncRequest { calendar_id: &id, cursor: Some(cursor), window }, &mut cache)
        .await
        .unwrap();
    let theirs = cache.events.values().find(|e| e.title == "Their meeting").expect("the invitation is in the calendar").clone();
    assert!(!theirs.is_organizer);
    assert_eq!(theirs.my_response, ResponseStatus::Accepted);

    // Change your mind: tentative, with a note.
    let maybe = RsvpInput { response: Rsvp::Tentative, comment: String::new(), send: true, proposed_start: None, proposed_end: None };
    cal.respond(&id, &theirs.remote_id, &maybe).await.unwrap();
    assert_eq!(outbox.take()[0].2, "REPLY");

    // Bo answers the meeting by email: recorded.
    let reply = format!(
        "BEGIN:VCALENDAR\r\nMETHOD:REPLY\r\nBEGIN:VEVENT\r\nUID:{}\r\nDTSTART:{}\r\nORGANIZER:mailto:me@example.com\r\n\
         ATTENDEE;PARTSTAT=ACCEPTED:mailto:bo@example.org\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
        created.remote_id,
        base.format("%Y%m%dT%H%M%SZ")
    );
    assert!(cal.apply_reply(&id, &reply).await.unwrap());
    assert!(!cal.apply_reply(&id, &reply).await.unwrap(), "already recorded");
    let cursor = cal
        .sync_calendar(CalendarSyncRequest { calendar_id: &id, cursor: Some(cursor), window }, &mut cache)
        .await
        .unwrap();
    let planning = &cache.events[&created.remote_id];
    assert_eq!(planning.attendees[0].response, ResponseStatus::Accepted);

    // Free / busy: whatever the server knows (scheduling servers), never an error.
    let busy = cal.free_busy(&["bo@example.org".into()], base, base + Duration::days(1)).await.unwrap();
    println!("free/busy: {busy:?}");

    // Cancel the meeting with a note.
    cal.cancel_event(&id, &created.remote_id, "Not needed").await.unwrap();
    assert_eq!(outbox.take(), [("bo@example.org".into(), "Cancelled: Planning".into(), "CANCEL".into())]);
    cal.sync_calendar(CalendarSyncRequest { calendar_id: &id, cursor: Some(cursor), window }, &mut cache)
        .await
        .unwrap();
    assert!(!cache.events.contains_key(&created.remote_id));

    cal.rename_calendar(&id, "Tokushi test 2").await.unwrap();
    assert!(cal.list_calendars().await.unwrap().iter().any(|c| c.name == "Tokushi test 2"));
    cal.delete_calendar(&id).await.unwrap();
    assert!(!cal.list_calendars().await.unwrap().iter().any(|c| c.id == id));
}
