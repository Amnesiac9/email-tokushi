//! Forwards core events to the webview on one channel.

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
    }
}
