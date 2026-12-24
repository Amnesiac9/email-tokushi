//! System tray icon, and keeping Tokushi running in the background when its
//! window is closed (or minimized) to the tray.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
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
    /// The desktop reports when the user is away.
    pub away_detection:    bool,
}

pub fn support(app: &AppHandle) -> WindowSupport {
    let tray = app.try_state::<WindowBehavior>().is_some_and(|b| b.tray.load(Ordering::Relaxed));
    WindowSupport { tray, minimize_detected: minimize_detected(), away_detection: cfg!(windows) }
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

/// When the tray icon has a dot (Settings → Notifications).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum TrayDot {
    /// Never.
    Off,
    /// Mail arrived since the window was last in front, and some is unread.
    New,
    /// Whenever there's unread mail.
    Unread,
}

/// What decides the dot and the tooltip, and what they show now.
struct Badge {
    dot_when: TrayDot,
    /// Unread Inbox mail in the accounts that notify.
    unread:   u32,
    /// Mail arrived in such an account while the window wasn't in front,
    /// and the window hasn't been in front since.
    arrived:  bool,
    dotted:   bool,
    /// The count in the tooltip (`None`: not set yet).
    tooltip:  Option<u32>,
}

impl Badge {
    const fn new() -> Self {
        Self { dot_when: TrayDot::New, unread: 0, arrived: false, dotted: false, tooltip: None }
    }

    fn set_unread(&mut self, count: u32, dot_when: TrayDot) {
        // All read (elsewhere, say): nothing new to look at either.
        if count == 0 && self.unread > 0 {
            self.arrived = false;
        }
        self.unread = count;
        self.dot_when = dot_when;
    }

    fn dot(&self) -> bool {
        match self.dot_when {
            TrayDot::Off => false,
            TrayDot::New => self.arrived && self.unread > 0,
            TrayDot::Unread => self.unread > 0,
        }
    }
}

/// Only touched on the main thread, where the tray is changed (so changes
/// apply in order, and a lock held there never waits on the tray).
static BADGE: Mutex<Badge> = Mutex::new(Badge::new());

/// The unread count and setting, from the frontend.
pub fn set_unread(app: &AppHandle, count: u32, dot_when: TrayDot) {
    update(app, move |badge| badge.set_unread(count, dot_when));
}

/// Mail arrived in an account that notifies, while the window wasn't in front.
pub fn mail_arrived(app: &AppHandle) {
    update(app, |badge| badge.arrived = true);
}

/// The window came to the front.
fn seen(app: &AppHandle) {
    #[cfg(windows)]
    crate::notify::away::seen();
    update(app, |badge| badge.arrived = false);
}

fn update(app: &AppHandle, change: impl FnOnce(&mut Badge) + Send + 'static) {
    let handle = app.clone();
    let queued = app.run_on_main_thread(move || {
        let mut badge = BADGE.lock().unwrap_or_else(|e| e.into_inner());
        change(&mut badge);
        let Some(tray) = handle.tray_by_id(TRAY_ID) else { return };
        // Linux trays write the icon to a file on every change: only when
        // the dot comes or goes.
        let dot = badge.dot();
        if dot != badge.dotted {
            match icon(&handle, dot).and_then(|icon| tray.set_icon(Some(icon))) {
                Ok(()) => badge.dotted = dot,
                Err(e) => tracing::warn!(error = %e, "couldn't change the tray icon"),
            }
        }
        let count = if badge.dot_when == TrayDot::Off { 0 } else { badge.unread };
        if badge.tooltip != Some(count) {
            let tooltip = match count {
                0 => "Tokushi".to_string(),
                1 => "Tokushi: 1 unread message".to_string(),
                n => format!("Tokushi: {n} unread messages"),
            };
            let _ = tray.set_tooltip(Some(tooltip));
            badge.tooltip = Some(count);
        }
    });
    if let Err(e) = queued {
        tracing::warn!(error = %e, "couldn't update the tray icon");
    }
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

/// Hide the main window instead of closing (or minimizing) it, per the
/// settings; clear the tray's dot for new mail when it comes to the front.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != MAIN_WINDOW {
        return;
    }
    let Some(behavior) = window.try_state::<WindowBehavior>() else { return };
    match event {
        WindowEvent::Focused(true) => seen(window.app_handle()),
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

    #[test]
    fn dot_for_new_mail() {
        let mut badge = Badge::new();
        badge.set_unread(3, TrayDot::New);
        assert!(!badge.dot(), "old unread mail");
        badge.arrived = true;
        assert!(badge.dot());
        badge.arrived = false; // the window came to the front
        assert!(!badge.dot());

        badge.arrived = true;
        badge.set_unread(0, TrayDot::New);
        badge.set_unread(1, TrayDot::New);
        assert!(!badge.dot(), "all read since it arrived, then something else unread");

        // Arrived before the unread count caught up.
        badge.set_unread(0, TrayDot::New);
        badge.arrived = true;
        badge.set_unread(0, TrayDot::New);
        badge.set_unread(1, TrayDot::New);
        assert!(badge.dot());
    }

    #[test]
    fn dot_for_any_unread_mail_or_none() {
        let mut badge = Badge::new();
        badge.set_unread(2, TrayDot::Unread);
        assert!(badge.dot());
        badge.arrived = true;
        badge.set_unread(2, TrayDot::Off);
        assert!(!badge.dot());
    }
}
