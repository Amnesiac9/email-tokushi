//! System tray icon, and keeping Tokushi running in the background when its
//! window is closed (or minimized) to the tray.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::OnceLock;

use serde::Serialize;
use specta::Type;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::image::Image;
use tauri::{App, AppHandle, Manager, Window, WindowEvent};

use crate::AppState;

const MAIN_WINDOW: &str = "main";
const TRAY_ID: &str = "main";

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

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon(app.handle(), false)?)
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

/// The app icon, or with a dot for unread mail.
fn icon(app: &AppHandle, unread: bool) -> tauri::Result<Image<'static>> {
    let plain = match app.default_window_icon() {
        Some(icon) => icon.clone().to_owned(),
        None => Image::from_bytes(include_bytes!("../icons/32x32.png"))?.to_owned(),
    };
    if !unread {
        return Ok(plain);
    }
    static DOTTED: OnceLock<Image<'static>> = OnceLock::new();
    Ok(DOTTED.get_or_init(|| with_dot(&plain)).clone())
}

/// `icon` with a red dot in the top right corner, cut out from the icon so
/// it stands apart on any panel colour.
fn with_dot(icon: &Image<'_>) -> Image<'static> {
    let (w, h) = (icon.width() as usize, icon.height() as usize);
    let mut rgba = icon.rgba().to_vec();
    let size = w.min(h) as f32;
    let r = size * 0.21;
    let gap = size * 0.06;
    let (cx, cy) = (w as f32 - r - gap * 0.5, r + gap * 0.5);
    let dot = [0xE5, 0x48, 0x4D];
    for y in 0..h {
        for x in 0..w {
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            // Coverage with a one-pixel soft edge.
            let inside = (r - d + 0.5).clamp(0.0, 1.0);
            let cutout = (r + gap - d + 0.5).clamp(0.0, 1.0);
            if cutout == 0.0 {
                continue;
            }
            let px = &mut rgba[(y * w + x) * 4..][..4];
            let alpha = px[3] as f32 * (1.0 - cutout) + 255.0 * inside;
            for (c, dot_c) in px[..3].iter_mut().zip(dot) {
                *c = (*c as f32 * (1.0 - inside) + dot_c as f32 * inside).round() as u8;
            }
            px[3] = alpha.min(255.0).round() as u8;
        }
    }
    Image::new_owned(rgba, w as u32, h as u32)
}

/// Unread count last shown on the tray (`u32::MAX`: none yet).
static UNREAD: AtomicU32 = AtomicU32::new(u32::MAX);

pub fn set_unread(app: &AppHandle, count: u32) {
    let before = UNREAD.swap(count, Ordering::Relaxed);
    if before == count {
        return;
    }
    let Some(tray) = app.tray_by_id(TRAY_ID) else { return };
    // Linux trays write the icon to a file on every change: only when the
    // dot comes or goes.
    if (before > 0) != (count > 0) || before == u32::MAX {
        match icon(app, count > 0) {
            Ok(icon) => {
                if let Err(e) = tray.set_icon(Some(icon)) {
                    tracing::warn!(error = %e, "couldn't change the tray icon");
                }
            }
            Err(e) => tracing::warn!(error = %e, "couldn't load the tray icon"),
        }
    }
    let tooltip = match count {
        0 => "Tokushi".to_string(),
        1 => "Tokushi: 1 unread message".to_string(),
        n => format!("Tokushi: {n} unread messages"),
    };
    let _ = tray.set_tooltip(Some(tooltip));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unread_dot_is_cut_out_of_the_icon() {
        let icon = Image::from_bytes(include_bytes!("../icons/64x64.png")).unwrap();
        let dotted = with_dot(&icon);
        let px = |img: &Image<'_>, x: usize, y: usize| -> [u8; 4] {
            img.rgba()[(y * img.width() as usize + x) * 4..][..4].try_into().unwrap()
        };
        assert_eq!(px(&dotted, 50, 13), [0xE5, 0x48, 0x4D, 255], "dot centre");
        assert_eq!(px(&dotted, 50, 0)[3], 0, "gap around the dot");
        assert_eq!(px(&dotted, 10, 50), px(&icon, 10, 50), "rest of the icon untouched");
    }
}
