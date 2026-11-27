//! Microsoft Graph mail provider (Outlook.com / Microsoft 365).
//!
//! Folders, delta sync, flags, bodies, moves, drafts and sending all go
//! through Graph v1.0.  Pinning has no Graph equivalent and stays local.

mod client;
mod model;
mod provider;
mod sync;

#[cfg(test)]
mod tests;

pub use provider::GraphProvider;
