//! Remember the main window's size, position and whether it's maximized
//! (`.window-state.json` in the app's config folder), and restore them at
//! the next start.  Wayland doesn't let apps place windows: there only the
//! size comes back.

use tauri::plugin::TauriPlugin;
use tauri::{Manager, Window, WindowEvent, Wry};
use tauri_plugin_window_state::{AppHandleExt, StateFlags};

/// Not whether it's visible: quitting from the tray would start the next
/// run hidden.
const FLAGS: StateFlags = StateFlags::SIZE.union(StateFlags::POSITION).union(StateFlags::MAXIMIZED);

pub fn plugin() -> TauriPlugin<Wry> {
    tauri_plugin_window_state::Builder::new().with_state_flags(FLAGS).build()
}

/// Also write the state when the window closes (or hides in the tray) and
/// when it loses focus: the plugin only writes it when the app exits, which
/// a Linux logout or installing an update on Windows skips.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if !matches!(event, WindowEvent::CloseRequested { .. } | WindowEvent::Focused(false)) {
        return;
    }
    // Minimized, Windows reports the window as not maximized.
    if window.is_minimized().unwrap_or(false) {
        return;
    }
    if let Err(e) = window.app_handle().save_window_state(FLAGS) {
        tracing::warn!(error = %e, "couldn't save the window's size and position");
    }
}
