//! CalDAV calendars (Zoho, and other IMAP accounts' servers): discovery,
//! sync with series expanded locally, editing, and meetings by email.

mod dav;
mod discover;
mod expand;
mod xml;
mod provider;

pub use provider::CalDavCalendar;
