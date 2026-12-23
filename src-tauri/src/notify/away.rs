//! Windows mail alerts while locked, idle or catching up after sleep.
//! Keep only local row IDs until the user returns.

use std::collections::HashMap;

use tokushi_core::events::NewMessage;
use tokushi_core::service::{AwayNotifications, NoticeContent};

use super::{received, Notice, OpenRequest};

#[cfg(windows)]
pub(crate) use desktop::{defer, seen, start};

const IDLE_MS: u64 = 5 * 60 * 1000;
const CATCH_UP_MS: u64 = 10_000;

type Pending = HashMap<(String, String), Vec<i64>>;

#[derive(Default)]
struct Session {
    last_check: Option<u64>,
    away: bool,
    quiet_until: u64,
    pending: Pending,
}

impl Session {
    /// Ticks include sleep. A long gap means we may have slept through
    /// both the lock and unlock, with several accounts now syncing at once.
    fn observe(&mut self, now: u64, away: bool) {
        let gap = self.last_check.replace(now).is_some_and(|last| now.saturating_sub(last) >= IDLE_MS);
        if !away && (self.away || gap) {
            self.quiet_until = now + CATCH_UP_MS;
        }
        self.away = away;
    }

    fn quiet(&self, now: u64) -> bool {
        self.away || now < self.quiet_until
    }

    fn defer(&mut self, now: u64, mode: AwayNotifications, account: &str, folder: &str, mail: &[NewMessage]) -> bool {
        // A batch arriving just before the timer drains the queue joins it.
        if mode == AwayNotifications::Usual || (!self.quiet(now) && self.pending.is_empty()) {
            return false;
        }
        if mode == AwayNotifications::Summary {
            self.pending.entry((account.into(), folder.into())).or_default().extend(mail.iter().map(|m| m.id));
        }
        true
    }

    fn take_due(&mut self, now: u64) -> Option<Pending> {
        (!self.quiet(now) && !self.pending.is_empty()).then(|| std::mem::take(&mut self.pending))
    }
}

struct Inbox {
    account_id: String,
    folder_id: String,
    email: String,
    messages: Vec<NewMessage>,
}

fn summary(content: NoticeContent, inboxes: Vec<Inbox>) -> Option<(Notice, OpenRequest)> {
    let label = match inboxes.as_slice() {
        [inbox] => inbox.email.clone(),
        _ => format!("Across {} accounts", inboxes.len()),
    };
    let (inbox, newest) =
        inboxes.iter().flat_map(|i| i.messages.iter().map(move |m| (i, m))).max_by_key(|(_, m)| received(m))?;
    let request = OpenRequest {
        account_id: inbox.account_id.clone(),
        folder_id: inbox.folder_id.clone(),
        message_id: Some(newest.id),
        event_start: None,
    };
    let messages: Vec<_> = inboxes.into_iter().flat_map(|i| i.messages).collect();
    Some((Notice::new(content, &label, &messages), request))
}

#[cfg(windows)]
mod desktop {
    use std::sync::{LazyLock, Mutex};
    use std::time::Duration;

    use tauri::{AppHandle, Manager};
    use windows_sys::Win32::System::SystemInformation::GetTickCount64;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows_sys::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_NOT_PRESENT};

    use super::super::{focused, show, AppState};
    use super::*;

    static SESSION: LazyLock<Mutex<Session>> = LazyLock::new(Mutex::default);

    fn presence() -> (u64, bool) {
        let mut state = 0;
        let mut input = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        // SAFETY: both output pointers refer to writable locals of the required size.
        // The last-input timestamp is the low 32 bits of the Windows tick count.
        let (locked, idle, now) = unsafe {
            let locked = SHQueryUserNotificationState(&mut state) == 0 && state == QUNS_NOT_PRESENT;
            let known = GetLastInputInfo(&mut input) != 0;
            let now = GetTickCount64();
            let idle = known && (now as u32).wrapping_sub(input.dwTime) >= IDLE_MS as u32;
            (locked, idle, now)
        };
        (now, locked || idle)
    }

    pub(crate) fn defer(mode: AwayNotifications, account: &str, folder: &str, mail: &[NewMessage]) -> bool {
        let (now, away) = presence();
        let mut session = SESSION.lock().unwrap();
        session.observe(now, away);
        session.defer(now, mode, account, folder, mail)
    }

    pub(crate) fn seen() {
        SESSION.lock().unwrap().pending.clear();
    }

    pub(crate) fn start(app: &AppHandle) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                let due = {
                    let (now, away) = presence();
                    let mut session = SESSION.lock().unwrap();
                    session.observe(now, away);
                    session.take_due(now)
                };
                if let Some(pending) = due {
                    if let Err(e) = announce(&app, pending).await {
                        tracing::warn!(error = %e, "couldn't prepare the new mail summary");
                    }
                }
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        });
    }

    async fn announce(app: &AppHandle, pending: Pending) -> anyhow::Result<()> {
        if focused(app) {
            return Ok(());
        }
        let service = app.state::<AppState>().service.clone();
        let accounts = service.accounts().await?;
        let mut inboxes = Vec::new();
        let mut content = NoticeContent::Count;
        for ((account_id, folder_id), ids) in pending {
            let Some(account) = accounts.iter().find(|a| a.id == account_id && a.use_mail) else { continue };
            let Some(settings) = service.new_mail_notice(&account_id).await? else { continue };
            if settings.away != AwayNotifications::Summary {
                continue;
            }
            let messages = service.store().unread_arrivals(&account_id, &folder_id, &ids).await?;
            if !messages.is_empty() {
                content = settings.content;
                inboxes.push(Inbox { account_id, folder_id, email: account.email.clone(), messages });
            }
        }
        if let Some((notice, request)) = summary(content, inboxes) {
            if !focused(app) {
                show(app, notice, request);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AwayNotifications::{Skip, Summary, Usual};

    fn message(id: i64) -> NewMessage {
        NewMessage {
            id,
            from_name: "Sender".into(),
            from_address: "sender@example.com".into(),
            subject: "Subject".into(),
            preview: "Preview".into(),
            date: "2026-12-22T12:00:00Z".into(),
        }
    }

    #[test]
    fn separate_batches_and_accounts_wait_for_one_return() {
        let mut session = Session::default();
        session.observe(0, false);
        assert!(!session.defer(0, Summary, "a", "Inbox", &[message(1)]));
        session.observe(1000, true);
        assert!(session.defer(1000, Summary, "a", "Inbox", &[message(2)]));
        session.observe(60_000, true);
        assert!(session.defer(60_000, Summary, "a", "Inbox", &[message(3)]));
        assert!(session.take_due(60_000).is_none());
        session.observe(65_000, false);
        assert!(session.defer(65_000, Summary, "b", "Inbox", &[message(4)]));
        assert!(session.take_due(65_000).is_none());
        assert!(session.take_due(70_000).is_none());
        let due = session.take_due(75_000).unwrap();
        assert_eq!(due[&("a".into(), "Inbox".into())], [2, 3]);
        assert_eq!(due[&("b".into(), "Inbox".into())], [4]);
        assert!(session.take_due(75_000).is_none());
        assert!(!session.defer(75_000, Summary, "a", "Inbox", &[message(5)]));
    }

    #[test]
    fn sleep_without_a_lock_event_and_opt_outs() {
        let mut session = Session::default();
        session.observe(0, false);
        session.observe(IDLE_MS, false);
        assert!(session.defer(IDLE_MS, Skip, "a", "Inbox", &[message(1)]));
        assert!(!session.defer(IDLE_MS, Usual, "a", "Inbox", &[message(2)]));
        assert!(session.pending.is_empty());
        assert!(session.defer(IDLE_MS, Summary, "a", "Inbox", &[message(3)]));
        assert!(session.take_due(IDLE_MS + CATCH_UP_MS).is_some());
        assert!(!session.defer(IDLE_MS + CATCH_UP_MS, Skip, "a", "Inbox", &[message(4)]));
    }

    #[test]
    fn one_private_summary_opens_the_newest_across_accounts() {
        let inbox = |id: &str, m| Inbox {
            account_id: id.into(),
            folder_id: format!("Inbox-{id}"),
            email: format!("{id}@example.com"),
            messages: vec![m],
        };
        let latest = NewMessage { date: "2026-12-22T15:00:00+02:00".into(), ..message(1) };
        let inboxes = vec![inbox("a", latest), inbox("b", message(2))];
        let (notice, open) = summary(NoticeContent::Count, inboxes).unwrap();
        assert_eq!(notice.title, "2 new messages");
        assert_eq!(notice.body, "Across 2 accounts");
        assert_eq!(open.account_id, "a");
        assert_eq!(open.folder_id, "Inbox-a");
        assert_eq!(open.message_id, Some(1));
        assert!(summary(NoticeContent::Full, Vec::new()).is_none());
    }
}
