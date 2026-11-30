//! Microsoft Graph mail provider (Outlook.com / Microsoft 365).
//!
//! Folders, delta sync, flags, bodies, moves, drafts and sending all go
//! through Graph v1.0, and so do calendars (`calendar.rs`).

mod calendar;
mod client;
mod model;
mod provider;
mod sync;

#[cfg(test)]
mod tests;

pub use calendar::GraphCalendar;
pub use provider::GraphProvider;
