//! Cached calendars and events.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use chrono::{DateTime, SecondsFormat, Utc};
use serde::de::DeserializeOwned;
use serde::Serialize;
use sqlx::AssertSqlSafe;

use super::Store;
use crate::calendar::{Calendar, CalendarEvent, EventPerson, RemoteCalendar, RemoteEvent};

/// RFC 3339 UTC with a `Z`, so stored times sort as text.
pub fn utc_text(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// A unit enum's serde name (`"busy"`), for its text column.
fn enum_text<T: Serialize>(value: T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(s)) => s,
        _ => String::new(),
    }
}

/// The enum named by a text column; the default when unknown.
fn enum_from<T: DeserializeOwned + Default>(text: &str) -> T {
    serde_json::from_value(serde_json::Value::String(text.to_string())).unwrap_or_default()
}

fn person(name: Option<String>, address: Option<String>) -> Option<EventPerson> {
    match (name, address) {
        (None, None) => None,
        (name, address) => Some(EventPerson { name: name.unwrap_or_default(), address: address.unwrap_or_default() }),
    }
}

type CalendarRow = (String, String, String, Option<String>, bool, bool, Option<String>, Option<String>, bool);

const CALENDAR_COLUMNS: &str =
    "account_id, id, name, color, can_edit, is_default, owner_name, owner_address, online_meetings";

fn calendar_from_row(
    (account_id, id, name, color, can_edit, is_default, owner_name, owner_address, online_meetings): CalendarRow,
) -> Calendar {
    Calendar { account_id, id, name, color, can_edit, is_default, owner: person(owner_name, owner_address), online_meetings }
}

#[derive(sqlx::FromRow)]
struct EventRow {
    id:                i64,
    account_id:        String,
    calendar_id:       String,
    series_id:         Option<String>,
    kind:              String,
    title:             String,
    location:          String,
    start_at:          String,
    end_at:            String,
    all_day:           bool,
    time_zone:         Option<String>,
    show_as:           String,
    sensitivity:       String,
    categories:        String,
    organizer_name:    Option<String>,
    organizer_address: Option<String>,
    is_organizer:      bool,
    attendees:         String,
    my_response:       String,
    reminder_minutes:  Option<i64>,
    online_url:        Option<String>,
    is_cancelled:      bool,
    preview:           String,
    has_attachments:   bool,
}

const EVENT_COLUMNS: &str = "id, account_id, calendar_id, series_id, kind, title, location, start_at, end_at, all_day,
    time_zone, show_as, sensitivity, categories, organizer_name, organizer_address, is_organizer, attendees,
    my_response, reminder_minutes, online_url, is_cancelled, preview, has_attachments";

impl From<EventRow> for CalendarEvent {
    fn from(r: EventRow) -> Self {
        Self {
            id:               r.id,
            account_id:       r.account_id,
            calendar_id:      r.calendar_id,
            series_id:        r.series_id,
            kind:             enum_from(&r.kind),
            title:            r.title,
            location:         r.location,
            start:            r.start_at,
            end:              r.end_at,
            all_day:          r.all_day,
            time_zone:        r.time_zone,
            show_as:          enum_from(&r.show_as),
            sensitivity:      enum_from(&r.sensitivity),
            categories:       serde_json::from_str(&r.categories).unwrap_or_default(),
            organizer:        person(r.organizer_name, r.organizer_address),
            is_organizer:     r.is_organizer,
            attendees:        serde_json::from_str(&r.attendees).unwrap_or_default(),
            my_response:      enum_from(&r.my_response),
            reminder_minutes: r.reminder_minutes.and_then(|m| u32::try_from(m).ok()),
            online_url:       r.online_url,
            is_cancelled:     r.is_cancelled,
            preview:          r.preview,
            has_attachments:  r.has_attachments,
        }
    }
}

impl Store {
    /// Cached calendars of one account, or of every account, in server order.
    pub async fn calendars(&self, account_id: Option<&str>) -> Result<Vec<Calendar>> {
        let rows: Vec<CalendarRow> = sqlx::query_as(AssertSqlSafe(format!(
            "SELECT {CALENDAR_COLUMNS} FROM calendars
             WHERE ?1 IS NULL OR account_id = ?1 ORDER BY account_id, position"
        )))
        .bind(account_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(calendar_from_row).collect())
    }

    /// Make the cached calendar list match the server's.  Calendars that
    /// vanished go with their events.  Returns whether anything changed.
    pub async fn replace_calendars(&self, account_id: &str, calendars: &[RemoteCalendar]) -> Result<bool> {
        let existing = self.calendars(Some(account_id)).await?;
        let mut changed = existing.len() != calendars.len();
        let mut tx = self.write_tx().await?;
        for (position, c) in calendars.iter().enumerate() {
            let cached = Calendar {
                account_id: account_id.to_string(),
                id:         c.id.clone(),
                name:       c.name.clone(),
                color:      c.color.clone(),
                can_edit:   c.can_edit,
                is_default: c.is_default,
                owner:      c.owner.clone(),
                online_meetings: c.online_meetings,
            };
            if existing.get(position) == Some(&cached) {
                continue;
            }
            changed = true;
            sqlx::query(
                "INSERT INTO calendars (account_id, id, name, color, can_edit, is_default, owner_name, owner_address, position,
                                        online_meetings)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT(account_id, id) DO UPDATE SET
                   name = excluded.name, color = excluded.color, can_edit = excluded.can_edit,
                   is_default = excluded.is_default, owner_name = excluded.owner_name,
                   owner_address = excluded.owner_address, position = excluded.position,
                   online_meetings = excluded.online_meetings",
            )
            .bind(account_id)
            .bind(&c.id)
            .bind(&c.name)
            .bind(&c.color)
            .bind(c.can_edit)
            .bind(c.is_default)
            .bind(c.owner.as_ref().map(|o| &o.name))
            .bind(c.owner.as_ref().map(|o| &o.address))
            .bind(position as i64)
            .bind(c.online_meetings)
            .execute(&mut *tx)
            .await?;
        }
        let keep: HashSet<&str> = calendars.iter().map(|c| c.id.as_str()).collect();
        for gone in existing.iter().filter(|c| !keep.contains(c.id.as_str())) {
            sqlx::query("DELETE FROM calendars WHERE account_id = ? AND id = ?")
                .bind(account_id)
                .bind(&gone.id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(changed)
    }

    pub async fn calendar_cursor(&self, account_id: &str, calendar_id: &str) -> Result<Option<serde_json::Value>> {
        let cursor: Option<Option<String>> =
            sqlx::query_scalar("SELECT cursor FROM calendars WHERE account_id = ? AND id = ?")
                .bind(account_id)
                .bind(calendar_id)
                .fetch_optional(&self.pool)
                .await?;
        Ok(cursor.flatten().and_then(|c| serde_json::from_str(&c).ok()))
    }

    pub async fn set_calendar_cursor(&self, account_id: &str, calendar_id: &str, cursor: &serde_json::Value) -> Result<()> {
        sqlx::query("UPDATE calendars SET cursor = ?, synced_at = ? WHERE account_id = ? AND id = ?")
            .bind(serde_json::to_string(cursor)?)
            .bind(super::now_rfc3339())
            .bind(account_id)
            .bind(calendar_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Remote id → change key of every cached event in a calendar.
    pub async fn event_change_keys(&self, account_id: &str, calendar_id: &str) -> Result<HashMap<String, Option<String>>> {
        let rows: Vec<(String, Option<String>)> = sqlx::query_as(
            "SELECT remote_id, change_key FROM calendar_events WHERE account_id = ? AND calendar_id = ?",
        )
        .bind(account_id)
        .bind(calendar_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().collect())
    }

    pub async fn upsert_events(&self, account_id: &str, calendar_id: &str, events: &[RemoteEvent]) -> Result<()> {
        if events.is_empty() {
            return Ok(());
        }
        let mut tx = self.write_tx().await?;
        for e in events {
            sqlx::query(
                "INSERT INTO calendar_events (
                    account_id, calendar_id, remote_id, change_key, series_id, kind, title, location,
                    start_at, end_at, all_day, time_zone, show_as, sensitivity, categories,
                    organizer_name, organizer_address, is_organizer, attendees, my_response,
                    reminder_minutes, online_url, is_cancelled, preview, has_attachments)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT(account_id, calendar_id, remote_id) DO UPDATE SET
                    change_key = excluded.change_key, series_id = excluded.series_id, kind = excluded.kind,
                    title = excluded.title, location = excluded.location, start_at = excluded.start_at,
                    end_at = excluded.end_at, all_day = excluded.all_day, time_zone = excluded.time_zone,
                    show_as = excluded.show_as, sensitivity = excluded.sensitivity,
                    categories = excluded.categories, organizer_name = excluded.organizer_name,
                    organizer_address = excluded.organizer_address, is_organizer = excluded.is_organizer,
                    attendees = excluded.attendees, my_response = excluded.my_response,
                    reminder_minutes = excluded.reminder_minutes, online_url = excluded.online_url,
                    is_cancelled = excluded.is_cancelled, preview = excluded.preview,
                    has_attachments = excluded.has_attachments, body_html = NULL",
            )
            .bind(account_id)
            .bind(calendar_id)
            .bind(&e.remote_id)
            .bind(&e.change_key)
            .bind(&e.series_id)
            .bind(enum_text(e.kind))
            .bind(&e.title)
            .bind(&e.location)
            .bind(utc_text(e.start))
            .bind(utc_text(e.end))
            .bind(e.all_day)
            .bind(&e.time_zone)
            .bind(enum_text(e.show_as))
            .bind(enum_text(e.sensitivity))
            .bind(serde_json::to_string(&e.categories)?)
            .bind(e.organizer.as_ref().map(|o| &o.name))
            .bind(e.organizer.as_ref().map(|o| &o.address))
            .bind(e.is_organizer)
            .bind(serde_json::to_string(&e.attendees)?)
            .bind(enum_text(e.my_response))
            .bind(e.reminder_minutes.map(i64::from))
            .bind(&e.online_url)
            .bind(e.is_cancelled)
            .bind(&e.preview)
            .bind(e.has_attachments)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn remove_events(&self, account_id: &str, calendar_id: &str, remote_ids: &[String]) -> Result<()> {
        if remote_ids.is_empty() {
            return Ok(());
        }
        let mut tx = self.write_tx().await?;
        for id in remote_ids {
            sqlx::query("DELETE FROM calendar_events WHERE account_id = ? AND calendar_id = ? AND remote_id = ?")
                .bind(account_id)
                .bind(calendar_id)
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Remove a series: its master and every occurrence cached.
    pub async fn remove_series(&self, account_id: &str, calendar_id: &str, series_id: &str) -> Result<()> {
        sqlx::query(
            "DELETE FROM calendar_events WHERE account_id = ?1 AND calendar_id = ?2 AND (series_id = ?3 OR remote_id = ?3)",
        )
        .bind(account_id)
        .bind(calendar_id)
        .bind(series_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn calendar(&self, account_id: &str, calendar_id: &str) -> Result<Option<Calendar>> {
        Ok(self.calendars(Some(account_id)).await?.into_iter().find(|c| c.id == calendar_id))
    }

    /// The local id of a cached event.
    pub async fn event_id(&self, account_id: &str, calendar_id: &str, remote_id: &str) -> Result<Option<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT id FROM calendar_events WHERE account_id = ? AND calendar_id = ? AND remote_id = ?",
        )
        .bind(account_id)
        .bind(calendar_id)
        .bind(remote_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// The remote id, and the cached description if fetched.
    pub async fn event_remote(&self, id: i64) -> Result<Option<(String, Option<String>)>> {
        Ok(sqlx::query_as("SELECT remote_id, body_html FROM calendar_events WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    pub async fn set_event_body(&self, id: i64, html: &str) -> Result<()> {
        sqlx::query("UPDATE calendar_events SET body_html = ? WHERE id = ?").bind(html).bind(id).execute(&self.pool).await?;
        Ok(())
    }

    /// Events with a reminder that could be due around `now`: in your own
    /// (writable) calendars, not cancelled or declined, not over, starting
    /// within the longest reminder (a week and a day).  Each with its
    /// calendar and remote id.
    pub async fn reminder_candidates(&self, now: DateTime<Utc>) -> Result<Vec<(CalendarEvent, String)>> {
        #[derive(sqlx::FromRow)]
        struct Row {
            #[sqlx(flatten)]
            event:     EventRow,
            remote_id: String,
        }
        let rows: Vec<Row> = sqlx::query_as(AssertSqlSafe(format!(
            "SELECT {}, e.remote_id FROM calendar_events e
             JOIN calendars c ON c.account_id = e.account_id AND c.id = e.calendar_id
             WHERE c.can_edit = 1 AND e.reminder_minutes IS NOT NULL AND e.is_cancelled = 0
               AND e.my_response <> 'declined' AND e.kind <> 'series_master'
               AND e.end_at > ?1 AND e.start_at < ?2",
            EVENT_COLUMNS.split(',').map(|c| format!("e.{}", c.trim())).collect::<Vec<_>>().join(", ")
        )))
        // Floating all-day events run up to a day past their UTC end.
        .bind(utc_text(now - chrono::Duration::hours(14)))
        .bind(utc_text(now + chrono::Duration::days(8)))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| (CalendarEvent::from(r.event), r.remote_id)).collect())
    }

    pub async fn reminder_shown(&self, account_id: &str, calendar_id: &str, remote_id: &str, start: &str) -> Result<bool> {
        let n: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM reminders_shown WHERE account_id = ? AND calendar_id = ? AND remote_id = ? AND start_at = ?",
        )
        .bind(account_id)
        .bind(calendar_id)
        .bind(remote_id)
        .bind(start)
        .fetch_one(&self.pool)
        .await?;
        Ok(n > 0)
    }

    pub async fn mark_reminder_shown(&self, account_id: &str, calendar_id: &str, remote_id: &str, start: &str) -> Result<()> {
        sqlx::query(
            "INSERT OR IGNORE INTO reminders_shown (account_id, calendar_id, remote_id, start_at, shown_at) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(account_id)
        .bind(calendar_id)
        .bind(remote_id)
        .bind(start)
        .bind(super::now_rfc3339())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// When a snoozed reminder comes back (`None`: not snoozed).
    pub async fn reminder_snooze(&self, account_id: &str, calendar_id: &str, remote_id: &str, start: &str) -> Result<Option<String>> {
        Ok(sqlx::query_scalar(
            "SELECT snooze_until FROM reminders_shown WHERE account_id = ? AND calendar_id = ? AND remote_id = ? AND start_at = ?",
        )
        .bind(account_id)
        .bind(calendar_id)
        .bind(remote_id)
        .bind(start)
        .fetch_optional(&self.pool)
        .await?
        .flatten())
    }

    /// Snooze a reminder until `until` (RFC 3339 UTC), or clear the snooze.
    pub async fn set_reminder_snooze(
        &self,
        account_id: &str,
        calendar_id: &str,
        remote_id: &str,
        start: &str,
        until: Option<&str>,
    ) -> Result<()> {
        self.mark_reminder_shown(account_id, calendar_id, remote_id, start).await?;
        sqlx::query(
            "UPDATE reminders_shown SET snooze_until = ? WHERE account_id = ? AND calendar_id = ? AND remote_id = ? AND start_at = ?",
        )
        .bind(until)
        .bind(account_id)
        .bind(calendar_id)
        .bind(remote_id)
        .bind(start)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The next snoozed reminder coming back after `now`.
    pub async fn next_snooze(&self, now: DateTime<Utc>) -> Result<Option<DateTime<Utc>>> {
        let next: Option<String> = sqlx::query_scalar("SELECT MIN(snooze_until) FROM reminders_shown WHERE snooze_until > ?")
            .bind(utc_text(now))
            .fetch_one(&self.pool)
            .await?;
        Ok(next.and_then(|t| DateTime::parse_from_rfc3339(&t).ok()).map(|t| t.to_utc()))
    }

    /// The account and calendar of a cached event, with its remote id and start.
    pub async fn event_keys(&self, id: i64) -> Result<Option<(String, String, String, String)>> {
        Ok(sqlx::query_as("SELECT account_id, calendar_id, remote_id, start_at FROM calendar_events WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Cached events of an account whose remote id or series is `remote_id`
    /// (a meeting email's event), soonest first.
    pub async fn events_by_remote(&self, account_id: &str, remote_id: &str) -> Result<Vec<CalendarEvent>> {
        let rows: Vec<EventRow> = sqlx::query_as(AssertSqlSafe(format!(
            "SELECT {EVENT_COLUMNS} FROM calendar_events
             WHERE account_id = ?1 AND (remote_id = ?2 OR series_id = ?2) ORDER BY start_at"
        )))
        .bind(account_id)
        .bind(remote_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(CalendarEvent::from).collect())
    }

    /// Cached occurrences of a series starting before `before` (RFC 3339).
    pub async fn count_occurrences_before(&self, account_id: &str, calendar_id: &str, series_id: &str, before: &str) -> Result<u32> {
        let n: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM calendar_events WHERE account_id = ? AND calendar_id = ? AND series_id = ? AND start_at < ?",
        )
        .bind(account_id)
        .bind(calendar_id)
        .bind(series_id)
        .bind(before)
        .fetch_one(&self.pool)
        .await?;
        Ok(n as u32)
    }

    /// Forget reminders of events that started more than a week ago.
    pub async fn prune_reminders_shown(&self, now: DateTime<Utc>) -> Result<()> {
        sqlx::query("DELETE FROM reminders_shown WHERE start_at < ?")
            .bind(utc_text(now - chrono::Duration::days(7)))
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Cached events overlapping `[from, to)` (RFC 3339 UTC), every calendar,
    /// by start time.  A zero-length event counts when it starts inside.
    pub async fn events_between(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<CalendarEvent>> {
        let rows: Vec<EventRow> = sqlx::query_as(AssertSqlSafe(format!(
            "SELECT {EVENT_COLUMNS} FROM calendar_events
             WHERE start_at < ?2 AND (end_at > ?1 OR (end_at = start_at AND start_at >= ?1))
             ORDER BY start_at, end_at DESC, id"
        )))
        .bind(utc_text(from))
        .bind(utc_text(to))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(CalendarEvent::from).collect())
    }

    /// Events with every word in their title, place, organizer, attendees,
    /// preview or categories, nearest to now first; one occurrence (the
    /// nearest) per series.  No accounts: all of them.
    pub async fn search_events(&self, account_ids: &[String], words: &[String], limit: usize) -> Result<Vec<CalendarEvent>> {
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let mut filter = vec!["kind <> 'series_master'".to_string()];
        if !account_ids.is_empty() {
            filter.push(format!("account_id IN ({})", vec!["?"; account_ids.len()].join(",")));
        }
        let columns = ["title", "location", "organizer_name", "organizer_address", "attendees", "preview", "categories"];
        let any = columns.iter().map(|c| format!("COALESCE({c}, '') LIKE ? ESCAPE '\\'")).collect::<Vec<_>>().join(" OR ");
        for _ in words {
            filter.push(format!("({any})"));
        }
        let sql = format!(
            "SELECT {EVENT_COLUMNS} FROM calendar_events WHERE {}
             ORDER BY abs(julianday(start_at) - julianday('now')), start_at LIMIT ?",
            filter.join(" AND ")
        );
        let mut q = sqlx::query_as::<_, EventRow>(AssertSqlSafe(sql));
        for a in account_ids {
            q = q.bind(a);
        }
        for w in words {
            let like = format!("%{}%", w.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
            for _ in columns {
                q = q.bind(like.clone());
            }
        }
        let rows = q.bind((limit * 8).min(2000) as i64).fetch_all(&self.pool).await?;
        let mut series = HashSet::new();
        Ok(rows
            .into_iter()
            .map(CalendarEvent::from)
            .filter(|e| e.series_id.as_ref().is_none_or(|s| series.insert((e.account_id.clone(), s.clone()))))
            .take(limit)
            .collect())
    }

    pub async fn calendar_event(&self, id: i64) -> Result<Option<CalendarEvent>> {
        let row: Option<EventRow> = sqlx::query_as(AssertSqlSafe(format!("SELECT {EVENT_COLUMNS} FROM calendar_events WHERE id = ?")))
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(CalendarEvent::from))
    }
}
