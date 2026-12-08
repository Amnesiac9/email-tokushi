//! The contract every calendar backend (Microsoft Graph, CalDAV, Google, ...)
//! implements.

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveTime, Utc};

use super::types::{EventInput, EventPerson, FreeBusy, Recurrence, RemoteCalendar, RemoteEvent, RemoteSeries, RsvpInput};

/// Days before today that are kept in the cache.
pub const WINDOW_PAST_DAYS: i64 = 90;
/// Days after today that are kept in the cache (about 18 months).
pub const WINDOW_FUTURE_DAYS: i64 = 550;

/// The time range whose events are cached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncWindow {
    pub start: DateTime<Utc>,
    /// Exclusive.
    pub end:   DateTime<Utc>,
}

impl SyncWindow {
    /// The window around `now`, from and to midnight UTC (so it moves once a day).
    pub fn around(now: DateTime<Utc>) -> Self {
        let today = now.date_naive().and_time(NaiveTime::MIN).and_utc();
        Self { start: today - Duration::days(WINDOW_PAST_DAYS), end: today + Duration::days(WINDOW_FUTURE_DAYS) }
    }
}

pub struct CalendarSyncRequest<'a> {
    pub calendar_id: &'a str,
    /// Opaque provider state from the previous successful sync of this calendar.
    pub cursor:      Option<serde_json::Value>,
    pub window:      SyncWindow,
}

/// Receives sync results (implemented over the store).
#[async_trait]
pub trait CalendarSink: Send {
    /// Add or update events.  Events whose `change_key` matches the cached
    /// copy are skipped.
    async fn upsert(&mut self, events: Vec<RemoteEvent>) -> Result<()>;
    /// Events deleted on the server (by remote id).
    async fn remove(&mut self, remote_ids: Vec<String>) -> Result<()>;
    /// After listing the whole window: remove the cached events the listing
    /// didn't include (deleted, or now outside the window).
    async fn remove_unseen(&mut self) -> Result<()>;
}

fn read_only() -> anyhow::Error {
    anyhow::anyhow!(crate::MailError::Invalid("This account's calendars can't be changed in Tokushi yet".into()))
}

#[async_trait]
pub trait CalendarProvider: Send + Sync {
    async fn list_calendars(&self) -> Result<Vec<RemoteCalendar>>;

    /// Bring the cache of one calendar up to date for `req.window`; returns
    /// the cursor for the next sync.
    async fn sync_calendar(&self, req: CalendarSyncRequest<'_>, sink: &mut dyn CalendarSink) -> Result<serde_json::Value>;

    /// An event's description (HTML).
    async fn event_body(&self, _calendar_id: &str, _remote_id: &str) -> Result<String> {
        Ok(String::new())
    }

    /// The series an occurrence (or series master) belongs to.
    async fn series(&self, _calendar_id: &str, _series_id: &str) -> Result<RemoteSeries> {
        Err(read_only())
    }

    /// Create an event (a series when it has a recurrence); returns it as
    /// the server has it (a series: its master).
    async fn create_event(&self, _calendar_id: &str, _event: &EventInput) -> Result<RemoteEvent> {
        Err(read_only())
    }

    /// Change an event, one occurrence, or (by the series id) a series.
    /// `recurrence` applies to series only.  Returns the event as changed.
    async fn update_event(&self, _calendar_id: &str, _remote_id: &str, _event: &EventInput) -> Result<RemoteEvent> {
        Err(read_only())
    }

    /// Delete an event, one occurrence, or (by the series id) a series.
    /// A meeting you organise is cancelled for its attendees.
    async fn delete_event(&self, _calendar_id: &str, _remote_id: &str) -> Result<()> {
        Err(read_only())
    }

    /// Change only what an attendee may: reminder, show as and categories
    /// (a meeting you were invited to).
    async fn update_personal(&self, _calendar_id: &str, _remote_id: &str, _event: &EventInput) -> Result<RemoteEvent> {
        Err(read_only())
    }

    /// Give a series a new pattern (to end it early).  `first_date` is the
    /// series' first date in `time_zone` (IANA).
    async fn set_recurrence(
        &self,
        _calendar_id: &str,
        _series_id: &str,
        _recurrence: &Recurrence,
        _first_date: chrono::NaiveDate,
        _time_zone: Option<&str>,
    ) -> Result<()> {
        Err(read_only())
    }

    /// Answer an invitation (an occurrence, or by the series id a series).
    async fn respond(&self, _calendar_id: &str, _remote_id: &str, _rsvp: &RsvpInput) -> Result<()> {
        Err(read_only())
    }

    /// Whether invitations that came by email can be answered here
    /// ([`Self::add_invitation`]); otherwise they're offered as events to add.
    fn answers_by_email(&self) -> bool {
        false
    }

    /// Put an invitation that came by email (its iCalendar) into a calendar
    /// with your answer, and tell the organizer.  A declined one isn't kept.
    async fn add_invitation(&self, _calendar_id: &str, _ics: &str, _rsvp: &RsvpInput) -> Result<()> {
        Err(read_only())
    }

    /// An attendee's answer that came by email (its iCalendar): record it
    /// on your meeting.  Returns whether anything changed.  Servers that
    /// handle answers themselves need nothing.
    async fn apply_reply(&self, _calendar_id: &str, _ics: &str) -> Result<bool> {
        Ok(false)
    }

    /// Cancel a meeting you organise, with a note to the attendees.
    async fn cancel_event(&self, calendar_id: &str, remote_id: &str, _comment: &str) -> Result<()> {
        self.delete_event(calendar_id, remote_id).await
    }

    /// Busy times of these people in `[start, end)`.
    async fn free_busy(&self, _addresses: &[String], _start: DateTime<Utc>, _end: DateTime<Utc>) -> Result<Vec<FreeBusy>> {
        Ok(Vec::new())
    }

    /// People the server knows (colleagues, contacts) matching `query`.
    async fn search_people(&self, _query: &str) -> Result<Vec<EventPerson>> {
        Ok(Vec::new())
    }

    /// Tell the server a reminder was snoozed until `until` / dismissed (so
    /// other devices agree).  Best effort.
    async fn snooze_reminder(&self, _calendar_id: &str, _remote_id: &str, _until: DateTime<Utc>) -> Result<()> {
        Ok(())
    }

    async fn dismiss_reminder(&self, _calendar_id: &str, _remote_id: &str) -> Result<()> {
        Ok(())
    }

    async fn create_calendar(&self, _name: &str) -> Result<RemoteCalendar> {
        Err(read_only())
    }

    async fn rename_calendar(&self, _calendar_id: &str, _name: &str) -> Result<()> {
        Err(read_only())
    }

    async fn delete_calendar(&self, _calendar_id: &str) -> Result<()> {
        Err(read_only())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_starts_and_ends_at_midnight() {
        let now = DateTime::parse_from_rfc3339("2026-11-29T15:30:00Z").unwrap().to_utc();
        let w = SyncWindow::around(now);
        assert_eq!(w.start.to_rfc3339(), "2026-08-31T00:00:00+00:00");
        assert_eq!((w.end - w.start).num_days(), WINDOW_PAST_DAYS + WINDOW_FUTURE_DAYS);
    }
}
