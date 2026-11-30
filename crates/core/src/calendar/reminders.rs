//! Event reminders: a clock that finds reminders coming due in the cache
//! and announces each once ([`CoreEvent::Reminders`]).

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use chrono::{DateTime, Local, NaiveTime, TimeZone, Utc};

use super::types::{CalendarEvent, ReminderNotice};
use crate::events::{CoreEvent, EventSink};
use crate::store::Store;

/// Longest wait between checks (the cache changes as calendars sync).
const MAX_WAIT: Duration = Duration::from_secs(60);
const PREF_SETTINGS: &str = "settings";

/// When an event starts on this machine's clock (all-day events: local midnight of their date).
fn local_start(e: &CalendarEvent) -> Option<DateTime<Utc>> {
    let start = DateTime::parse_from_rfc3339(&e.start).ok()?.to_utc();
    if !e.all_day {
        return Some(start);
    }
    Local.from_local_datetime(&start.date_naive().and_time(NaiveTime::MIN)).earliest().map(|t| t.to_utc())
}

/// When the event ends on this machine's clock.
fn local_end(e: &CalendarEvent) -> Option<DateTime<Utc>> {
    let end = DateTime::parse_from_rfc3339(&e.end).ok()?.to_utc();
    if !e.all_day {
        return Some(end);
    }
    Local.from_local_datetime(&end.date_naive().and_time(NaiveTime::MIN)).earliest().map(|t| t.to_utc())
}

/// When the event's reminder is due.
fn due_at(e: &CalendarEvent) -> Option<DateTime<Utc>> {
    Some(local_start(e)? - chrono::Duration::minutes(e.reminder_minutes? as i64))
}

/// Whether reminders are on (Settings → Notifications; on unless turned off).
async fn enabled(store: &Store) -> bool {
    match store.pref(PREF_SETTINGS).await {
        Ok(Some(settings)) => settings["general"]["eventReminders"].as_bool().unwrap_or(true),
        _ => true,
    }
}

/// Reminders due at `now` that haven't been shown; marks them shown.
pub async fn take_due(store: &Store, now: DateTime<Utc>) -> Result<Vec<ReminderNotice>> {
    let mut due = Vec::new();
    for (e, remote_id) in store.reminder_candidates(now).await? {
        if due_at(&e).is_none_or(|t| t > now) || local_end(&e).is_none_or(|end| end <= now) {
            continue;
        }
        if store.reminder_shown(&e.account_id, &e.calendar_id, &remote_id, &e.start).await? {
            // Shown already: again only when a snooze runs out.
            let snoozed = store.reminder_snooze(&e.account_id, &e.calendar_id, &remote_id, &e.start).await?;
            let back = snoozed.and_then(|t| DateTime::parse_from_rfc3339(&t).ok()).is_some_and(|t| t.to_utc() <= now);
            if !back {
                continue;
            }
            store.set_reminder_snooze(&e.account_id, &e.calendar_id, &remote_id, &e.start, None).await?;
        }
        store.mark_reminder_shown(&e.account_id, &e.calendar_id, &remote_id, &e.start).await?;
        due.push(ReminderNotice {
            event_id: e.id,
            account_id: e.account_id,
            title: e.title,
            start: e.start,
            end: e.end,
            all_day: e.all_day,
            location: e.location,
            online_url: e.online_url,
        });
    }
    Ok(due)
}

/// The next reminder due (or snooze running out) after `now`, if any is within reach.
async fn next_due(store: &Store, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let candidates = store.reminder_candidates(now).await.ok()?;
    let due = candidates.iter().filter_map(|(e, _)| due_at(e)).filter(|t| *t > now).min();
    let snooze = store.next_snooze(now).await.ok().flatten();
    due.into_iter().chain(snooze).min()
}

/// Run forever: announce reminders as they come due.
pub async fn run(store: Store, events: Arc<dyn EventSink>) {
    let mut pruned = false;
    loop {
        let now = Utc::now();
        if !pruned {
            let _ = store.prune_reminders_shown(now).await;
            pruned = true;
        }
        match take_due(&store, now).await {
            Ok(due) if !due.is_empty() => {
                if enabled(&store).await {
                    events.emit(CoreEvent::Reminders { reminders: due });
                }
            }
            Ok(_) => {}
            Err(e) => tracing::warn!(error = %format!("{e:#}"), "couldn't check event reminders"),
        }
        let wait = next_due(&store, now)
            .await
            .and_then(|t| (t - Utc::now()).to_std().ok())
            .map_or(MAX_WAIT, |w| w.min(MAX_WAIT))
            .max(Duration::from_secs(1));
        tokio::time::sleep(wait).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::{preset_config, Account, ProviderKind};
    use crate::calendar::{EventKind, RemoteCalendar, RemoteEvent, ResponseStatus, Sensitivity, ShowAs};

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().to_utc()
    }

    fn event(id: &str, start: &str, reminder: Option<u32>) -> RemoteEvent {
        RemoteEvent {
            remote_id: id.into(),
            change_key: Some(start.into()),
            series_id: None,
            kind: EventKind::Single,
            title: id.into(),
            location: String::new(),
            start: at(start),
            end: at(start) + chrono::Duration::minutes(30),
            all_day: false,
            time_zone: None,
            show_as: ShowAs::Busy,
            sensitivity: Sensitivity::Normal,
            categories: vec![],
            organizer: None,
            is_organizer: true,
            attendees: vec![],
            my_response: ResponseStatus::Organizer,
            reminder_minutes: reminder,
            online_url: None,
            is_cancelled: false,
            preview: String::new(),
            has_attachments: false,
        }
    }

    #[tokio::test]
    async fn reminders_come_due_once() {
        let store = Store::in_memory().await.unwrap();
        store
            .insert_account(&Account {
                id: "a".into(),
                email: "a@x.example".into(),
                display_name: "A".into(),
                provider: ProviderKind::Outlook,
                config: preset_config(ProviderKind::Outlook),
                label: None,
                use_mail: true,
                use_calendar: true,
            })
            .await
            .unwrap();
        let cal = |id: &str, can_edit| RemoteCalendar {
            id: id.into(), name: id.into(), color: None, can_edit, is_default: false, owner: None, online_meetings: false,
        };
        store.replace_calendars("a", &[cal("mine", true), cal("shared", false)]).await.unwrap();
        let mut cancelled = event("cancelled", "2026-12-01T10:00:00Z", Some(15));
        cancelled.is_cancelled = true;
        store
            .upsert_events("a", "mine", &[
                event("soon", "2026-12-01T10:00:00Z", Some(15)),
                event("later", "2026-12-01T11:00:00Z", Some(15)),
                event("none", "2026-12-01T10:00:00Z", None),
                cancelled,
            ])
            .await
            .unwrap();
        store.upsert_events("a", "shared", &[event("theirs", "2026-12-01T10:00:00Z", Some(15))]).await.unwrap();

        let now = at("2026-12-01T09:40:00Z");
        assert!(take_due(&store, now).await.unwrap().is_empty());
        assert_eq!(next_due(&store, now).await, Some(at("2026-12-01T09:45:00Z")));

        let now = at("2026-12-01T09:46:00Z");
        let due: Vec<String> = take_due(&store, now).await.unwrap().into_iter().map(|r| r.title).collect();
        assert_eq!(due, ["soon"]);
        assert!(take_due(&store, now).await.unwrap().is_empty(), "shown once");

        // Moved later: reminds again for the new time.
        store.upsert_events("a", "mine", &[event("soon", "2026-12-01T10:30:00Z", Some(15))]).await.unwrap();
        let due: Vec<String> = take_due(&store, at("2026-12-01T10:16:00Z")).await.unwrap().into_iter().map(|r| r.title).collect();
        assert_eq!(due, ["soon"]);

        // Snoozed: back when the snooze runs out, once.
        store.set_reminder_snooze("a", "mine", "soon", "2026-12-01T10:30:00Z", Some("2026-12-01T10:21:00Z")).await.unwrap();
        assert_eq!(next_due(&store, at("2026-12-01T10:17:00Z")).await, Some(at("2026-12-01T10:21:00Z")));
        assert!(take_due(&store, at("2026-12-01T10:18:00Z")).await.unwrap().is_empty());
        let due: Vec<String> = take_due(&store, at("2026-12-01T10:21:30Z")).await.unwrap().into_iter().map(|r| r.title).collect();
        assert_eq!(due, ["soon"]);
        assert!(take_due(&store, at("2026-12-01T10:22:00Z")).await.unwrap().is_empty());

        // Over: no reminder.
        assert!(take_due(&store, at("2026-12-01T12:00:00Z")).await.unwrap().is_empty());
    }
}
