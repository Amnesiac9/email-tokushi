//! Calendars: types, the provider contract, time zones and background sync.

mod provider;
pub mod sync;
mod types;
pub mod tz;

pub use provider::{CalendarProvider, CalendarSink, CalendarSyncRequest, SyncWindow, WINDOW_FUTURE_DAYS, WINDOW_PAST_DAYS};
pub use types::*;
