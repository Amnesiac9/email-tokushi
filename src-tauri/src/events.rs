//! Forwards core events to the webview on one channel (and new mail and
//! reminders to the desktop's notifications).

use tauri::{AppHandle, Emitter};
use tokushi_core::events::{CoreEvent, EventSink};

/// Event name the frontend listens on (see `src/lib/api`).
pub const CORE_EVENT: &str = "core://event";

pub struct TauriEvents(pub AppHandle);

impl EventSink for TauriEvents {
    fn emit(&self, event: CoreEvent) {
        if let Err(e) = self.0.emit(CORE_EVENT, &event) {
            tracing::warn!(error = %e, "failed to emit event");
        }
        match event {
            CoreEvent::NewMail { account_id, folder_id, messages } => {
                crate::notify::new_mail(&self.0, account_id, folder_id, messages);
            }
            CoreEvent::Reminders { reminders } => crate::notify::reminders(&self.0, reminders),
            _ => {}
        }
    }
}
