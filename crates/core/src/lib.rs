//! Tokushi mail core.
//!
//! Everything that is independent of the UI shell lives here: the domain
//! types exchanged with the frontend, the SQLite store, the sync engine, and
//! the traits a mail provider (IMAP, Microsoft Graph, ...) implements.  The
//! Tauri app (and any future HTTP server) is a thin adapter over
//! [`service::MailService`].

pub mod account;
pub mod calendar;
pub mod error;
pub mod events;
pub mod inline;
pub mod preview;
pub mod provider;
pub mod reconcile;
pub mod reply;
pub mod search;
pub mod secrets;
pub mod service;
pub mod store;
pub mod sync;
pub mod types;

pub use error::{ApiError, ErrorKind, MailError};
pub use service::MailService;
