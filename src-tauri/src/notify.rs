//! Desktop notifications for new mail and event reminders (Settings →
//! Notifications).  Clicking one brings the window back on that message,
//! or on the event's day in the calendar.

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Emitter, Manager};
use tokushi_core::calendar::ReminderNotice;
use tokushi_core::events::NewMessage;
use tokushi_core::service::NoticeContent;

use crate::{tray, AppState};

#[cfg(any(windows, test))]
pub(crate) mod away;

/// Event asking the frontend to show a message (a notification was clicked).
pub const OPEN_EVENT: &str = "app://open";

/// What a clicked notification shows: an account's folder, and the message
/// when the notification was about one; or, for a reminder, the calendar on
/// the day of `event_start`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct OpenRequest {
    pub account_id:  String,
    pub folder_id:   String,
    pub message_id:  Option<i64>,
    /// A reminder's event start (RFC 3339, or `YYYY-MM-DD` for an all-day
    /// event): show the calendar there.
    #[serde(default)]
    pub event_start: Option<String>,
}

/// Show reminders that came due (always, even with the window in front:
/// they're about now).
pub fn reminders(app: &AppHandle, reminders: Vec<ReminderNotice>) {
    let Some(first) = reminders.first() else { return };
    let notice = reminder_notice(&reminders, chrono::Utc::now());
    let request = OpenRequest {
        account_id:  first.account_id.clone(),
        folder_id:   String::new(),
        message_id:  None,
        // All-day events float: their date, not an instant.
        event_start: Some(if first.all_day { first.start.chars().take(10).collect() } else { first.start.clone() }),
    };
    show(app, notice, request);
}

/// "In 15 minutes", "Now", "Started 5 minutes ago", "Today" (all day).
fn when(r: &ReminderNotice, now: chrono::DateTime<chrono::Utc>) -> String {
    if r.all_day {
        let today = chrono::Local::now().date_naive();
        return match r.start.get(..10).and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()) {
            Some(d) if d == today => "Today".into(),
            Some(d) if d == today.succ_opt().unwrap_or(today) => "Tomorrow".into(),
            Some(d) => d.format("%A").to_string(),
            None => "All day".into(),
        };
    }
    let Ok(start) = chrono::DateTime::parse_from_rfc3339(&r.start) else { return String::new() };
    let minutes = ((start.to_utc() - now).num_seconds() as f64 / 60.0).round() as i64;
    let span = |m: i64| match m {
        1 => "1 minute".to_string(),
        m if m < 60 => format!("{m} minutes"),
        m if m % 60 == 0 && m / 60 == 1 => "1 hour".to_string(),
        m if m % 60 == 0 && m < 1440 => format!("{} hours", m / 60),
        m if m < 1440 => format!("{} h {} min", m / 60, m % 60),
        m if m / 1440 == 1 => "1 day".to_string(),
        m => format!("{} days", m / 1440),
    };
    match minutes {
        m if m > 0 => format!("In {}", span(m)),
        0 => "Now".into(),
        m => format!("Started {} ago", span(-m)),
    }
}

fn reminder_notice(reminders: &[ReminderNotice], now: chrono::DateTime<chrono::Utc>) -> Notice {
    let title = |r: &ReminderNotice| match one_line(&r.title) {
        t if t.is_empty() => "(No title)".to_string(),
        t => t,
    };
    match reminders {
        [r] => {
            let mut body = when(r, now);
            let location = one_line(&r.location);
            if !location.is_empty() {
                body = format!("{body} · {}", shorten(&location, PREVIEW_CHARS));
            } else if r.online_url.is_some() {
                body = format!("{body} · Online meeting");
            }
            Notice { title: title(r), body }
        }
        _ => Notice {
            title: format!("{} reminders", reminders.len()),
            body:  reminders.iter().map(|r| format!("{} ({})", title(r), when(r, now))).collect::<Vec<_>>().join("\n"),
        },
    }
}

/// Announce mail that just arrived, as the settings say, and tell the tray
/// (its dot for new mail).  Not while Tokushi's window has the focus: the
/// list already shows it.
pub fn new_mail(app: &AppHandle, account_id: String, folder_id: String, messages: Vec<NewMessage>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if messages.is_empty() || focused(&app) {
            return;
        }
        let Some(state) = app.try_state::<AppState>() else { return };
        let service = state.service.clone();
        match service.account_notifies(&account_id).await {
            Ok(true) => tray::mail_arrived(&app),
            Ok(false) => {}
            Err(e) => tracing::warn!(error = %e.message, "couldn't read the notification settings"),
        }
        let settings = match service.new_mail_notice(&account_id).await {
            Ok(Some(settings)) => settings,
            Ok(None) => return,
            Err(e) => {
                tracing::warn!(error = %e.message, "couldn't read the notification settings");
                return;
            }
        };
        #[cfg(windows)]
        if away::defer(settings.away, &account_id, &folder_id, &messages) {
            return;
        }
        let account = match service.accounts().await {
            Ok(accounts) => accounts.into_iter().find(|a| a.id == account_id).map(|a| a.email).unwrap_or_default(),
            Err(_) => String::new(),
        };
        let notice = Notice::new(settings.content, &account, &messages);
        // Several at once: clicking opens the newest.
        let message_id = newest(&messages).map(|m| m.id);
        show(&app, notice, OpenRequest { account_id, folder_id, message_id, event_start: None });
    });
}

/// The most recently received message (by date; the later id on a tie or
/// an unreadable date).
fn newest(messages: &[NewMessage]) -> Option<&NewMessage> {
    messages.iter().max_by_key(|m| received(m))
}

fn received(m: &NewMessage) -> (Option<chrono::DateTime<chrono::Utc>>, i64) {
    (chrono::DateTime::parse_from_rfc3339(&m.date).ok().map(|d| d.to_utc()), m.id)
}

fn focused(app: &AppHandle) -> bool {
    app.get_webview_window("main").and_then(|w| w.is_focused().ok()).unwrap_or(false)
}

/// Bring the window back and tell the frontend what to show.
fn open(app: &AppHandle, request: &OpenRequest) {
    tray::show_main(app);
    if let Err(e) = app.emit(OPEN_EVENT, request) {
        tracing::warn!(error = %e, "couldn't ask the window to open the message");
    }
}

/// A notification's text: `title`, and a `body` of one or two lines.
#[derive(Debug, PartialEq, Eq)]
struct Notice {
    title: String,
    body:  String,
}

/// Longest preview line shown.
const PREVIEW_CHARS: usize = 160;
/// Senders named in a notification about several messages.
const SENDERS_SHOWN: usize = 3;

impl Notice {
    fn new(content: NoticeContent, account: &str, messages: &[NewMessage]) -> Self {
        let n = messages.len();
        match (content, messages) {
            (NoticeContent::Full | NoticeContent::Subject, [m]) => {
                let subject = match one_line(&m.subject) {
                    s if s.is_empty() => "(no subject)".to_string(),
                    s => s,
                };
                let preview = one_line(&m.preview);
                let body = if content == NoticeContent::Full && !preview.is_empty() {
                    format!("{subject}\n{}", shorten(&preview, PREVIEW_CHARS))
                } else {
                    subject
                };
                Self { title: sender(m), body }
            }
            (NoticeContent::Count, _) | (_, []) | (_, [_, _, ..]) => {
                let title = if n == 1 { "New message".to_string() } else { format!("{n} new messages") };
                let mut body = account.to_string();
                if content != NoticeContent::Count {
                    let mut names: Vec<String> = Vec::new();
                    for m in messages {
                        let name = sender(m);
                        if !names.contains(&name) {
                            names.push(name);
                        }
                    }
                    let more = names.len().saturating_sub(SENDERS_SHOWN);
                    names.truncate(SENDERS_SHOWN);
                    let mut from = format!("From {}", names.join(", "));
                    if more > 0 {
                        from.push_str(&format!(" and {more} more"));
                    }
                    body = if body.is_empty() { from } else { format!("{body}\n{from}") };
                }
                Self { title, body }
            }
        }
    }
}

fn sender(m: &NewMessage) -> String {
    match one_line(&m.from_name) {
        name if name.is_empty() => one_line(&m.from_address),
        name => name,
    }
}

/// Whitespace (line breaks included) collapsed to single spaces.
fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max - 1).collect();
    format!("{}…", cut.trim_end())
}

#[cfg(target_os = "linux")]
fn show(app: &AppHandle, notice: Notice, request: OpenRequest) {
    linux::show(app, notice, request);
}

/// A Windows toast, under an app id whose registered name and icon Windows
/// shows on it.
#[cfg(windows)]
fn show(app: &AppHandle, notice: Notice, request: OpenRequest) {
    use tauri_winrt_notification::Toast;

    let (line1, line2) = notice.body.split_once('\n').unwrap_or((notice.body.as_str(), ""));
    let mut toast = Toast::new(windows_app_id(app)).title(&notice.title).text1(line1);
    if !line2.is_empty() {
        toast = toast.text2(line2);
    }
    let app = app.clone();
    let shown = toast
        .on_activated(move |_action| {
            open(&app, &request);
            Ok(())
        })
        .show();
    if let Err(e) = shown {
        tracing::warn!(error = %e, "couldn't show a notification");
    }
}

/// Installers register the bundle identifier on the Start menu shortcut.
/// Dev builds have no shortcut: they register theirs (`com.tokushi.mail.dev`,
/// see `context` in lib.rs) for the current user instead
/// (`HKCU\Software\Classes\AppUserModelId`), and fall back to PowerShell's
/// id if that fails.
#[cfg(windows)]
fn windows_app_id(app: &AppHandle) -> &'static str {
    use std::sync::OnceLock;
    use tauri_winrt_notification::Toast;

    static APP_ID: OnceLock<String> = OnceLock::new();
    APP_ID.get_or_init(|| {
        let id = app.config().identifier.clone();
        if !cfg!(debug_assertions) {
            return id;
        }
        let icon = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("icons").join("128x128.png");
        let registered = windows_registry::CURRENT_USER
            .create(format!(r"Software\Classes\AppUserModelId\{id}"))
            .and_then(|key| {
                key.set_string("DisplayName", &app.package_info().name)?;
                key.set_string("IconUri", icon.to_string_lossy())
            });
        match registered {
            Ok(()) => id,
            Err(e) => {
                tracing::warn!(error = %e, "couldn't register the app for notifications");
                Toast::POWERSHELL_APP_ID.to_string()
            }
        }
    })
}

#[cfg(not(any(target_os = "linux", windows)))]
fn show(_app: &AppHandle, _notice: Notice, _request: OpenRequest) {}

/// The desktop's notification service (`org.freedesktop.Notifications`),
/// over one D-Bus connection on one thread, which also hears which
/// notifications are clicked.
#[cfg(target_os = "linux")]
mod linux {
    use std::collections::HashMap;
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use dbus::arg::{PropMap, RefArg, Variant};
    use dbus::blocking::Connection;
    use dbus::message::MatchRule;
    use tauri::AppHandle;

    use super::{open, Notice, OpenRequest};

    const SERVICE: &str = "org.freedesktop.Notifications";
    const PATH: &str = "/org/freedesktop/Notifications";
    const CALL_TIMEOUT: Duration = Duration::from_secs(5);
    /// How often to look for clicks while notifications are on screen.
    const LISTEN_EVERY: Duration = Duration::from_millis(300);
    /// Desktops that keep notifications in a list may never say they closed;
    /// stop listening for clicks on them after this long.
    const FORGET_AFTER: Duration = Duration::from_secs(12 * 60 * 60);

    type Job = (Notice, OpenRequest);

    static QUEUE: OnceLock<Sender<Job>> = OnceLock::new();

    pub fn show(app: &AppHandle, notice: Notice, request: OpenRequest) {
        let queue = QUEUE.get_or_init(|| {
            let (tx, rx) = mpsc::channel();
            let app = app.clone();
            std::thread::Builder::new()
                .name("notifications".into())
                .spawn(move || {
                    if let Err(e) = run(&app, rx) {
                        tracing::warn!(error = %e, "desktop notifications unavailable");
                    }
                })
                .ok();
            tx
        });
        let _ = queue.send((notice, request));
    }

    fn run(app: &AppHandle, jobs: Receiver<Job>) -> Result<(), dbus::Error> {
        let conn = Connection::new_session()?;
        let proxy = conn.with_proxy(SERVICE, PATH, CALL_TIMEOUT);
        let (caps,): (Vec<String>,) = proxy.method_call(SERVICE, "GetCapabilities", ())?;
        let markup = caps.iter().any(|c| c == "body-markup");
        // Our own app's entry (the window's app id), for its icon and settings.
        let desktop_entry = if tauri::is_dev() { "tokushi" } else { "Tokushi" };
        let icon = if tauri::is_dev() { concat!(env!("CARGO_MANIFEST_DIR"), "/icons/128x128.png") } else { "tokushi" };

        // Notifications on screen (or in the desktop's list), by id.
        let shown: Arc<Mutex<HashMap<u32, (Instant, OpenRequest)>>> = Arc::default();
        {
            let shown = shown.clone();
            let app = app.clone();
            let rule = MatchRule::new_signal(SERVICE, "ActionInvoked");
            conn.add_match(rule, move |(id, action): (u32, String), _, _| {
                if action == "default" {
                    let request = shown.lock().unwrap().remove(&id);
                    if let Some((_, request)) = request {
                        open(&app, &request);
                    }
                }
                true
            })?;
        }
        {
            let shown = shown.clone();
            let rule = MatchRule::new_signal(SERVICE, "NotificationClosed");
            conn.add_match(rule, move |(id, _reason): (u32, u32), _, _| {
                shown.lock().unwrap().remove(&id);
                true
            })?;
        }

        loop {
            // Idle (nothing to click) until the next notification.
            let job = if shown.lock().unwrap().is_empty() {
                match jobs.recv() {
                    Ok(job) => Some(job),
                    Err(_) => return Ok(()),
                }
            } else {
                match jobs.recv_timeout(LISTEN_EVERY) {
                    Ok(job) => Some(job),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return Ok(()),
                }
            };
            if let Some((notice, request)) = job {
                let body = if markup { escape(&notice.body) } else { notice.body };
                let mut hints = PropMap::new();
                hints.insert("desktop-entry".into(), Variant(Box::new(desktop_entry.to_string()) as Box<dyn RefArg>));
                hints.insert("category".into(), Variant(Box::new("email.arrived".to_string()) as Box<dyn RefArg>));
                let call: Result<(u32,), _> = proxy.method_call(
                    SERVICE,
                    "Notify",
                    ("Tokushi", 0u32, icon, notice.title, body, vec!["default", "Open"], hints, -1i32),
                );
                match call {
                    Ok((id,)) => {
                        shown.lock().unwrap().insert(id, (Instant::now(), request));
                    }
                    Err(e) => tracing::warn!(error = %e, "couldn't show a notification"),
                }
            }
            // Every app's notification signals arrive; ours are matched by id.
            while conn.process(Duration::ZERO)? {}
            shown.lock().unwrap().retain(|_, (at, _)| at.elapsed() < FORGET_AFTER);
        }
    }

    /// Text for a body the server reads as markup.
    fn escape(s: &str) -> String {
        s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: i64, name: &str, address: &str, subject: &str, preview: &str) -> NewMessage {
        NewMessage {
            id,
            from_name: name.into(),
            from_address: address.into(),
            subject: subject.into(),
            preview: preview.into(),
            date: "2026-11-30T10:00:00Z".into(),
        }
    }

    #[test]
    fn several_new_messages_open_the_newest() {
        let at = |id: i64, date: &str| NewMessage { date: date.into(), ..msg(id, "A", "a@x.y", "s", "") };
        let batch = [at(7, "2026-11-30T09:00:00Z"), at(5, "2026-11-30T10:30:00+01:00"), at(6, "2026-11-30T09:45:00Z")];
        assert_eq!(newest(&batch).map(|m| m.id), Some(6), "09:45 UTC is after 10:30 +01:00 (09:30 UTC)");
        assert_eq!(newest(&[at(3, "x"), at(4, "x")]).map(|m| m.id), Some(4), "unreadable dates: the later id");
        assert_eq!(newest(&[at(1, "2026-11-30T09:00:00Z")]).map(|m| m.id), Some(1));
        assert!(newest(&[]).is_none());
    }

    fn notice(title: &str, body: &str) -> Notice {
        Notice { title: title.into(), body: body.into() }
    }

    fn reminder(title: &str, start: &str, location: &str) -> ReminderNotice {
        ReminderNotice {
            event_id:   1,
            account_id: "a".into(),
            title:      title.into(),
            start:      start.into(),
            end:        start.into(),
            all_day:    false,
            location:   location.into(),
            online_url: None,
        }
    }

    #[test]
    fn reminders_say_when() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-01T09:45:00Z").unwrap().to_utc();
        let one = [reminder("Standup", "2026-12-01T10:00:00Z", "Room 4")];
        assert_eq!(reminder_notice(&one, now), notice("Standup", "In 15 minutes · Room 4"));
        let late = [reminder(" ", "2026-12-01T09:40:00Z", "")];
        assert_eq!(reminder_notice(&late, now), notice("(No title)", "Started 5 minutes ago"));
        let hour = [reminder("Review", "2026-12-01T10:45:00Z", "")];
        assert_eq!(reminder_notice(&hour, now), notice("Review", "In 1 hour"));
        let two = [reminder("A", "2026-12-01T09:45:00Z", ""), reminder("B", "2026-12-01T11:15:00Z", "")];
        assert_eq!(reminder_notice(&two, now), notice("2 reminders", "A (Now)\nB (In 1 h 30 min)"));
    }

    #[test]
    fn one_message() {
        let m = [msg(1, "Ann Lee", "ann@x.y", "Lunch?", "Are you free\non Friday?")];
        assert_eq!(Notice::new(NoticeContent::Full, "me@x.y", &m), notice("Ann Lee", "Lunch?\nAre you free on Friday?"));
        assert_eq!(Notice::new(NoticeContent::Subject, "me@x.y", &m), notice("Ann Lee", "Lunch?"));
        assert_eq!(Notice::new(NoticeContent::Count, "me@x.y", &m), notice("New message", "me@x.y"));

        let bare = [msg(1, " ", "ann@x.y", "", "")];
        assert_eq!(Notice::new(NoticeContent::Full, "me@x.y", &bare), notice("ann@x.y", "(no subject)"));
    }

    #[test]
    fn several_messages() {
        let m = [
            msg(1, "Ann", "a@x.y", "1", ""),
            msg(2, "Bo", "b@x.y", "2", ""),
            msg(3, "Ann", "a@x.y", "3", ""),
            msg(4, "Cy", "c@x.y", "4", ""),
            msg(5, "Di", "d@x.y", "5", ""),
            msg(6, "Ed", "e@x.y", "6", ""),
        ];
        assert_eq!(
            Notice::new(NoticeContent::Full, "me@x.y", &m),
            notice("6 new messages", "me@x.y\nFrom Ann, Bo, Cy and 2 more")
        );
        assert_eq!(Notice::new(NoticeContent::Count, "me@x.y", &m[..2]), notice("2 new messages", "me@x.y"));
    }

    #[test]
    fn long_previews_are_shortened() {
        let long = "word ".repeat(100);
        let m = [msg(1, "Ann", "a@x.y", "Hi", &long)];
        let body = Notice::new(NoticeContent::Full, "", &m).body;
        let preview = body.lines().nth(1).unwrap();
        assert!(preview.chars().count() <= PREVIEW_CHARS && preview.ends_with('…'), "{preview}");
    }
}
