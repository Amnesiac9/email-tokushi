//! System tray icon, and keeping Tokushi running in the background when its
//! window is closed (or minimized) to the tray.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use specta::Type;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{App, AppHandle, Manager, Window, WindowEvent};

use crate::AppState;

const MAIN_WINDOW: &str = "main";

/// What closing and minimizing the main window do (from the settings; the
/// frontend sends them once loaded).
pub struct WindowBehavior {
    close_to_tray:    AtomicBool,
    minimize_to_tray: AtomicBool,
    /// The tray icon exists, so a hidden window can be brought back.
    tray:             AtomicBool,
}

impl Default for WindowBehavior {
    fn default() -> Self {
        Self {
            // On by default (the setting's default), until the settings load.
            close_to_tray:    AtomicBool::new(true),
            minimize_to_tray: AtomicBool::new(false),
            tray:             AtomicBool::new(false),
        }
    }
}

impl WindowBehavior {
    pub fn set(&self, close_to_tray: bool, minimize_to_tray: bool) {
        self.close_to_tray.store(close_to_tray, Ordering::Relaxed);
        self.minimize_to_tray.store(minimize_to_tray, Ordering::Relaxed);
    }

    fn hides_on(&self, setting: &AtomicBool) -> bool {
        self.tray.load(Ordering::Relaxed) && setting.load(Ordering::Relaxed)
    }
}

/// What this desktop supports, for the settings page.
#[derive(Debug, Clone, Serialize, Type)]
pub struct WindowSupport {
    /// The tray icon was created.
    pub tray:              bool,
    /// The app is told when its window is minimized.  GTK on Wayland never
    /// is, so minimizing to the tray can't work there.
    pub minimize_detected: bool,
}

pub fn support(app: &AppHandle) -> WindowSupport {
    let tray = app.try_state::<WindowBehavior>().is_some_and(|b| b.tray.load(Ordering::Relaxed));
    WindowSupport { tray, minimize_detected: minimize_detected() }
}

fn minimize_detected() -> bool {
    #[cfg(target_os = "linux")]
    {
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some()
            && std::env::var("GDK_BACKEND").map_or(true, |b| !b.trim_start().starts_with("x11"));
        !wayland
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

/// Bring the main window back (from the tray, or a second launch).
pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN_WINDOW) {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Create the tray icon.  Failing (e.g. no tray support) leaves the window
/// closing normally.
pub fn setup(app: &App) {
    match build(app) {
        Ok(()) => app.state::<WindowBehavior>().tray.store(true, Ordering::Relaxed),
        Err(e) => tracing::warn!(error = %e, "couldn't create the tray icon; closing the window will quit"),
    }
}

fn build(app: &App) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Show Tokushi", true, None::<&str>)?;
    let sync = MenuItem::with_id(app, "sync", "Check for new mail", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Tokushi", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &sync, &PredefinedMenuItem::separator(app)?, &quit])?;

    let icon = match app.default_window_icon() {
        Some(icon) => icon.clone(),
        None => tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png"))?,
    };
    TrayIconBuilder::with_id("main")
        .icon(icon)
        .tooltip("Tokushi")
        .menu(&menu)
        // Left click shows the window where the tray reports clicks
        // (Windows, macOS); on Linux every click opens the menu.
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => show_main(app),
            "sync" => sync_all(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

fn sync_all(app: &AppHandle) {
    let service = app.state::<AppState>().service.clone();
    tauri::async_runtime::spawn(async move {
        match service.accounts().await {
            Ok(accounts) => {
                for account in accounts {
                    service.sync_now(&account.id, None).await;
                }
            }
            Err(e) => tracing::warn!(error = %e.message, "couldn't list accounts to sync"),
        }
    });
}

/// Hide the main window instead of closing (or minimizing) it, per the settings.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != MAIN_WINDOW {
        return;
    }
    let Some(behavior) = window.try_state::<WindowBehavior>() else { return };
    match event {
        WindowEvent::CloseRequested { api, .. } if behavior.hides_on(&behavior.close_to_tray) => {
            api.prevent_close();
            let _ = window.hide();
        }
        // Minimizing is reported as a resize (where it's reported at all).
        WindowEvent::Resized(_)
            if behavior.hides_on(&behavior.minimize_to_tray) && window.is_minimized().unwrap_or(false) =>
        {
            let _ = window.hide();
        }
        _ => {}
    }
}
