//! The contract every calendar backend (Microsoft Graph, CalDAV, Google, ...)
//! implements.

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveTime, Utc};

use super::types::{RemoteCalendar, RemoteEvent};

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

#[async_trait]
pub trait CalendarProvider: Send + Sync {
    async fn list_calendars(&self) -> Result<Vec<RemoteCalendar>>;

    /// Bring the cache of one calendar up to date for `req.window`; returns
    /// the cursor for the next sync.
    async fn sync_calendar(&self, req: CalendarSyncRequest<'_>, sink: &mut dyn CalendarSink) -> Result<serde_json::Value>;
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
