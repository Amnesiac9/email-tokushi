//! Calendars: types, the provider contract, time zones and background sync.

pub mod ical;
pub mod meeting_text;
mod provider;
pub mod reminders;
#[cfg(test)]
mod service_tests;
pub mod sync;
mod types;
pub mod tz;

pub use provider::{CalendarProvider, CalendarSink, CalendarSyncRequest, SyncWindow, WINDOW_FUTURE_DAYS, WINDOW_PAST_DAYS};
pub use types::*;
