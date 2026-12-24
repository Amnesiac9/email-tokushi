//! [`MailService`]: the API the UI shell calls.  Every frontend command maps
//! to one method here.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tokio::sync::RwLock;

use crate::account::{Account, AccountOptions, AuthKind, ProviderKind, SyncLookback, SyncMode, SyncSettings};
use crate::calendar::sync::{sync_calendar_into_store, CalendarManager};
use crate::calendar::{
    ical, meeting_text, BusySlot, Calendar, CalendarEvent, CalendarProvider, CalendarStatus, EditScope, EventDetails,
    EventInput, EventKind, EventPerson, FreeBusy, ImportResult, InviteKind, InviteSource, Invitee, MeetingInvite,
    ResponseStatus, RsvpInput, ShowAs, SyncWindow,
};
use crate::error::{mail_error_kind, ApiError, ApiResult, ErrorKind};
use crate::events::{CoreEvent, EventSink};
use crate::provider::{
    format_addresses, parse_addresses, FileAttachment, FlagChange, JobProgress, MailProvider, MessageRef, OutgoingMessage,
};
use crate::secrets::{password_key, tokens_key, SecretStore};
use crate::store::{CachedMessage, Store};
use crate::sync::{SyncManager, Trigger};
use crate::types::{
    DeletedMessage, Draft, DraftAttachment, DraftInput, Folder, FolderIdChange, FolderRef, MessageAttachment, MessageBody,
    MessageQuery, MessageSummary, MessageTags, NewPasswordAccount, PersonResult, ReportKind, SearchRequest, SearchResults,
    SyncStatus, TagDefinition, TrashedDraft,
};

/// How long mail loaded from beyond the sync window stays cached.
const KEEP_OLDER: chrono::Duration = chrono::Duration::days(1);
/// At most this much of an email goes into an event made from it.
const MAX_EVENT_TEXT: usize = 20_000;
/// Calendar files larger than this aren't imported.
const MAX_CALENDAR_FILE: usize = 10 * 1024 * 1024;

/// Builds the provider for an account (lives in the shell, which knows the
/// concrete provider crates and credential sources).
pub trait ProviderFactory: Send + Sync {
    fn create(&self, account: &Account) -> anyhow::Result<Arc<dyn MailProvider>>;

    /// The account's calendars: by default whatever its mail provider serves.
    fn calendar(&self, _account: &Account, mail: &Arc<dyn MailProvider>) -> Option<Arc<dyn CalendarProvider>> {
        mail.calendar()
    }
}

pub struct MailService {
    store:     Store,
    events:    Arc<dyn EventSink>,
    secrets:   Arc<dyn SecretStore>,
    factory:   Arc<dyn ProviderFactory>,
    providers: RwLock<HashMap<String, Arc<dyn MailProvider>>>,
    sync:      SyncManager,
    calendar_sync: CalendarManager,
    /// Each account's calendar provider (accounts with calendars only).
    calendar_providers: RwLock<HashMap<String, Arc<dyn CalendarProvider>>>,
    /// Serialises server draft uploads, so quick successive saves of one
    /// draft update a single server copy instead of creating several.
    draft_uploads: Arc<tokio::sync::Mutex<()>>,
    /// Folders being marked read on the server.
    read_jobs: ReadJobs,
    /// Messages found cut off mid-send at startup (failed), for the UI.
    outbox_notices: std::sync::Mutex<Vec<crate::types::OutboxItem>>,
}

/// (account, folder) → its Mark all as read job.
type ReadJobs = Arc<std::sync::Mutex<HashMap<(String, String), Arc<ReadJob>>>>;

/// Mark all as read running on the server: reports progress as events (a
/// few a second at most) and carries the user's Stop.
struct ReadJob {
    events:     Arc<dyn EventSink>,
    account_id: String,
    folder_id:  String,
    stop:       AtomicBool,
    /// Last `(done, total)` reported, and when an event last went out.
    state:      std::sync::Mutex<(u32, u32, Option<std::time::Instant>)>,
}

impl ReadJob {
    const EVENT_EVERY: std::time::Duration = std::time::Duration::from_millis(250);

    fn new(events: Arc<dyn EventSink>, account_id: &str, folder_id: &str) -> Self {
        Self {
            events,
            account_id: account_id.to_string(),
            folder_id: folder_id.to_string(),
            stop: AtomicBool::new(false),
            state: Default::default(),
        }
    }

    fn emit(&self, done: u32, total: u32, finished: bool, error: Option<String>) {
        self.events.emit(CoreEvent::MarkReadProgress {
            account_id: self.account_id.clone(),
            folder_id: self.folder_id.clone(),
            done,
            total,
            finished,
            stopped: finished && self.stopped(),
            error,
        });
    }

    fn finish(&self, error: Option<String>) {
        let (done, total, _) = *self.state.lock().unwrap();
        self.emit(done, total, true, error);
    }
}

impl JobProgress for ReadJob {
    fn report(&self, done: u32, total: u32) {
        let mut state = self.state.lock().unwrap();
        let due = state.2.is_none_or(|at| at.elapsed() >= Self::EVENT_EVERY);
        *state = (done, total, if due { Some(std::time::Instant::now()) } else { state.2 });
        drop(state);
        if due {
            self.emit(done, total, false, None);
        }
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

impl MailService {
    pub fn new(
        store: Store,
        events: Arc<dyn EventSink>,
        secrets: Arc<dyn SecretStore>,
        factory: Arc<dyn ProviderFactory>,
    ) -> Self {
        let sync = SyncManager::new(store.clone(), events.clone());
        let calendar_sync = CalendarManager::new(store.clone(), events.clone());
        Self {
            store,
            events,
            secrets,
            factory,
            providers: RwLock::new(HashMap::new()),
            sync,
            calendar_sync,
            calendar_providers: RwLock::new(HashMap::new()),
            draft_uploads: Arc::default(),
            read_jobs: Arc::default(),
            outbox_notices: Default::default(),
        }
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn secrets(&self) -> &Arc<dyn SecretStore> {
        &self.secrets
    }

    /// Start background sync for every account, and event reminders.
    pub async fn start(&self) {
        tokio::spawn(crate::calendar::reminders::run(self.store.clone(), self.events.clone()));
        let accounts = match self.store.accounts().await {
            Ok(a) => a,
            Err(e) => {
                tracing::error!(error = %e, "failed to load accounts");
                return;
            }
        };
        for account in accounts {
            if let Err(e) = self.start_account(&account).await {
                tracing::warn!(account_id = %account.id, error = %e.message, "failed to start account");
            }
        }
    }

    async fn start_account(&self, account: &Account) -> ApiResult<()> {
        let provider = self.factory.create(account)?;
        let calendar = if account.use_calendar { self.factory.calendar(account, &provider) } else { None };
        if let Some(old) = self.providers.write().await.insert(account.id.clone(), provider.clone()) {
            old.close().await;
        }
        if account.use_mail {
            self.sync.start(&account.id, provider).await;
        } else {
            self.sync.stop(&account.id).await;
        }
        match calendar {
            Some(calendar) => {
                self.calendar_providers.write().await.insert(account.id.clone(), calendar.clone());
                self.calendar_sync.start(&account.id, calendar).await;
            }
            None => {
                self.calendar_providers.write().await.remove(&account.id);
                self.calendar_sync.stop(&account.id).await;
            }
        }
        Ok(())
    }

    async fn provider(&self, account_id: &str) -> ApiResult<Arc<dyn MailProvider>> {
        if let Some(p) = self.providers.read().await.get(account_id) {
            return Ok(p.clone());
        }
        let account = self.account(account_id).await?;
        let provider = self.factory.create(&account)?;
        self.providers.write().await.insert(account_id.to_string(), provider.clone());
        Ok(provider)
    }

    async fn account(&self, account_id: &str) -> ApiResult<Account> {
        self.store
            .account(account_id)
            .await?
            .ok_or_else(|| ApiError::not_found("Account not found"))
    }

    // ── Accounts ─────────────────────────────────────────────────────────────

    pub async fn accounts(&self) -> ApiResult<Vec<Account>> {
        Ok(self.store.accounts().await?)
    }

    /// Persist a new account whose credentials are already stored, and start syncing it.
    pub async fn add_account(&self, account: Account, lookback: SyncLookback) -> ApiResult<Account> {
        if self.store.account_by_email(&account.email, account.provider).await?.is_some() {
            return Err(already_added(&account.email, account.provider));
        }
        if !account.use_mail && !account.use_calendar {
            return Err(ApiError::invalid("Use the account for mail, its calendar, or both"));
        }
        self.store.insert_account(&account).await?;
        self.store
            .set_sync_settings(&SyncSettings {
                account_id:    account.id.clone(),
                sync_lookback: lookback,
                sync_mode:     SyncMode::ThirtyMin,
            })
            .await?;
        self.start_account(&account).await?;
        Ok(account)
    }

    /// Verify IMAP + SMTP with the given password, then add the account.
    pub async fn add_password_account(&self, input: NewPasswordAccount) -> ApiResult<Account> {
        let email = input.email.trim().to_string();
        if email.is_empty() || input.password.is_empty() {
            return Err(ApiError::invalid("Email and password are required"));
        }
        if input.config.imap.host.trim().is_empty() || input.config.smtp.host.trim().is_empty() {
            return Err(ApiError::invalid("IMAP and SMTP servers are required"));
        }
        if self.store.account_by_email(&email, input.provider).await?.is_some() {
            return Err(already_added(&email, input.provider));
        }

        let mut config = input.config;
        config.auth = AuthKind::Password;
        if config.username.trim().is_empty() {
            config.username = email.clone();
        }
        let account = Account {
            id: uuid::Uuid::new_v4().to_string(),
            display_name: if input.display_name.trim().is_empty() { email.clone() } else { input.display_name },
            email,
            provider: input.provider,
            config,
            label: None,
            use_mail: input.use_mail,
            use_calendar: input.use_calendar,
        };

        let key = password_key(&account.id);
        self.secrets.set(&key, &input.password).await?;
        let verified = match self.factory.create(&account) {
            Ok(provider) => {
                let result = provider.verify().await;
                provider.close().await;
                result
            }
            Err(e) => Err(e),
        };
        if let Err(e) = verified {
            let _ = self.secrets.delete(&key).await;
            return Err(e.into());
        }
        self.add_account(account, input.sync_lookback).await
    }

    /// Replace a password account's password and reconnect.
    pub async fn update_password(&self, account_id: &str, password: &str) -> ApiResult<()> {
        let account = self.account(account_id).await?;
        if account.config.auth != AuthKind::Password {
            return Err(ApiError::invalid("This account doesn't use a password"));
        }
        let key = password_key(account_id);
        let previous = self.secrets.get(&key).await?;
        self.secrets.set(&key, password).await?;
        let provider = self.factory.create(&account)?;
        let verified = provider.verify().await;
        provider.close().await;
        if let Err(e) = verified {
            if let Some(prev) = previous {
                let _ = self.secrets.set(&key, &prev).await;
            }
            return Err(e.into());
        }
        self.restart_account(account_id).await
    }

    /// Recreate an account's provider (e.g. after re-authentication) and resync.
    pub async fn restart_account(&self, account_id: &str) -> ApiResult<()> {
        let account = self.account(account_id).await?;
        self.start_account(&account).await
    }

    /// Name the account, and choose whether its mail and calendars are used.
    /// Turning one off forgets what was downloaded for it (nothing changes
    /// on the server); turning it on syncs it again.
    pub async fn set_account_options(&self, account_id: &str, options: AccountOptions) -> ApiResult<Account> {
        if !options.use_mail && !options.use_calendar {
            return Err(ApiError::invalid("Use the account for mail, its calendar, or both"));
        }
        let before = self.account(account_id).await?;
        self.store.set_account_options(account_id, &options).await?;
        if before.use_mail && !options.use_mail {
            self.sync.stop(account_id).await;
            self.store.clear_mail(account_id).await?;
        }
        if before.use_calendar && !options.use_calendar {
            self.calendar_sync.stop(account_id).await;
            self.calendar_providers.write().await.remove(account_id);
            let _lock = self.store.lock_calendars(account_id).await;
            self.store.replace_calendars(account_id, &[]).await?;
        }
        let account = self.account(account_id).await?;
        if before.use_mail != account.use_mail || before.use_calendar != account.use_calendar {
            self.start_account(&account).await?;
            self.calendar_changed(account_id);
        }
        Ok(account)
    }

    pub async fn remove_account(&self, account_id: &str) -> ApiResult<()> {
        self.sync.stop(account_id).await;
        self.calendar_sync.stop(account_id).await;
        self.calendar_providers.write().await.remove(account_id);
        if let Some(p) = self.providers.write().await.remove(account_id) {
            p.close().await;
        }
        for key in [tokens_key(account_id), password_key(account_id)] {
            if let Err(e) = self.secrets.delete(&key).await {
                tracing::debug!(error = %e, "no secret to delete");
            }
        }
        self.store.delete_account(account_id).await?;
        Ok(())
    }

    // ── Sync ─────────────────────────────────────────────────────────────────

    pub async fn sync_settings(&self, account_id: &str) -> ApiResult<SyncSettings> {
        Ok(self.store.sync_settings(account_id).await?)
    }

    pub async fn update_sync_settings(&self, settings: SyncSettings) -> ApiResult<()> {
        self.store.set_sync_settings(&settings).await?;
        // Applies the new interval and window immediately (prune / back-fill).
        self.restart_account(&settings.account_id).await
    }

    /// Sync now: one folder (the user opened it) or the whole account.
    pub async fn sync_now(&self, account_id: &str, folder_id: Option<String>) {
        let trigger = folder_id.map_or(Trigger::All, Trigger::Folder);
        self.sync.trigger(account_id, trigger).await;
    }

    pub fn sync_status(&self, account_id: &str) -> SyncStatus {
        self.sync.status(account_id)
    }

    // ── Calendar ─────────────────────────────────────────────────────────────

    /// Every account's cached calendars.
    pub async fn calendars(&self) -> ApiResult<Vec<Calendar>> {
        Ok(self.store.calendars(None).await?)
    }

    /// Cached events overlapping `[from, to)` (RFC 3339), in every calendar.
    pub async fn calendar_events(&self, from: &str, to: &str) -> ApiResult<Vec<CalendarEvent>> {
        let parse = |s: &str| {
            chrono::DateTime::parse_from_rfc3339(s)
                .map(|t| t.to_utc())
                .map_err(|_| ApiError::invalid(format!("Not a date and time: {s}")))
        };
        let (from, to) = (parse(from)?, parse(to)?);
        if to <= from {
            return Ok(Vec::new());
        }
        Ok(self.store.events_between(from, to).await?)
    }

    /// Sync one account's calendars now, or every account's.
    pub async fn sync_calendars(&self, account_id: Option<&str>) -> ApiResult<()> {
        let ids = match account_id {
            Some(id) => vec![id.to_string()],
            None => self.store.accounts().await?.into_iter().map(|a| a.id).collect(),
        };
        for id in ids {
            self.calendar_sync.trigger(&id).await;
        }
        Ok(())
    }

    /// Calendar sync state of the accounts that have calendars.
    pub async fn calendar_statuses(&self) -> ApiResult<Vec<CalendarStatus>> {
        let mut statuses = Vec::new();
        for account in self.store.accounts().await? {
            if self.calendar_sync.has_calendar(&account.id).await {
                statuses.push(self.calendar_sync.status(&account.id));
            }
        }
        Ok(statuses)
    }

    async fn calendar_provider(&self, account_id: &str) -> ApiResult<Arc<dyn CalendarProvider>> {
        self.calendar_providers
            .read()
            .await
            .get(account_id)
            .cloned()
            .ok_or_else(|| ApiError::invalid("This account has no calendars in Tokushi"))
    }

    /// A calendar the user can change.
    async fn writable_calendar(&self, account_id: &str, calendar_id: &str) -> ApiResult<Calendar> {
        let calendar = self
            .store
            .calendar(account_id, calendar_id)
            .await?
            .ok_or_else(|| ApiError::not_found("Calendar not found"))?;
        if !calendar.can_edit {
            return Err(ApiError::invalid(format!("You can't change events in {}", calendar.name)));
        }
        Ok(calendar)
    }

    async fn cached_event(&self, id: i64) -> ApiResult<(CalendarEvent, String)> {
        let event = self.store.calendar_event(id).await?.ok_or_else(|| ApiError::not_found("Event not found"))?;
        let (remote_id, _) = self.store.event_remote(id).await?.ok_or_else(|| ApiError::not_found("Event not found"))?;
        Ok((event, remote_id))
    }

    /// List a calendar again now (its occurrences changed) and tell the UI.
    async fn resync_calendar(&self, account_id: &str, calendar_id: &str) -> ApiResult<()> {
        let provider = self.calendar_provider(account_id).await?;
        let window = SyncWindow::around(chrono::Utc::now());
        sync_calendar_into_store(&self.store, &*provider, account_id, calendar_id, window).await?;
        self.calendar_changed(account_id);
        Ok(())
    }

    fn calendar_changed(&self, account_id: &str) {
        self.events.emit(CoreEvent::CalendarChanged { account_id: account_id.to_string() });
    }

    /// The description and, for a series, its pattern and first times (from the server).
    pub async fn event_details(&self, id: i64) -> ApiResult<EventDetails> {
        let (event, remote_id) = self.cached_event(id).await?;
        let provider = self.calendar_provider(&event.account_id).await?;
        let body_html = match self.store.event_remote(id).await?.and_then(|(_, body)| body) {
            Some(body) => body,
            None => {
                let body = provider.event_body(&event.calendar_id, &remote_id).await?;
                self.store.set_event_body(id, &body).await?;
                body
            }
        };
        let series_id = match event.kind {
            EventKind::SeriesMaster => Some(remote_id.as_str()),
            _ => event.series_id.as_deref(),
        };
        let series = match series_id {
            Some(series_id) => match provider.series(&event.calendar_id, series_id).await {
                Ok(series) => Some(series),
                Err(e) => {
                    tracing::warn!(error = %format!("{e:#}"), "couldn't read the event's series");
                    None
                }
            },
            None => None,
        };
        let text = |t: chrono::DateTime<chrono::Utc>| crate::store::utc_text(t);
        Ok(EventDetails {
            body_html,
            recurrence: series.as_ref().and_then(|s| s.recurrence.clone()),
            series_start: series.as_ref().map(|s| text(s.start)),
            series_end: series.as_ref().map(|s| text(s.end)),
        })
    }

    /// Create an event; returns it (a series: `None`, its occurrences are
    /// listed into the cache before this returns).
    pub async fn create_event(&self, account_id: &str, input: EventInput) -> ApiResult<Option<CalendarEvent>> {
        self.writable_calendar(account_id, &input.calendar_id).await?;
        let provider = self.calendar_provider(account_id).await?;
        let created = {
            let _lock = self.store.lock_calendars(account_id).await;
            let created = provider.create_event(&input.calendar_id, &input).await?;
            if input.recurrence.is_none() {
                self.store.upsert_events(account_id, &input.calendar_id, std::slice::from_ref(&created)).await?;
            }
            created
        };
        if input.recurrence.is_some() {
            self.resync_calendar(account_id, &input.calendar_id).await?;
            return Ok(None);
        }
        self.calendar_changed(account_id);
        let id = self.store.event_id(account_id, &input.calendar_id, &created.remote_id).await?;
        Ok(match id {
            Some(id) => self.store.calendar_event(id).await?,
            None => None,
        })
    }

    /// Change an event, one occurrence, or its whole series.  For a series,
    /// the series moves by as much as this occurrence did.  A single event
    /// can move to another calendar of the same account.
    pub async fn update_event(&self, id: i64, mut input: EventInput, scope: EditScope) -> ApiResult<()> {
        let (event, remote_id) = self.cached_event(id).await?;
        let account_id = event.account_id.clone();
        self.writable_calendar(&account_id, &event.calendar_id).await?;
        let provider = self.calendar_provider(&account_id).await?;

        let series_id = match event.kind {
            EventKind::SeriesMaster => Some(remote_id.clone()),
            _ => event.series_id.clone(),
        };

        // A meeting you were invited to: only your reminder, show as and categories.
        if !event.is_organizer && !event.attendees.is_empty() {
            let target = match (scope, &series_id) {
                (EditScope::Series | EditScope::Following, Some(series)) => series.clone(),
                _ => remote_id.clone(),
            };
            {
                let _lock = self.store.lock_calendars(&account_id).await;
                let updated = provider.update_personal(&event.calendar_id, &target, &input).await?;
                if target == remote_id {
                    self.store.upsert_events(&account_id, &event.calendar_id, std::slice::from_ref(&updated)).await?;
                }
            }
            if target != remote_id {
                return self.resync_calendar(&account_id, &event.calendar_id).await;
            }
            self.calendar_changed(&account_id);
            return Ok(());
        }

        if input.calendar_id != event.calendar_id {
            return self.move_event(&event, &remote_id, input).await;
        }
        match (scope, series_id) {
            (EditScope::Following, Some(series_id)) => self.split_series(&event, &remote_id, &series_id, Some(input)).await,
            (EditScope::Series, Some(series_id)) => {
                let series = provider.series(&event.calendar_id, &series_id).await?;
                shift_to_series(&event, &mut input, series.start)?;
                {
                    let _lock = self.store.lock_calendars(&account_id).await;
                    provider.update_event(&event.calendar_id, &series_id, &input).await?;
                }
                self.resync_calendar(&account_id, &event.calendar_id).await
            }
            _ => {
                // One occurrence can't change the pattern; a single event becomes a series.
                let becomes_series = event.kind == EventKind::Single && input.recurrence.is_some();
                if !becomes_series {
                    input.recurrence = None;
                }
                {
                    let _lock = self.store.lock_calendars(&account_id).await;
                    let updated = provider.update_event(&event.calendar_id, &remote_id, &input).await?;
                    if !becomes_series {
                        self.store.upsert_events(&account_id, &event.calendar_id, std::slice::from_ref(&updated)).await?;
                    }
                }
                if becomes_series {
                    return self.resync_calendar(&account_id, &event.calendar_id).await;
                }
                self.calendar_changed(&account_id);
                Ok(())
            }
        }
    }

    /// Another calendar: Graph can't move events, so create it there and
    /// delete the original (single events without attendees only).
    async fn move_event(&self, event: &CalendarEvent, remote_id: &str, mut input: EventInput) -> ApiResult<()> {
        if event.kind != EventKind::Single {
            return Err(ApiError::invalid("A repeating event can't move to another calendar"));
        }
        if !event.attendees.is_empty() {
            return Err(ApiError::invalid("A meeting can't move to another calendar"));
        }
        let account_id = &event.account_id;
        self.writable_calendar(account_id, &input.calendar_id).await?;
        let provider = self.calendar_provider(account_id).await?;
        if input.body_html.is_none() {
            input.body_html = Some(provider.event_body(&event.calendar_id, remote_id).await?);
        }
        input.recurrence = None;
        {
            let _lock = self.store.lock_calendars(account_id).await;
            let created = provider.create_event(&input.calendar_id, &input).await?;
            self.store.upsert_events(account_id, &input.calendar_id, std::slice::from_ref(&created)).await?;
            provider.delete_event(&event.calendar_id, remote_id).await?;
            self.store.remove_events(account_id, &event.calendar_id, &[remote_id.to_string()]).await?;
        }
        self.calendar_changed(account_id);
        Ok(())
    }

    /// Delete an event, one occurrence, or its whole series.  A meeting you
    /// organise is cancelled for its attendees.
    /// `comment`: for a meeting you organise, the note in the cancellation.
    pub async fn delete_event(&self, id: i64, scope: EditScope, comment: Option<String>) -> ApiResult<()> {
        let (event, remote_id) = self.cached_event(id).await?;
        let account_id = event.account_id.clone();
        self.writable_calendar(&account_id, &event.calendar_id).await?;
        let provider = self.calendar_provider(&account_id).await?;
        let series_id = match event.kind {
            EventKind::SeriesMaster => Some(remote_id.clone()),
            _ => event.series_id.clone(),
        };
        if let (EditScope::Following, Some(series_id)) = (scope, &series_id) {
            return self.split_series(&event, &remote_id, series_id, None).await;
        }
        let cancels = event.is_organizer && !event.attendees.is_empty();
        let comment = comment.unwrap_or_default();
        {
            let _lock = self.store.lock_calendars(&account_id).await;
            let target = match (scope, &series_id) {
                (EditScope::Series, Some(series_id)) => series_id.clone(),
                _ => remote_id.clone(),
            };
            if cancels {
                provider.cancel_event(&event.calendar_id, &target, &comment).await?;
            } else {
                provider.delete_event(&event.calendar_id, &target).await?;
            }
            if target == remote_id {
                self.store.remove_events(&account_id, &event.calendar_id, &[remote_id]).await?;
            } else {
                self.store.remove_series(&account_id, &event.calendar_id, &target).await?;
            }
        }
        self.calendar_changed(&account_id);
        Ok(())
    }

    /// "This and following": the series ends the day before this occurrence
    /// and (for an edit) a new series starts here with the changes.  From
    /// the first occurrence it's the whole series.
    async fn split_series(&self, event: &CalendarEvent, remote_id: &str, series_id: &str, edit: Option<EventInput>) -> ApiResult<()> {
        use chrono::{DateTime, Duration, Utc};
        let account_id = &event.account_id;
        let provider = self.calendar_provider(account_id).await?;
        let series = provider.series(&event.calendar_id, series_id).await?;
        let Some(pattern) = series.recurrence.clone() else {
            return Err(ApiError::invalid("The series' pattern couldn't be read, so it can't be split"));
        };
        let start = DateTime::parse_from_rfc3339(&event.start).map(|t| t.to_utc()).unwrap_or(series.start);
        if start <= series.start {
            return match edit {
                Some(input) => Box::pin(self.update_event(event.id, input, EditScope::Series)).await,
                None => Box::pin(self.delete_event(event.id, EditScope::Series, None)).await,
            };
        }
        // Dates in the event's zone (all-day events float).
        let zone = event.time_zone.as_deref().and_then(crate::calendar::tz::zone);
        let local_date = |t: DateTime<Utc>| match (event.all_day, zone) {
            (true, _) | (false, None) => t.date_naive(),
            (false, Some(z)) => t.with_timezone(&z).date_naive(),
        };
        let mut ended = pattern.clone();
        ended.until = Some((local_date(start) - Duration::days(1)).format("%Y-%m-%d").to_string());
        ended.count = None;

        let mut next = None;
        if let Some(mut input) = edit {
            let mut new_pattern = input.recurrence.clone().unwrap_or_else(|| pattern.clone());
            if let (Some(count), true) = (pattern.count, new_pattern.count == pattern.count) {
                let before = self.store.count_occurrences_before(account_id, &event.calendar_id, series_id, &event.start).await?;
                new_pattern.count = Some(count.saturating_sub(before).max(1));
            }
            input.recurrence = Some(new_pattern);
            if input.body_html.is_none() {
                input.body_html = Some(provider.event_body(&event.calendar_id, remote_id).await?);
            }
            if input.attendees.is_none() && !event.attendees.is_empty() {
                input.attendees = Some(
                    event.attendees.iter().map(|a| Invitee { name: a.name.clone(), address: a.address.clone(), kind: a.kind }).collect(),
                );
            }
            next = Some(input);
        }
        {
            let _lock = self.store.lock_calendars(account_id).await;
            provider
                .set_recurrence(&event.calendar_id, series_id, &ended, local_date(series.start), event.time_zone.as_deref())
                .await?;
            if let Some(input) = &next {
                provider.create_event(&event.calendar_id, input).await?;
            }
        }
        self.resync_calendar(account_id, &event.calendar_id).await
    }

    /// Answer an invitation: this occurrence, or the whole series.
    pub async fn respond_to_event(&self, id: i64, rsvp: RsvpInput, scope: EditScope) -> ApiResult<()> {
        let (event, remote_id) = self.cached_event(id).await?;
        if event.is_organizer {
            return Err(ApiError::invalid("You organise this meeting"));
        }
        let provider = self.calendar_provider(&event.account_id).await?;
        let target = match (scope, &event.series_id) {
            (EditScope::Series | EditScope::Following, Some(series)) => series.clone(),
            _ => remote_id,
        };
        provider.respond(&event.calendar_id, &target, &rsvp).await?;
        self.resync_calendar(&event.account_id, &event.calendar_id).await
    }

    /// Busy times of `addresses` (and you) in `[start, end)`, from `account_id`'s server.
    pub async fn free_busy(&self, account_id: &str, addresses: Vec<String>, start: &str, end: &str) -> ApiResult<Vec<FreeBusy>> {
        let parse = |s: &str| {
            chrono::DateTime::parse_from_rfc3339(s)
                .map(|t| t.to_utc())
                .map_err(|_| ApiError::invalid(format!("Not a date and time: {s}")))
        };
        let provider = self.calendar_provider(account_id).await?;
        let (start, end) = (parse(start)?, parse(end)?);
        let mut found = provider.free_busy(&addresses, start, end).await?;
        let account = self.account(account_id).await?;
        for address in &addresses {
            if found.iter().any(|f| f.address.eq_ignore_ascii_case(address)) {
                continue;
            }
            if address.eq_ignore_ascii_case(&account.email) {
                // Yours: from the cache.
                let busy = self
                    .store
                    .events_between(start, end)
                    .await?
                    .into_iter()
                    .filter(|e| e.account_id == account.id && !e.is_cancelled && e.show_as != ShowAs::Free)
                    .filter(|e| e.my_response != ResponseStatus::Declined)
                    .map(|e| BusySlot { start: e.start, end: e.end, status: e.show_as })
                    .collect();
                found.push(FreeBusy { address: address.clone(), busy, error: None });
            } else {
                found.push(FreeBusy {
                    address: address.clone(),
                    busy: Vec::new(),
                    error: Some("Free/busy isn't available".into()),
                });
            }
        }
        Ok(found)
    }

    /// Where an account's calendars are (CalDAV); `None` finds them
    /// automatically.  The calendars are looked for again.
    pub async fn set_calendar_url(&self, account_id: &str, url: Option<String>) -> ApiResult<()> {
        let mut account = self.account(account_id).await?;
        account.config.calendar_url = url.map(|u| u.trim().to_string()).filter(|u| !u.is_empty());
        self.store.set_account_config(account_id, &account.config).await?;
        let mail = self.provider(account_id).await?;
        match self.factory.calendar(&account, &mail) {
            Some(calendar) => {
                self.calendar_providers.write().await.insert(account.id.clone(), calendar.clone());
                self.calendar_sync.start(&account.id, calendar).await;
            }
            None => {
                self.calendar_providers.write().await.remove(&account.id);
                self.calendar_sync.stop(&account.id).await;
            }
        }
        Ok(())
    }

    /// People to invite: from your mail, and the server's directory / contacts.
    pub async fn suggest_people(&self, account_id: &str, query: &str) -> ApiResult<Vec<EventPerson>> {
        const LIMIT: usize = 8;
        let mut people = self.store.address_book(query, LIMIT).await?;
        if query.trim().len() >= 2 {
            if let Ok(provider) = self.calendar_provider(account_id).await {
                match provider.search_people(query.trim()).await {
                    Ok(found) => {
                        for p in found {
                            if !people.iter().any(|x| x.address.eq_ignore_ascii_case(&p.address)) {
                                people.push(p);
                            }
                        }
                    }
                    Err(e) => tracing::debug!(error = %format!("{e:#}"), "people search failed"),
                }
            }
        }
        people.truncate(LIMIT * 2);
        Ok(people)
    }

    /// What a meeting email is about, with the meeting in your calendar:
    /// Outlook's meeting emails, invitations and calendar files in an email,
    /// else meeting details in its text (a pasted Zoom invitation), or a time
    /// it suggests ("How about 1pm today?").  Text is read from the cached
    /// body, so ask once the body has loaded.
    pub async fn meeting_invite(&self, message_id: i64) -> ApiResult<Option<MeetingInvite>> {
        let msg = self.cached(message_id).await?;
        let account_id = msg.summary.account_id.clone();
        let provider = self.provider(&account_id).await?;
        let mref = MessageRef { folder_id: msg.summary.folder_id.clone(), remote_id: msg.remote_id.clone() };
        let Some(invite) = provider.meeting_invite(&mref).await? else {
            if let Some(invite) = self.email_invite(&msg).await? {
                return Ok(Some(invite));
            }
            return self.text_invite(&msg).await;
        };
        let mut series = false;
        let mut event = None;
        if let Some(event_id) = &invite.event_id {
            let events = self.store.events_by_remote(&account_id, event_id).await?;
            series = events.iter().any(|e| e.series_id.as_deref() == Some(event_id.as_str()));
            let now = crate::store::utc_text(chrono::Utc::now());
            event = events.iter().find(|e| e.end > now).or(events.last()).cloned();
            if event.is_none() {
                // Not synced yet: it arrives with the next calendar sync.
                self.calendar_sync.trigger(&account_id).await;
            }
        }
        let in_calendar = event.is_some();
        Ok(Some(MeetingInvite { kind: invite.kind, event, series, in_calendar, source: InviteSource::Server, service: None }))
    }

    /// The meeting message an email carries (iCalendar), when it has one.
    async fn invite_data(&self, msg: &CachedMessage) -> ApiResult<Option<String>> {
        let id = msg.summary.id;
        if let Some(data) = self.store.calendar_data(id).await? {
            return Ok(Some(data).filter(|d| !d.trim().is_empty()));
        }
        // Cached before these were recorded: look again, but only at likely
        // ones (with a calendar file, as far as is known, or a subject).
        let subject = msg.summary.subject.to_ascii_lowercase();
        const WORDS: &[&str] = &["invitation", "accepted", "declined", "tentative", "canceled", "cancelled", "updated", "new time proposed"];
        let has_file = match self.store.cached_attachments(id).await? {
            Some(files) => files.iter().any(|f| ical::is_calendar_file(&f.name, &f.content_type)),
            None => msg.summary.has_attachments,
        };
        if !has_file && !WORDS.iter().any(|w| subject.contains(w)) {
            return Ok(None);
        }
        let provider = self.provider(&msg.summary.account_id).await?;
        let mref = MessageRef { folder_id: msg.summary.folder_id.clone(), remote_id: msg.remote_id.clone() };
        let data = provider.calendar_part(&mref).await?.unwrap_or_default();
        self.store.set_calendar_data(id, &data).await?;
        Ok(Some(data).filter(|d| !d.trim().is_empty()))
    }

    /// A meeting email with an iCalendar part or a calendar file.
    async fn email_invite(&self, msg: &CachedMessage) -> ApiResult<Option<MeetingInvite>> {
        let Some(data) = self.invite_data(msg).await? else { return Ok(None) };
        let account = self.account(&msg.summary.account_id).await?;
        let me = ical::Identity::new(&account.display_name, &account.email);
        // Answered by email unless the account's calendar can't (Outlook: its
        // server turns invitations into meeting emails itself).  A published
        // event, or a file without a `METHOD`: an event to add.
        let file_only = match self.calendar_provider(&account.id).await {
            Ok(calendar) => !calendar.answers_by_email(),
            Err(_) => account.provider == ProviderKind::Outlook,
        };
        let parsed = match ical::parse_invite(&data, &me) {
            Some(p) if p.method != "PUBLISH" && !file_only => p,
            Some(p) if p.kind != InviteKind::Request => return Ok(None),
            _ => return self.file_invite(&account, &data, &me).await,
        };
        let key = if parsed.occurrence.is_some() { parsed.event.remote_id.as_str() } else { parsed.uid.as_str() };
        // In this account's calendar, or another account's with the same
        // address (a Microsoft calendar next to a Zoho mailbox).
        let mut events = Vec::new();
        for a in self.store.accounts_with_email(&account.email).await? {
            if a.id == account.id || a.use_calendar {
                events.extend(self.store.events_by_remote(&a.id, key).await?);
            }
        }
        let now = crate::store::utc_text(chrono::Utc::now());
        let found = events.iter().find(|e| e.end > now).or(events.last()).cloned();
        let series = parsed.series || events.iter().any(|e| e.series_id.as_deref() == Some(parsed.uid.as_str()));
        // Someone answered your meeting: record it (servers that schedule do it themselves).
        if let (InviteKind::Response, Some(e)) = (parsed.kind, &found) {
            if e.is_organizer {
                if let Ok(calendar) = self.calendar_provider(&e.account_id).await {
                    match calendar.apply_reply(&e.calendar_id, &data).await {
                        Ok(true) => {
                            let _ = self.resync_calendar(&e.account_id, &e.calendar_id).await;
                        }
                        Ok(false) => {}
                        Err(err) => tracing::debug!(error = %format!("{err:#}"), "couldn't record the answer"),
                    }
                }
            }
        }
        let in_calendar = found.is_some();
        let event = found.unwrap_or_else(|| transient_event(&account.id, parsed.event.clone()));
        if !in_calendar && parsed.kind == InviteKind::Request {
            // It may already be on the server, not yet synced.
            self.calendar_sync.trigger(&account.id).await;
        }
        Ok(Some(MeetingInvite {
            kind: parsed.kind,
            event: Some(event),
            series,
            in_calendar,
            source: InviteSource::Email,
            service: None,
        }))
    }

    /// A calendar file in an email: its first event, and that event in your
    /// calendars once it's been added.
    async fn file_invite(&self, account: &Account, data: &str, me: &ical::Identity) -> ApiResult<Option<MeetingInvite>> {
        let Some(file) = ical::file_events(data, me).into_iter().next() else { return Ok(None) };
        let series = file.input.recurrence.is_some();
        // By its uid (a CalDAV calendar may keep it), else by its title and time.
        let mut events = Vec::new();
        if !file.uid.is_empty() {
            for a in self.store.accounts_with_email(&account.email).await? {
                if a.id == account.id || a.use_calendar {
                    events.extend(self.store.events_by_remote(&a.id, &file.uid).await?);
                }
            }
        }
        let now = crate::store::utc_text(chrono::Utc::now());
        let found = match events.iter().find(|e| e.end > now).or(events.last()).cloned() {
            Some(e) => Some(e),
            None => self.added_event(&file.event).await?,
        };
        let service = file.event.online_url.as_deref().map(|url| meeting_text::service(url).to_string());
        let in_calendar = found.is_some();
        let event = found.unwrap_or_else(|| transient_event(&account.id, file.event));
        Ok(Some(MeetingInvite {
            kind: InviteKind::Request,
            event: Some(event),
            series,
            in_calendar,
            source: InviteSource::File,
            service,
        }))
    }

    /// The meeting an email's text describes (a pasted Zoom invitation) or
    /// suggests, when it gives a time.  Read from the cached body.
    async fn text_invite(&self, msg: &CachedMessage) -> ApiResult<Option<MeetingInvite>> {
        let Some(body) = self.store.cached_body(msg.summary.id).await? else { return Ok(None) };
        let account = self.account(&msg.summary.account_id).await?;
        let found = self.text_event(&meeting_text::body_text(&body), msg, &account.email).await;
        let Some((start, end)) = found.time else { return Ok(None) };
        // Suggestions are for a time that's still ahead, from a person (you included).
        if found.suggested && (start <= chrono::Utc::now() || is_automatic(&msg.summary.from_address)) {
            return Ok(None);
        }
        let title = found.title;
        let event = crate::calendar::RemoteEvent {
            remote_id: String::new(),
            change_key: None,
            series_id: None,
            kind: EventKind::Single,
            title,
            location: String::new(),
            start,
            end,
            all_day: false,
            time_zone: found.time_zone,
            show_as: ShowAs::Busy,
            sensitivity: crate::calendar::Sensitivity::Normal,
            categories: Vec::new(),
            organizer: None,
            is_organizer: true,
            attendees: Vec::new(),
            my_response: ResponseStatus::None,
            reminder_minutes: None,
            online_url: found.join_url,
            is_cancelled: false,
            preview: String::new(),
            has_attachments: false,
        };
        let added = self.added_event(&event).await?;
        let in_calendar = added.is_some();
        let event = added.unwrap_or_else(|| transient_event(&msg.summary.account_id, event));
        Ok(Some(MeetingInvite {
            kind: InviteKind::Request,
            event: Some(event),
            series: false,
            in_calendar,
            source: match (found.suggested, found.answered) {
                (_, true) => InviteSource::Answered,
                (true, _) => InviteSource::Suggested,
                _ => InviteSource::Text,
            },
            service: found.service.map(str::to_string),
        }))
    }

    /// The event an email's text makes; a reply is read with the email it
    /// answers ("Sounds good", "How about 4pm instead?").
    async fn text_event(&self, text: &str, msg: &CachedMessage, me: &str) -> TextEvent {
        let mut found = TextEvent::read(text, msg, me);
        let subject = msg.summary.subject.trim().to_ascii_lowercase();
        let forwarded = subject.starts_with("fw:") || subject.starts_with("fwd:") || meeting_text::forwards(text);
        // Suggestions are at most a year ahead: none is left in older mail.
        let old = sent_at(msg) < chrono::Utc::now() - chrono::Duration::days(366);
        if (found.time.is_some() && !found.suggested) || forwarded || old || is_automatic(&msg.summary.from_address) {
            return found;
        }
        // The email it answers, and further back while those name a time:
        // "Sure" to "How about 4pm instead?" is about the day first proposed.
        let mut chain: Vec<Answered> = Vec::new();
        let mut next = self.answered(text, sent_at(msg), Some(msg)).await;
        while let Some(a) = next.take() {
            if chain.len() < 4 && meeting_text::names_a_time(&a.text) {
                next = self.answered(&a.text, a.sent, a.msg.as_ref()).await;
            }
            chain.push(a);
        }
        // Only the email answered counts, not a time from further back.
        let proposed = chain.iter().rev().fold(None, |proposed: Option<meeting_text::Suggestion>, a| {
            match proposed.and_then(|p| meeting_text::suggest_in_reply(&a.text, a.sent, &p)) {
                Some((own, false)) => Some(own),
                _ => meeting_text::suggest(&a.text, a.sent),
            }
        });
        if let Some((s, answered)) = proposed.and_then(|p| meeting_text::suggest_in_reply(text, sent_at(msg), &p)) {
            if !answered || s.start > chrono::Utc::now() {
                found.suggest(s, msg, me);
                found.answered = answered;
            }
        }
        found
    }

    /// The email a reply answers: the newest one in the conversation that
    /// it quotes, else what it quotes, else the newest from someone else.
    /// `msg`: the reply, when it's a cached one.
    async fn answered(&self, text: &str, sent: chrono::DateTime<chrono::Utc>, msg: Option<&CachedMessage>) -> Option<Answered> {
        let quoted = || meeting_text::quoted(text, sent).map(|(text, sent)| Answered { text, sent, msg: None });
        let Some(msg) = msg else { return quoted() };
        let m = &msg.summary;
        let conversation = match m.conversation_id.as_deref() {
            Some(id) => self.store.conversation(&m.account_id, id).await.unwrap_or_default(),
            None => Vec::new(),
        };
        let earlier: Vec<CachedMessage> = conversation
            .into_iter()
            // Not itself, or its copy in another folder.
            .filter(|c| c.id != m.id && (c.internet_message_id.is_none() || c.internet_message_id != m.internet_message_id))
            .map(|summary| CachedMessage { summary, remote_id: String::new() })
            .filter(|c| sent_at(c) < sent)
            .collect();
        let answered = match earlier.iter().find(|c| meeting_text::quotes(text, &c.summary.preview)) {
            Some(c) => c,
            None => match quoted() {
                Some(quoted) => return Some(quoted),
                None => earlier.iter().find(|c| !c.summary.from_address.trim().eq_ignore_ascii_case(m.from_address.trim()))?,
            },
        };
        // Its text is in the quote: no need to download it.
        if self.store.cached_body(answered.summary.id).await.ok().flatten().is_none() {
            if let Some(quoted) = quoted() {
                return Some(Answered { sent: sent_at(answered), ..quoted });
            }
        }
        match self.message_body(answered.summary.id).await {
            Ok(body) => Some(Answered { text: meeting_text::body_text(&body), sent: sent_at(answered), msg: Some(answered.clone()) }),
            Err(e) => {
                tracing::debug!(error = %e.message, "couldn't read the email a reply answers");
                quoted()
            }
        }
    }

    /// An event in your calendars like `e`: the same start, and its title or
    /// join link (one added from an email before).
    async fn added_event(&self, e: &crate::calendar::RemoteEvent) -> ApiResult<Option<CalendarEvent>> {
        let start = crate::store::utc_text(e.start);
        let title = e.title.trim().to_lowercase();
        let around = self.store.events_between(e.start, e.start + chrono::Duration::seconds(1)).await?;
        Ok(around.into_iter().find(|c| {
            let same_title = !title.is_empty() && c.title.trim().to_lowercase() == title;
            let same_link = e.online_url.as_deref().is_some_and(|url| {
                c.online_url.as_deref() == Some(url) || c.location.contains(url) || c.preview.contains(url)
            });
            c.start == start && !c.is_cancelled && (same_title || same_link)
        }))
    }

    /// A new event made from an email (Add to calendar): the event in its
    /// calendar file, else the meeting its text describes or suggests, else its
    /// subject and text.  `calendar_id` is empty, and `start` / `end` too when the
    /// email gives no time.  Nobody is invited.
    pub async fn event_from_message(&self, message_id: i64) -> ApiResult<EventInput> {
        let msg = self.cached(message_id).await?;
        let account = self.account(&msg.summary.account_id).await?;
        let me = ical::Identity::new(&account.display_name, &account.email);
        if let Some(data) = self.invite_data(&msg).await? {
            if let Some(file) = ical::file_events(&data, &me).into_iter().next() {
                return Ok(file.input);
            }
        }
        let text = meeting_text::body_text(&self.message_body(message_id).await?);
        let found = self.text_event(&text, &msg, &account.email).await;
        let mut input = EventInput {
            calendar_id:      String::new(),
            title:            found.title,
            location:         found.join_url.unwrap_or_default(),
            start:            String::new(),
            end:              String::new(),
            all_day:          false,
            time_zone:        None,
            show_as:          ShowAs::Busy,
            sensitivity:      crate::calendar::Sensitivity::Normal,
            categories:       Vec::new(),
            reminder_minutes: None,
            body_html:        Some(ical::text_to_html(&text[..floor_char(&text, MAX_EVENT_TEXT)])),
            recurrence:       None,
            attendees:        None,
            online_meeting:   None,
        };
        if let Some((start, end)) = found.time {
            input.start = crate::store::utc_text(start);
            input.end = crate::store::utc_text(end);
            input.time_zone = found.time_zone;
        }
        Ok(input)
    }

    /// The events in a calendar file (`.ics`), to import.
    pub fn read_calendar_file(&self, ics: &str) -> ApiResult<Vec<EventInput>> {
        if ics.len() > MAX_CALENDAR_FILE {
            return Err(ApiError::invalid("This calendar file is too large to import"));
        }
        let events = ical::file_events(ics, &ical::Identity::default());
        if events.is_empty() {
            return Err(ApiError::invalid("No events were found in this file"));
        }
        Ok(events.into_iter().map(|f| f.input).collect())
    }

    /// The events in a calendar file attached to an email, to import.
    pub async fn attachment_calendar(&self, message_id: i64, attachment_id: &str) -> ApiResult<Vec<EventInput>> {
        let file = self.attachment_file(message_id, attachment_id).await?;
        let ics = ical::calendar_text(&file.data).ok_or_else(|| ApiError::invalid("No events were found in this file"))?;
        self.read_calendar_file(&ics)
    }

    /// Add events from a calendar file to a calendar.  Ones already there
    /// (the same title at the same time) are skipped, and nobody is invited.
    pub async fn import_events(&self, account_id: &str, calendar_id: &str, events: Vec<EventInput>) -> ApiResult<ImportResult> {
        self.writable_calendar(account_id, calendar_id).await?;
        let provider = self.calendar_provider(account_id).await?;
        let mut result = ImportResult { added: 0, skipped: 0, failed: Vec::new() };
        let mut series = false;
        for mut input in events {
            input.calendar_id = calendar_id.to_string();
            input.attendees = None;
            input.online_meeting = None;
            if self.already_in(account_id, calendar_id, &input).await? {
                result.skipped += 1;
                continue;
            }
            let _lock = self.store.lock_calendars(account_id).await;
            match provider.create_event(calendar_id, &input).await {
                Ok(created) => {
                    if input.recurrence.is_some() {
                        series = true;
                    } else {
                        self.store.upsert_events(account_id, calendar_id, std::slice::from_ref(&created)).await?;
                    }
                    result.added += 1;
                }
                Err(e) => {
                    let title = if input.title.trim().is_empty() { "(No title)" } else { input.title.trim() };
                    result.failed.push(format!("{title}: {}", ApiError::from(e).message));
                }
            }
        }
        if series {
            self.resync_calendar(account_id, calendar_id).await?;
        } else if result.added > 0 {
            self.calendar_changed(account_id);
        }
        Ok(result)
    }

    /// Whether a calendar has an event with this title at this time.
    async fn already_in(&self, account_id: &str, calendar_id: &str, input: &EventInput) -> ApiResult<bool> {
        let start = if input.all_day {
            chrono::NaiveDate::parse_from_str(&input.start, "%Y-%m-%d").ok().map(ical::date_instant)
        } else {
            chrono::DateTime::parse_from_rfc3339(&input.start).ok().map(|t| t.to_utc())
        };
        let Some(start) = start else { return Ok(false) };
        let text = crate::store::utc_text(start);
        let title = input.title.trim().to_lowercase();
        Ok(self
            .store
            .events_between(start, start + chrono::Duration::seconds(1))
            .await?
            .iter()
            .any(|e| {
                e.account_id == account_id && e.calendar_id == calendar_id && e.start == text && e.title.trim().to_lowercase() == title
            }))
    }

    /// Answer an invitation that isn't in your calendar yet: it goes into
    /// the account's main calendar (unless declined) and the organizer is told.
    pub async fn respond_to_invite(&self, message_id: i64, rsvp: RsvpInput) -> ApiResult<()> {
        let msg = self.cached(message_id).await?;
        let account_id = msg.summary.account_id.clone();
        let data = self.invite_data(&msg).await?.ok_or_else(|| ApiError::invalid("This email has no invitation"))?;
        if !self.account(&account_id).await?.use_calendar {
            return Err(ApiError::invalid("This account's calendar is turned off (Settings → the account → Use for)"));
        }
        let provider = self.calendar_provider(&account_id).await?;
        let calendars = self.store.calendars(Some(&account_id)).await?;
        let calendar = calendars
            .iter()
            .find(|c| c.is_default && c.can_edit)
            .or_else(|| calendars.iter().find(|c| c.can_edit))
            .ok_or_else(|| ApiError::invalid("This account has no calendar to put it in"))?;
        provider.add_invitation(&calendar.id, &data, &rsvp).await?;
        self.resync_calendar(&account_id, &calendar.id).await
    }

    /// Bring a reminder back in `minutes`.
    pub async fn snooze_reminder(&self, event_id: i64, minutes: u32) -> ApiResult<()> {
        let (account_id, calendar_id, remote_id, start) =
            self.store.event_keys(event_id).await?.ok_or_else(|| ApiError::not_found("Event not found"))?;
        let until = chrono::Utc::now() + chrono::Duration::minutes(minutes.max(1) as i64);
        self.store
            .set_reminder_snooze(&account_id, &calendar_id, &remote_id, &start, Some(&crate::store::utc_text(until)))
            .await?;
        if let Ok(provider) = self.calendar_provider(&account_id).await {
            if let Err(e) = provider.snooze_reminder(&calendar_id, &remote_id, until).await {
                tracing::debug!(error = %format!("{e:#}"), "couldn't snooze the reminder on the server");
            }
        }
        Ok(())
    }

    /// Done with a reminder (here and, where possible, on other devices).
    pub async fn dismiss_reminder(&self, event_id: i64) -> ApiResult<()> {
        let (account_id, calendar_id, remote_id, start) =
            self.store.event_keys(event_id).await?.ok_or_else(|| ApiError::not_found("Event not found"))?;
        self.store.set_reminder_snooze(&account_id, &calendar_id, &remote_id, &start, None).await?;
        if let Ok(provider) = self.calendar_provider(&account_id).await {
            if let Err(e) = provider.dismiss_reminder(&calendar_id, &remote_id).await {
                tracing::debug!(error = %format!("{e:#}"), "couldn't dismiss the reminder on the server");
            }
        }
        Ok(())
    }

    pub async fn create_calendar(&self, account_id: &str, name: &str) -> ApiResult<Calendar> {
        let name = name.trim();
        if name.is_empty() {
            return Err(ApiError::invalid("A calendar needs a name"));
        }
        let provider = self.calendar_provider(account_id).await?;
        let created = provider.create_calendar(name).await?;
        let calendars = provider.list_calendars().await?;
        {
            let _lock = self.store.lock_calendars(account_id).await;
            self.store.replace_calendars(account_id, &calendars).await?;
        }
        self.calendar_changed(account_id);
        self.store
            .calendar(account_id, &created.id)
            .await?
            .ok_or_else(|| ApiError::not_found("The new calendar didn't show up"))
    }

    pub async fn rename_calendar(&self, account_id: &str, calendar_id: &str, name: &str) -> ApiResult<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(ApiError::invalid("A calendar needs a name"));
        }
        let provider = self.calendar_provider(account_id).await?;
        provider.rename_calendar(calendar_id, name).await?;
        let calendars = provider.list_calendars().await?;
        {
            let _lock = self.store.lock_calendars(account_id).await;
            self.store.replace_calendars(account_id, &calendars).await?;
        }
        self.calendar_changed(account_id);
        Ok(())
    }

    /// Delete a calendar and its events (not the account's main one).
    pub async fn delete_calendar(&self, account_id: &str, calendar_id: &str) -> ApiResult<()> {
        let calendar = self
            .store
            .calendar(account_id, calendar_id)
            .await?
            .ok_or_else(|| ApiError::not_found("Calendar not found"))?;
        if calendar.is_default {
            return Err(ApiError::invalid("The account's main calendar can't be deleted"));
        }
        let provider = self.calendar_provider(account_id).await?;
        provider.delete_calendar(calendar_id).await?;
        let calendars = provider.list_calendars().await?;
        {
            let _lock = self.store.lock_calendars(account_id).await;
            self.store.replace_calendars(account_id, &calendars).await?;
        }
        self.calendar_changed(account_id);
        Ok(())
    }

    // ── Folders and messages ─────────────────────────────────────────────────

    pub async fn folders(&self, account_id: &str) -> ApiResult<Vec<Folder>> {
        let folders = self.store.folders(account_id).await?;
        if folders.is_empty() {
            // New account: the first sync cycle will list folders and emit FoldersChanged.
            self.sync.trigger(account_id, Trigger::All).await;
        }
        Ok(folders)
    }

    pub async fn messages(
        &self,
        account_id: &str,
        folder_id: &str,
        query: MessageQuery,
        offset: u32,
        limit: u32,
    ) -> ApiResult<Vec<MessageSummary>> {
        Ok(self.store.list_messages(account_id, folder_id, query, offset, limit.min(500)).await?)
    }

    /// The search box over cached mail: results, close matches after them,
    /// and what matched (see `crate::search` for what it understands).
    pub async fn search_mail(&self, mut request: SearchRequest) -> ApiResult<SearchResults> {
        request.limit = request.limit.min(500);
        Ok(self.store.search_mail(&request).await?)
    }

    /// Calendar events for the search box's words (no accounts: all).
    pub async fn search_events(&self, account_ids: &[String], text: &str, limit: u32) -> ApiResult<Vec<CalendarEvent>> {
        let words = crate::search::ParsedSearch::parse(text).plain_words();
        Ok(self.store.search_events(account_ids, &words, (limit as usize).min(200)).await?)
    }

    /// People mail was exchanged with, for the search box's words.
    pub async fn search_people(&self, text: &str, limit: u32) -> ApiResult<Vec<PersonResult>> {
        let words = crate::search::ParsedSearch::parse(text).plain_words();
        Ok(self.store.search_people(&words, (limit as usize).min(200)).await?)
    }

    /// Several folders as one list (the unified inbox).
    pub async fn unified_messages(
        &self,
        folders: &[FolderRef],
        query: MessageQuery,
        offset: u32,
        limit: u32,
    ) -> ApiResult<Vec<MessageSummary>> {
        Ok(self.store.list_folders_messages(folders, query, offset, limit.min(500)).await?)
    }

    /// Every message of a conversation (Sent included), newest first.
    pub async fn conversation(&self, account_id: &str, conversation_id: &str) -> ApiResult<Vec<MessageSummary>> {
        Ok(self.store.conversation(account_id, conversation_id).await?)
    }

    /// Drafts in a conversation saved elsewhere (another device or app),
    /// newest first.
    pub async fn conversation_drafts(&self, account_id: &str, conversation_id: &str) -> ApiResult<Vec<MessageSummary>> {
        Ok(self.store.conversation_drafts(account_id, conversation_id).await?)
    }

    /// Ask the server too, caching hits that aren't cached yet (e.g. older
    /// than the sync window; they're pruned again by a later sync).  Returns
    /// how many were added, or `None` if the provider can't search.
    pub async fn search_server(&self, account_id: &str, text: &str) -> ApiResult<Option<u32>> {
        // The server gets what it can search for (KQL); states, dates and
        // exclusions are applied to what's cached.
        let Some(kql) = crate::search::ParsedSearch::parse(text).kql() else { return Ok(Some(0)) };
        let provider = self.provider(account_id).await?;
        let Some(hits) = provider.search(&kql).await? else { return Ok(None) };
        let folders: std::collections::HashSet<String> =
            self.store.folders(account_id).await?.into_iter().map(|f| f.id).collect();
        let mut added = 0;
        for (folder_id, msg) in hits {
            // Cached copies are kept as they are (e.g. their local pin state).
            if !folders.contains(&folder_id) || self.store.has_remote(account_id, &folder_id, &msg.remote_id).await? {
                continue;
            }
            added += self.store.upsert_remote(account_id, &folder_id, &[msg]).await?.len() as u32;
        }
        Ok(Some(added))
    }

    async fn cached(&self, id: i64) -> ApiResult<crate::store::CachedMessage> {
        self.store
            .message(id)
            .await?
            .ok_or_else(|| ApiError::not_found("Message not found. It may have been moved or deleted."))
    }

    pub async fn message_body(&self, id: i64) -> ApiResult<MessageBody> {
        if let Some(body) = self.store.cached_body(id).await? {
            return Ok(body);
        }
        let msg = self.cached(id).await?;
        let provider = self.provider(&msg.summary.account_id).await?;
        let mref = MessageRef { folder_id: msg.summary.folder_id.clone(), remote_id: msg.remote_id.clone() };
        match provider.fetch_body(&mref).await {
            Ok(fetched) => {
                self.store.cache_body(id, &fetched.body, &fetched.inline_images).await?;
                self.store.set_calendar_data(id, fetched.calendar.as_deref().unwrap_or("")).await?;
                let mut changed = false;
                if let Some(files) = &fetched.attachments {
                    changed |= self.store.set_attachments(id, files).await?;
                }
                // The list preview came from a partial download; the full body
                // gives an accurate one.
                let preview = crate::preview::from_body(&fetched.body);
                if !preview.is_empty() && preview != msg.summary.preview {
                    self.store.set_preview(id, &preview).await?;
                    changed = true;
                }
                if changed {
                    self.folder_changed(&msg.summary.account_id, &msg.summary.folder_id);
                }
                Ok(fetched.body)
            }
            Err(e) if mail_error_kind(&e) == Some(ErrorKind::NotFound) => {
                // Not found may not mean gone: a connection can miss mail
                // that only just arrived (seen with Zoho).  Deleting the row
                // here lost such messages for good (sync doesn't fetch them
                // again), so sync the folder: its reconcile drops the row if
                // the server really doesn't have it.
                self.sync.trigger(&msg.summary.account_id, Trigger::Folder(msg.summary.folder_id.clone())).await;
                Err(e.into())
            }
            Err(e) => Err(e.into()),
        }
    }

    pub async fn message_images(&self, id: i64) -> ApiResult<HashMap<String, String>> {
        Ok(self.store.images(id).await?)
    }

    /// The message's attached files (listed once, then cached).
    pub async fn message_attachments(&self, id: i64) -> ApiResult<Vec<MessageAttachment>> {
        if let Some(files) = self.store.cached_attachments(id).await? {
            return Ok(files);
        }
        let msg = self.cached(id).await?;
        if !msg.summary.has_attachments {
            return Ok(Vec::new());
        }
        let provider = self.provider(&msg.summary.account_id).await?;
        let mref = MessageRef { folder_id: msg.summary.folder_id.clone(), remote_id: msg.remote_id };
        let files = provider.list_attachments(&mref).await?;
        if self.store.set_attachments(id, &files).await? {
            self.folder_changed(&msg.summary.account_id, &msg.summary.folder_id);
        }
        Ok(files)
    }

    /// One attached file with its data (downloaded from the server).
    pub async fn attachment_file(&self, message_id: i64, attachment_id: &str) -> ApiResult<FileAttachment> {
        self.check_attachments_allowed().await?;
        let meta = self
            .message_attachments(message_id)
            .await?
            .into_iter()
            .find(|f| f.id == attachment_id)
            .ok_or_else(|| ApiError::not_found("The attachment wasn't found"))?;
        let msg = self.cached(message_id).await?;
        let provider = self.provider(&msg.summary.account_id).await?;
        let mref = MessageRef { folder_id: msg.summary.folder_id, remote_id: msg.remote_id };
        let data = provider.fetch_attachment(&mref, attachment_id).await?;
        Ok(FileAttachment { name: meta.name, content_type: meta.content_type, data })
    }

    /// Download up to `limit` messages older than anything cached in a folder
    /// (beyond the sync window).  They're kept for a day, then pruned like
    /// any other mail outside the window.  Returns how many were added.
    pub async fn load_older(&self, account_id: &str, folder_id: &str, limit: u32) -> ApiResult<u32> {
        let provider = self.provider(account_id).await?;
        let before = self.store.oldest_date(account_id, folder_id).await?.unwrap_or_else(crate::store::now_rfc3339);
        let known: std::collections::HashSet<String> =
            self.store.cached_flags(account_id, folder_id).await?.into_iter().map(|(id, _)| id).collect();
        let older = provider.fetch_older(folder_id, &before, &known, limit.clamp(1, 500)).await?;
        if older.is_empty() {
            return Ok(0);
        }
        let ids: Vec<String> = older.iter().map(|m| m.remote_id.clone()).collect();
        let added = self.store.upsert_remote(account_id, folder_id, &older).await?.len() as u32;
        let until = (chrono::Utc::now() + KEEP_OLDER).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        self.store.keep_until(account_id, folder_id, &ids, &until).await?;
        self.folder_changed(account_id, folder_id);
        Ok(added)
    }

    /// Move a message and return its id in the destination: as the provider
    /// reports it, else found there by Message-ID (IMAP), so the local row
    /// (id, tags, body) can move with it.
    async fn move_tracked(
        &self,
        provider: &Arc<dyn MailProvider>,
        mref: &MessageRef,
        to_folder_id: &str,
        internet_message_id: Option<&str>,
    ) -> ApiResult<Option<String>> {
        let moved = provider.move_message(mref, to_folder_id).await?;
        Ok(self.track_moved(provider, moved, to_folder_id, internet_message_id).await)
    }

    /// The moved message's id in `to_folder_id`: `moved` when the provider
    /// reported it, else found by Message-ID.
    async fn track_moved(
        &self,
        provider: &Arc<dyn MailProvider>,
        moved: Option<String>,
        to_folder_id: &str,
        internet_message_id: Option<&str>,
    ) -> Option<String> {
        if moved.is_some() {
            return moved;
        }
        let mid = internet_message_id?;
        match provider.find_message(to_folder_id, mid).await {
            Ok(found) => found,
            Err(e) => {
                tracing::debug!(error = %format!("{e:#}"), "couldn't find the moved message");
                None
            }
        }
    }

    pub async fn set_flag(&self, id: i64, change: FlagChange) -> ApiResult<()> {
        let msg = self.cached(id).await?;
        self.store.apply_flag_change(id, change).await?;
        if matches!(change, FlagChange::Read(read) if read != msg.summary.is_read) {
            // Unread counts come from the cache: let the sidebar update.
            self.folder_changed(&msg.summary.account_id, &msg.summary.folder_id);
        }
        let provider = self.provider(&msg.summary.account_id).await?;
        let mref = MessageRef { folder_id: msg.summary.folder_id, remote_id: msg.remote_id };
        provider.set_flag(&mref, change).await?;
        Ok(())
    }

    // ── Folder management ────────────────────────────────────────────────────

    // Each holds the account's folder lock from reading the cached list to
    // caching the new one, so a sync can't cache a list from before.

    /// Create a folder under `parent_id` (top level when `None`).  Returns its id.
    pub async fn create_folder(&self, account_id: &str, parent_id: Option<&str>, name: &str) -> ApiResult<String> {
        let name = folder_name(name)?;
        let _lock = self.store.lock_folders(account_id).await;
        let folders = self.store.folders(account_id).await?;
        let parent = parent_id.map(|id| find_folder(&folders, id)).transpose()?;
        check_unique(&folders, parent.map(|p| p.name.as_str()), &name, None)?;
        let provider = self.provider(account_id).await?;
        let id = provider.create_folder(parent_id, &name).await?;
        self.refresh_folders(account_id, &provider, Vec::new()).await;
        Ok(id)
    }

    /// Give a folder a new name.  Returns the cached folders whose ids
    /// changed with it (IMAP: it and its subfolders), already moved in the cache.
    pub async fn rename_folder(&self, account_id: &str, folder_id: &str, name: &str) -> ApiResult<Vec<FolderIdChange>> {
        let name = folder_name(name)?;
        let _lock = self.store.lock_folders(account_id).await;
        let folders = self.store.folders(account_id).await?;
        let folder = editable(&folders, folder_id)?;
        if leaf_name(folder) == name {
            return Ok(Vec::new());
        }
        check_unique(&folders, parent_path(folder), &name, Some(folder_id))?;
        let provider = self.provider(account_id).await?;
        let new_id = provider.rename_folder(folder_id, &name).await?;
        Ok(self.renamed(account_id, &provider, &folders, folder, &new_id).await)
    }

    /// Move a folder (with its subfolders and mail) under `parent_id` (top
    /// level when `None`).  Returns the cached folders whose ids changed.
    pub async fn move_folder(&self, account_id: &str, folder_id: &str, parent_id: Option<&str>) -> ApiResult<Vec<FolderIdChange>> {
        let _lock = self.store.lock_folders(account_id).await;
        let folders = self.store.folders(account_id).await?;
        let folder = editable(&folders, folder_id)?;
        let parent = parent_id.map(|id| find_folder(&folders, id)).transpose()?;
        if parent.is_some_and(|p| p.id == folder.id || is_within(p, folder)) {
            return Err(ApiError::invalid("A folder can't go inside itself"));
        }
        let to = parent.map(|p| p.name.as_str());
        if to == parent_path(folder) {
            return Ok(Vec::new());
        }
        check_unique(&folders, to, leaf_name(folder), Some(folder_id))?;
        let provider = self.provider(account_id).await?;
        let new_id = provider.move_folder(folder_id, parent_id).await?;
        Ok(self.renamed(account_id, &provider, &folders, folder, &new_id).await)
    }

    /// Delete a folder with its subfolders: into Trash where the account
    /// can (see [`MailProvider::delete_folder`]), for good when it's in
    /// Trash already (or there is none).
    pub async fn delete_folder(&self, account_id: &str, folder_id: &str) -> ApiResult<()> {
        let lock = self.store.lock_folders(account_id).await;
        let folders = self.store.folders(account_id).await?;
        let folder = editable(&folders, folder_id)?;
        let trash = folders.iter().find(|f| f.system && f.special_use.as_deref() == Some("Trash"));
        let trash_id = trash.filter(|t| !is_within(folder, t)).map(|t| t.id.clone());
        let provider = self.provider(account_id).await?;
        provider.delete_folder(folder_id, trash_id.as_deref()).await?;
        self.refresh_folders(account_id, &provider, Vec::new()).await;
        drop(lock);
        if let Some(trash_id) = trash_id {
            self.sync.trigger(account_id, Trigger::Folder(trash_id)).await;
        }
        Ok(())
    }

    /// After the server renamed or moved `folder` (now `new_id`): move its
    /// cache along and re-read the list.  The change is made, so failing
    /// here only costs a fresh download.
    async fn renamed(
        &self,
        account_id: &str,
        provider: &Arc<dyn MailProvider>,
        folders: &[Folder],
        folder: &Folder,
        new_id: &str,
    ) -> Vec<FolderIdChange> {
        let changes = id_changes(folders, folder, new_id);
        if let Err(e) = self.store.remap_folder_ids(account_id, &changes).await {
            tracing::warn!(error = %format!("{e:#}"), "couldn't move the renamed folder's cache");
        }
        self.refresh_folders(account_id, provider, changes.clone()).await;
        changes
    }

    /// Re-read the folder list after changing it and tell the UI (with the
    /// ids that changed).  The change is made, so a failure here only
    /// leaves the list to the next sync.
    async fn refresh_folders(&self, account_id: &str, provider: &Arc<dyn MailProvider>, renamed: Vec<FolderIdChange>) {
        let refreshed = match provider.list_folders().await {
            Ok(list) => self.store.replace_folders(account_id, &list).await.map(drop),
            Err(e) => Err(e),
        };
        if let Err(e) = refreshed {
            tracing::warn!(error = %format!("{e:#}"), "couldn't re-read the folder list");
            self.sync.trigger(account_id, Trigger::All).await;
        }
        self.events.emit(CoreEvent::FoldersChanged { account_id: account_id.to_string(), renamed });
    }

    /// Mark everything in a folder read: the cache (and its unread badge)
    /// at once, then the server in the background, which can take long
    /// (Outlook sets each message on its own).  Progress and the outcome
    /// arrive as [`CoreEvent::MarkReadProgress`]; [`Self::stop_mark_folder_read`]
    /// ends it early.  A folder already being marked isn't started again.
    pub async fn mark_folder_read(&self, account_id: &str, folder_id: &str) -> ApiResult<()> {
        self.store.mark_folder_read(account_id, folder_id).await?;
        self.store.set_folder_unread(account_id, folder_id, 0).await?;
        self.folder_changed(account_id, folder_id);
        let provider = self.provider(account_id).await?;

        let key = (account_id.to_string(), folder_id.to_string());
        let job = Arc::new(ReadJob::new(self.events.clone(), account_id, folder_id));
        {
            let mut jobs = self.read_jobs.lock().unwrap();
            if jobs.contains_key(&key) {
                return Ok(());
            }
            jobs.insert(key.clone(), job.clone());
        }
        job.report(0, 0);
        let (store, jobs) = (self.store.clone(), self.read_jobs.clone());
        tokio::spawn(async move {
            let result = provider.mark_folder_read(&key.1, job.as_ref()).await;
            jobs.lock().unwrap().remove(&key);
            if result.is_ok() && !job.stopped() {
                // The server's count is 0 now too (until the next sync says otherwise).
                if let Err(e) = store.set_folder_unread(&key.0, &key.1, 0).await {
                    tracing::debug!(error = %e, "couldn't reset the folder's unread count");
                }
            }
            if let Err(e) = &result {
                tracing::warn!(folder = %key.1, error = %format!("{e:#}"), "mark all as read failed");
            }
            job.finish(result.err().map(|e| ApiError::from(e).message));
        });
        Ok(())
    }

    /// Stop marking a folder read (what's done stays done).
    pub fn stop_mark_folder_read(&self, account_id: &str, folder_id: &str) {
        let key = (account_id.to_string(), folder_id.to_string());
        if let Some(job) = self.read_jobs.lock().unwrap().get(&key) {
            job.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Move to Trash, or delete permanently when already in Trash (or there is
    /// none).  Returns what's needed to undo a move to Trash.
    pub async fn delete_message(&self, id: i64) -> ApiResult<Option<DeletedMessage>> {
        let msg = self.cached(id).await?;
        let account_id = msg.summary.account_id.clone();
        let provider = self.provider(&account_id).await?;
        let mref = MessageRef { folder_id: msg.summary.folder_id.clone(), remote_id: msg.remote_id.clone() };
        let trash = self.store.folder_by_special_use(&account_id, "Trash").await?;

        let Some(trash) = trash.filter(|t| t.id != mref.folder_id) else {
            provider.delete_permanently(&mref).await?;
            self.store.delete_message(id).await?;
            self.folder_changed(&account_id, &mref.folder_id);
            return Ok(None);
        };

        let moved_id = self.move_tracked(&provider, &mref, &trash.id, msg.summary.internet_message_id.as_deref()).await?;
        // Keep the row (id, tags, body) when we know where it went.
        let kept = match &moved_id {
            Some(remote_id) => self.store.move_local(id, &trash.id, remote_id).await.is_ok(),
            None => false,
        };
        if !kept {
            self.store.delete_message(id).await?;
        }
        self.folder_changed(&account_id, &mref.folder_id);
        self.folder_changed(&account_id, &trash.id);
        self.sync.trigger(&account_id, Trigger::Folder(trash.id.clone())).await;
        Ok(Some(DeletedMessage {
            account_id,
            folder_id: mref.folder_id,
            trash_folder_id: trash.id,
            message_id: kept.then_some(id),
            internet_message_id: msg.summary.internet_message_id,
        }))
    }

    /// Report a message as junk or phishing (it moves to Junk) or as not junk
    /// (it moves to the Inbox).  Returns what `undo_delete` needs to move it
    /// back, or `None` when it didn't move.
    pub async fn report_message(&self, id: i64, kind: ReportKind) -> ApiResult<Option<DeletedMessage>> {
        let msg = self.cached(id).await?;
        let account_id = msg.summary.account_id.clone();
        let provider = self.provider(&account_id).await?;
        let mref = MessageRef { folder_id: msg.summary.folder_id.clone(), remote_id: msg.remote_id.clone() };
        let (special, missing) = match kind {
            ReportKind::Junk | ReportKind::Phishing => ("Junk", "This account has no Junk folder."),
            ReportKind::NotJunk => ("Inbox", "This account has no Inbox."),
        };
        let dest = self.store.folder_by_special_use(&account_id, special).await?.ok_or_else(|| ApiError::invalid(missing))?;
        // Forward first: if that fails nothing has moved, so it can be retried.
        if kind == ReportKind::Phishing {
            if let Some(to) = self.phishing_report_address(&account_id).await? {
                self.forward_phishing(&provider, &msg, &mref, &to).await?;
            }
        }

        let reported = provider.report_message(&mref, kind, &dest.id).await?;
        if reported.folder_id == mref.folder_id {
            return Ok(None);
        }
        // Graph may file it somewhere else (e.g. phishing in Deleted Items).
        let known = self.store.folders(&account_id).await?.iter().any(|f| f.id == reported.folder_id);
        let mid = msg.summary.internet_message_id.as_deref();
        let moved_id = match known {
            true => self.track_moved(&provider, reported.remote_id, &reported.folder_id, mid).await,
            false => None,
        };
        let kept = match &moved_id {
            Some(remote_id) => self.store.move_local(id, &reported.folder_id, remote_id).await.is_ok(),
            None => false,
        };
        if !kept {
            self.store.delete_message(id).await?;
        }
        self.folder_changed(&account_id, &mref.folder_id);
        if !known {
            self.sync.trigger(&account_id, Trigger::All).await;
            return Ok(None);
        }
        self.folder_changed(&account_id, &reported.folder_id);
        self.sync.trigger(&account_id, Trigger::Folder(reported.folder_id.clone())).await;
        Ok(Some(DeletedMessage {
            account_id,
            folder_id: mref.folder_id,
            trash_folder_id: reported.folder_id,
            message_id: kept.then_some(id),
            internet_message_id: msg.summary.internet_message_id,
        }))
    }

    /// How new mail in `account_id` is announced (Settings → Notifications),
    /// or `None` when it isn't: turned off everywhere or for this account.
    pub async fn new_mail_notice(&self, account_id: &str) -> ApiResult<Option<MailNotice>> {
        let settings = self.store.pref(PREF_SETTINGS).await?;
        Ok(mail_notice(settings.as_ref().unwrap_or(&serde_json::Value::Null), account_id))
    }

    /// Whether new mail in `account_id` counts toward the tray icon's dot
    /// (Settings → Notifications → Accounts), whether or not notifications
    /// are shown.
    pub async fn account_notifies(&self, account_id: &str) -> ApiResult<bool> {
        let settings = self.store.pref(PREF_SETTINGS).await?;
        Ok(account_notifies(settings.as_ref().unwrap_or(&serde_json::Value::Null), account_id))
    }

    /// Settings → account → Phishing reports: the address (or addresses)
    /// phishing reports are also forwarded to.
    async fn phishing_report_address(&self, account_id: &str) -> ApiResult<Option<String>> {
        let settings = self.store.pref(PREF_SETTINGS).await?;
        let Some(to) = settings.as_ref().and_then(|s| report_address(s, account_id)) else { return Ok(None) };
        let parsed = parse_addresses(&to);
        if parsed.is_empty() || parsed.iter().any(|(_, addr)| !addr.contains('@')) {
            return Err(ApiError::invalid(format!(
                "\"{to}\" isn't an email address. Fix it in Settings → this account → Phishing reports."
            )));
        }
        Ok(Some(to))
    }

    /// Send the original, attached, to the phishing report address.
    async fn forward_phishing(
        &self,
        provider: &Arc<dyn MailProvider>,
        msg: &CachedMessage,
        mref: &MessageRef,
        to: &str,
    ) -> ApiResult<()> {
        let account = self.account(&msg.summary.account_id).await?;
        let forward = async {
            let raw = provider.fetch_raw(mref).await?;
            provider.send(&phishing_report(&account, &msg.summary, to, raw), None).await
        };
        if let Err(e) = forward.await {
            let e = ApiError::from(e);
            return Err(ApiError { message: format!("Couldn't forward it to {to}: {}", e.message), ..e });
        }
        if let Some(sent) = self.store.folder_by_special_use(&account.id, "Sent").await? {
            self.sync.trigger(&account.id, Trigger::Folder(sent.id)).await;
        }
        Ok(())
    }

    /// Move a deleted message back from Trash to where it was.
    pub async fn undo_delete(&self, deleted: DeletedMessage) -> ApiResult<()> {
        let provider = self.provider(&deleted.account_id).await?;
        let gone = || ApiError::not_found("The message is no longer where it was moved to.");

        // The row moved with it: move it back the same way.
        if let Some(id) = deleted.message_id {
            let msg = self.store.message(id).await?.filter(|m| m.summary.folder_id == deleted.trash_folder_id);
            if let Some(msg) = msg {
                let mref = MessageRef { folder_id: deleted.trash_folder_id.clone(), remote_id: msg.remote_id };
                let mid = msg.summary.internet_message_id.as_deref();
                match self.move_tracked(&provider, &mref, &deleted.folder_id, mid).await? {
                    Some(remote_id) => self.store.move_local(id, &deleted.folder_id, &remote_id).await?,
                    None => self.store.delete_message(id).await?,
                }
                self.folder_changed(&deleted.account_id, &deleted.folder_id);
                self.folder_changed(&deleted.account_id, &deleted.trash_folder_id);
                self.sync.trigger(&deleted.account_id, Trigger::Folder(deleted.folder_id)).await;
                return Ok(());
            }
        }

        // Otherwise find it in Trash by Message-ID; it re-syncs under a new id.
        let mid = deleted.internet_message_id.as_deref().ok_or_else(gone)?;
        let remote_id = provider.find_message(&deleted.trash_folder_id, mid).await?.ok_or_else(gone)?;
        let mref = MessageRef { folder_id: deleted.trash_folder_id.clone(), remote_id };
        provider.move_message(&mref, &deleted.folder_id).await?;
        for folder in [&deleted.folder_id, &deleted.trash_folder_id] {
            self.sync.trigger(&deleted.account_id, Trigger::Folder(folder.clone())).await;
        }
        Ok(())
    }

    pub async fn clear_body_cache(&self, account_id: &str) -> ApiResult<()> {
        Ok(self.store.clear_body_cache(account_id).await?)
    }

    fn folder_changed(&self, account_id: &str, folder_id: &str) {
        self.events.emit(CoreEvent::FolderChanged {
            account_id:   account_id.to_string(),
            folder_id:    folder_id.to_string(),
            new_messages: 0,
        });
    }

    // ── Drafts and sending ───────────────────────────────────────────────────

    /// The account's drafts.  Ones sent or deleted in another app since
    /// (Outlook: their server copy moved out of Drafts) are dropped first.
    pub async fn drafts(&self, account_id: &str) -> ApiResult<Vec<Draft>> {
        if self.account(account_id).await?.provider == ProviderKind::Outlook {
            for id in self.store.drafts_gone_from_server(account_id).await? {
                tracing::info!(draft_id = %id, "draft sent or deleted elsewhere; removing it here");
                self.store.delete_draft(account_id, &id).await?;
            }
        }
        Ok(self.store.drafts(account_id).await?)
    }

    /// Save locally; with `upload`, then to the server's Drafts folder.
    /// True once the server has it; false when it's only saved here (not
    /// uploaded, no recipient or subject yet, no Drafts folder, or the upload
    /// failed: the next save tries again).
    pub async fn save_draft(&self, draft: DraftInput, upload: bool) -> ApiResult<bool> {
        // Switched to sending from another account: drop the old server copy.
        if let Some((old_account, old_remote)) = self.store.draft_owner(&draft.id).await? {
            if old_account != draft.account_id {
                self.delete_server_draft(&old_account, &draft.id, old_remote).await;
            }
        }
        self.store.upsert_draft(&draft).await?;
        if !upload || draft.to_address.trim().is_empty() || draft.subject.trim().is_empty() {
            return Ok(false);
        }
        let account = self.account(&draft.account_id).await?;
        let Some(drafts_folder) = self.store.folder_by_special_use(&account.id, "Drafts").await? else {
            return Ok(false);
        };
        let provider = self.provider(&account.id).await?;
        let body_text = if draft.body_text.trim().is_empty() { "(draft)".to_string() } else { draft.body_text.clone() };
        let mut message = OutgoingMessage {
            from_name: account.display_name,
            from_address: account.email,
            to_address: draft.to_address,
            cc_address: draft.cc_address,
            bcc_address: draft.bcc_address,
            subject: draft.subject,
            body_html: draft.body_html,
            body_text,
            in_reply_to: draft.in_reply_to,
            attachments: self.store.draft_files(&draft.id).await?,
            ..OutgoingMessage::default()
        };
        self.quote_original(draft.reply_to_id, &mut message).await;
        crate::inline::extract_data_images(&mut message);
        let (draft_id, store, lock) = (draft.id, self.store.clone(), self.draft_uploads.clone());
        // Its own task, so it finishes even if the app stops waiting for it.
        let upload = tokio::spawn(async move {
            let _guard = lock.lock().await;
            let result = async {
                // Sent, being sent or discarded while waiting: nothing to upload.
                let Some(remote_id) = store.draft_remote_id(&draft_id).await? else { return Ok(false) };
                if store.draft_sending(&draft_id).await? {
                    return Ok(false);
                }
                let saved = provider.save_draft(&drafts_folder.id, &draft_id, remote_id.as_deref(), &message).await?;
                match saved {
                    Some(saved) => {
                        if !store.set_draft_remote_id(&draft_id, &saved).await? {
                            // Discarded during the upload: remove the copy we just made.
                            let mref = MessageRef { folder_id: drafts_folder.id.clone(), remote_id: saved };
                            provider.delete_permanently(&mref).await?;
                            return Ok(false);
                        }
                    }
                    // The old copy was replaced by one whose id isn't known.
                    None => store.clear_draft_remote_id(&draft_id).await?,
                }
                anyhow::Ok(true)
            }
            .await;
            result.unwrap_or_else(|e| {
                tracing::warn!(draft_id, error = %format!("{e:#}"), "server draft upload failed");
                false
            })
        });
        Ok(upload.await.unwrap_or(false))
    }

    /// Edit a draft saved elsewhere (another device or app): it becomes a
    /// local draft whose server copy is that message, so saving and sending
    /// update it instead of adding another.  Its body is kept whole (a reply's
    /// quote included, so it isn't quoted again), with its inline images and
    /// files.  A draft already taken over is returned as it is.
    pub async fn edit_server_draft(&self, message_id: i64) -> ApiResult<Draft> {
        let msg = self.cached(message_id).await?;
        let account_id = msg.summary.account_id.clone();
        let drafts_folder = self.store.folder_by_special_use(&account_id, "Drafts").await?;
        if drafts_folder.as_ref().map(|f| &f.id) != Some(&msg.summary.folder_id) {
            return Err(ApiError::invalid("Only messages in Drafts can be edited."));
        }
        let draft_id = match self.store.draft_with_remote(&account_id, &msg.remote_id).await? {
            Some(id) => id,
            None => self.take_over_draft(message_id, &msg).await?,
        };
        self.store
            .drafts(&account_id)
            .await?
            .into_iter()
            .find(|d| d.id == draft_id)
            .ok_or_else(|| ApiError::not_found("Draft not found"))
    }

    async fn take_over_draft(&self, message_id: i64, msg: &CachedMessage) -> ApiResult<String> {
        let m = &msg.summary;
        let body = self.message_body(message_id).await?;
        let images = self.store.images(message_id).await.unwrap_or_default();
        let mut html = body.html.map(|h| crate::inline::embed_cid_images(&h, &images));
        let mut text = body.text.clone().or_else(|| html.as_deref().map(crate::preview::html_to_text)).unwrap_or_default();
        // The message it answers: the newest one before it in its conversation.
        let answers = match &m.conversation_id {
            Some(conversation) => self
                .store
                .conversation(&m.account_id, conversation)
                .await?
                .into_iter()
                .find(|o| o.date <= m.date && o.internet_message_id.is_some()),
            None => None,
        };
        // A reply quoting that message (as Tokushi and Outlook quote) keeps
        // only its own text, and is placed under the message like a reply
        // written here: the quote shows read-only below the editor, with the
        // conversation's earlier messages, and is added again when sending.
        // Forwards, and other clients' quotes, stay in the body.
        let forward = m.subject.trim_start().to_ascii_lowercase().starts_with("fw");
        let (mut reply_to_id, mut folder_id) = (None, None);
        if let (Some(original), Some(full), false) = (&answers, &html, forward) {
            if let Some(own) = crate::reply::without_quote(full, original) {
                text = crate::preview::html_to_text(&own);
                html = Some(own);
                reply_to_id = Some(original.id);
                folder_id = Some(original.folder_id.clone());
            }
        }
        let in_reply_to = answers.and_then(|o| o.internet_message_id);
        let id = uuid::Uuid::new_v4().to_string();
        self.store
            .upsert_draft(&DraftInput {
                id: id.clone(),
                account_id: m.account_id.clone(),
                reply_to_id,
                folder_id,
                to_address: m.to_addresses.clone(),
                cc_address: m.cc_addresses.clone(),
                bcc_address: String::new(),
                subject: m.subject.clone(),
                is_html_capable: html.is_some(),
                body_html: html,
                body_text: text,
                in_reply_to,
            })
            .await?;
        // Its files come along, or the next save would drop them from the server copy.
        if m.has_attachments {
            let copied = async {
                let provider = self.provider(&m.account_id).await?;
                let mref = MessageRef { folder_id: m.folder_id.clone(), remote_id: msg.remote_id.clone() };
                for file in provider.fetch_attachments(&mref).await? {
                    self.store.add_draft_attachment(&id, &file).await?;
                }
                ApiResult::Ok(())
            };
            if let Err(e) = copied.await {
                let _ = self.store.delete_draft(&m.account_id, &id).await;
                return Err(e);
            }
        }
        self.store.set_draft_remote_id(&id, &msg.remote_id).await?;
        Ok(id)
    }

    /// Attach a file (base64 data) to a draft.
    pub async fn add_draft_attachment(
        &self,
        draft_id: &str,
        name: &str,
        content_type: &str,
        data_base64: &str,
    ) -> ApiResult<DraftAttachment> {
        use base64::Engine;
        let data = base64::engine::general_purpose::STANDARD
            .decode(data_base64.trim())
            .map_err(|_| ApiError::invalid("The file couldn't be read"))?;
        let content_type = if content_type.trim().is_empty() { "application/octet-stream" } else { content_type };
        let file = FileAttachment { name: name.to_string(), content_type: content_type.to_string(), data };
        self.add_draft_file(draft_id, file).await
    }

    /// Attach a file read on this side (dropped from the file manager).
    pub async fn add_draft_file(&self, draft_id: &str, file: FileAttachment) -> ApiResult<DraftAttachment> {
        Ok(self.store.add_draft_attachment(draft_id, &file).await?)
    }

    pub async fn remove_draft_attachment(&self, id: &str) -> ApiResult<()> {
        Ok(self.store.remove_draft_attachment(id).await?)
    }

    /// Attach a message's files to a draft that forwards it.
    pub async fn forward_attachments(&self, message_id: i64, draft_id: &str) -> ApiResult<Vec<DraftAttachment>> {
        self.check_attachments_allowed().await?;
        let msg = self.cached(message_id).await?;
        let provider = self.provider(&msg.summary.account_id).await?;
        let mref = MessageRef { folder_id: msg.summary.folder_id, remote_id: msg.remote_id };
        let mut added = Vec::new();
        for file in provider.fetch_attachments(&mref).await? {
            added.push(self.store.add_draft_attachment(draft_id, &file).await?);
        }
        Ok(added)
    }

    /// Close a draft (saved, out of the draft bar) or open it again.
    pub async fn set_draft_closed(&self, id: &str, closed: bool) -> ApiResult<()> {
        Ok(self.store.set_draft_closed(id, closed).await?)
    }

    /// Discard a draft, including its server copy.
    pub async fn delete_draft(&self, account_id: &str, id: &str) -> ApiResult<()> {
        let remote_id = self.store.draft_remote_id(id).await?.flatten();
        self.store.delete_draft(account_id, id).await?;
        self.delete_server_draft(account_id, id, remote_id).await;
        Ok(())
    }

    /// Delete a draft as Outlook does: its server copy moves to Trash
    /// (Deleted Items) and the local draft goes, but its files stay until
    /// the next start so [`Self::restore_draft`] brings it back whole.  An
    /// account without Trash deletes the server copy.  If the move fails,
    /// nothing is deleted.
    pub async fn trash_draft(&self, account_id: &str, id: &str) -> ApiResult<TrashedDraft> {
        let mut trashed =
            TrashedDraft { account_id: account_id.into(), draft_id: id.into(), trash_folder_id: None, remote_id: None };
        let drafts = self.store.folder_by_special_use(account_id, "Drafts").await?;
        let trash = self.store.folder_by_special_use(account_id, "Trash").await?;
        let (Some(drafts), Some(trash)) = (drafts, trash) else {
            // Nowhere to move it: gone for good, as before.
            let remote_id = self.store.draft_remote_id(id).await?.flatten();
            self.store.delete_draft_keeping_files(account_id, id).await?;
            self.delete_server_draft(account_id, id, remote_id).await;
            return Ok(trashed);
        };
        let provider = self.provider(account_id).await?;
        {
            // After any upload of it in progress.
            let _guard = self.draft_uploads.lock().await;
            let remote_id = self.store.draft_remote_id(id).await?.flatten();
            let moved = provider.trash_draft(&drafts.id, &trash.id, id, remote_id.as_deref()).await?;
            self.store.delete_draft_keeping_files(account_id, id).await?;
            // The cached copy moves with it (so it isn't taken for a draft
            // saved elsewhere, and Undo finds it).
            if let (Some(old), Some(new)) = (&remote_id, &moved) {
                if let Some(cached) = self.store.message_in_folder(account_id, &drafts.id, old).await? {
                    self.store.move_local(cached, &trash.id, new).await?;
                }
            }
            trashed.trash_folder_id = Some(trash.id.clone());
            trashed.remote_id = moved;
        }
        for folder in [&drafts.id, &trash.id] {
            self.folder_changed(account_id, folder);
            self.sync.trigger(account_id, Trigger::Folder(folder.clone())).await;
        }
        Ok(trashed)
    }

    /// Undo [`Self::trash_draft`]: the draft is saved again as `draft` (its
    /// files are still here) and its server copy moves back to Drafts.  If
    /// that copy can't be moved back, the next save makes a new one.
    pub async fn restore_draft(&self, draft: DraftInput, trashed: TrashedDraft) -> ApiResult<Draft> {
        let account_id = draft.account_id.clone();
        let id = draft.id.clone();
        self.store.upsert_draft(&draft).await?;
        let drafts = self.store.folder_by_special_use(&account_id, "Drafts").await?;
        if let (Some(trash), Some(drafts)) = (&trashed.trash_folder_id, &drafts) {
            let provider = self.provider(&account_id).await?;
            {
                let _guard = self.draft_uploads.lock().await;
                match provider.untrash_draft(trash, &drafts.id, &id, trashed.remote_id.as_deref()).await {
                    Ok(back) => {
                        if let Some(new) = &back {
                            self.store.set_draft_remote_id(&id, new).await?;
                        }
                        if let (Some(old), Some(new)) = (&trashed.remote_id, &back) {
                            if let Some(cached) = self.store.message_in_folder(&account_id, trash, old).await? {
                                self.store.move_local(cached, &drafts.id, new).await?;
                            }
                        }
                    }
                    Err(e) => tracing::warn!(error = %format!("{e:#}"), "couldn't move a deleted draft back to Drafts"),
                }
            }
            for folder in [&drafts.id, trash] {
                self.folder_changed(&account_id, folder);
                self.sync.trigger(&account_id, Trigger::Folder(folder.clone())).await;
            }
        }
        self.store
            .drafts(&account_id)
            .await?
            .into_iter()
            .find(|d| d.id == id)
            .ok_or_else(|| ApiError::not_found("Draft not found"))
    }

    /// Delete a draft's server copy in the background (best effort), after
    /// any upload of it in progress.
    async fn delete_server_draft(&self, account_id: &str, draft_id: &str, remote_id: Option<String>) {
        let Ok(Some(drafts_folder)) = self.store.folder_by_special_use(account_id, "Drafts").await else { return };
        let Ok(provider) = self.provider(account_id).await else { return };
        let (draft_id, lock) = (draft_id.to_string(), self.draft_uploads.clone());
        tokio::spawn(async move {
            let _guard = lock.lock().await;
            if let Err(e) = provider.discard_draft(&drafts_folder.id, &draft_id, remote_id.as_deref()).await {
                tracing::warn!(error = %format!("{e:#}"), "couldn't delete the server copy of a draft");
            }
        });
    }

    /// What a reply to this message will quote (see `quote_original`).
    pub async fn reply_quote(&self, id: i64) -> ApiResult<String> {
        let original = self.cached(id).await?;
        let body = self.message_body(id).await?;
        Ok(crate::reply::quote_preview(&original.summary, &body))
    }

    /// Quote the message a reply answers below the reply (best effort: a
    /// reply whose original is gone is sent without it).
    async fn quote_original(&self, reply_to_id: Option<i64>, message: &mut OutgoingMessage) {
        let Some(id) = reply_to_id else { return };
        let original = match self.store.message(id).await {
            Ok(Some(m)) => m,
            Ok(None) => return,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "couldn't read the original of a reply");
                return;
            }
        };
        let body = match self.message_body(id).await {
            Ok(body) => body,
            Err(e) => {
                tracing::warn!(error = %e.message, "couldn't load the original of a reply; sending without it");
                return;
            }
        };
        let images = self.store.images(id).await.unwrap_or_default();
        crate::reply::quote_original(message, &original.summary, &body, &images);
    }

    // ── Preferences and tags ─────────────────────────────────────────────────

    /// Refuse to hand out received files while Settings → Reading → Block
    /// attachments is on.  The setting lives in the frontend's `settings`
    /// pref; an unreadable pref counts as blocked.
    async fn check_attachments_allowed(&self) -> ApiResult<()> {
        let blocked = match self.store.pref(PREF_SETTINGS).await {
            Ok(settings) => settings.as_ref().is_some_and(blocks_attachments),
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "couldn't read settings; treating attachments as blocked");
                true
            }
        };
        if blocked {
            return Err(ApiError::invalid(
                "Attachments are blocked. Turn off Block attachments in Settings → Reading to open them.",
            ));
        }
        Ok(())
    }

    pub async fn prefs(&self) -> ApiResult<HashMap<String, serde_json::Value>> {
        Ok(self.store.prefs().await?)
    }

    pub async fn set_pref(&self, key: &str, value: &serde_json::Value) -> ApiResult<()> {
        Ok(self.store.set_pref(key, value).await?)
    }

    pub async fn tags(&self) -> ApiResult<Vec<MessageTags>> {
        Ok(self.store.all_tags().await?)
    }

    /// Replace a message's tags locally, and on the server when the provider
    /// has tags (Graph categories).
    pub async fn set_tags(&self, message_id: i64, tags: &[String]) -> ApiResult<()> {
        self.store.set_tags(message_id, tags).await?;
        let Some(msg) = self.store.message(message_id).await? else { return Ok(()) };
        let provider = self.provider(&msg.summary.account_id).await?;
        let mref = MessageRef { folder_id: msg.summary.folder_id, remote_id: msg.remote_id };
        provider.set_tags(&mref, tags).await?;
        Ok(())
    }

    /// The account's tag list from the server (empty when the provider has
    /// none or access wasn't granted).
    pub async fn tag_definitions(&self, account_id: &str) -> ApiResult<Vec<TagDefinition>> {
        let provider = self.provider(account_id).await?;
        match provider.tag_definitions().await {
            Ok(defs) => Ok(defs.unwrap_or_default()),
            Err(e) => {
                tracing::info!(error = %format!("{e:#}"), "couldn't load the account's tag list");
                Ok(Vec::new())
            }
        }
    }

    /// Add a tag to the account's server-side tag list (best effort).
    pub async fn create_tag_definition(&self, account_id: &str, tag: TagDefinition) -> ApiResult<()> {
        let provider = self.provider(account_id).await?;
        if let Err(e) = provider.create_tag_definition(&tag).await {
            tracing::info!(error = %format!("{e:#}"), tag = %tag.name, "couldn't add the tag on the server");
        }
        Ok(())
    }

    /// Change a tag's colour in the account's server-side tag list (Outlook
    /// categories); a no-op for accounts whose tags are only local.
    pub async fn update_tag_definition(&self, account_id: &str, tag: TagDefinition) -> ApiResult<()> {
        let provider = self.provider(account_id).await?;
        Ok(provider.update_tag_definition(&tag).await?)
    }
}

/// The frontend's settings blob (`src/lib/stores/settings.svelte.ts`).
const PREF_SETTINGS: &str = "settings";

/// `accounts.<id>.phishingReportTo` in the settings blob, if set.
fn report_address(settings: &serde_json::Value, account_id: &str) -> Option<String> {
    let to = settings.get("accounts")?.get(account_id)?.get("phishingReportTo")?.as_str()?.trim();
    (!to.is_empty()).then(|| to.to_string())
}

/// A phishing report: a short note naming the message, with the original
/// attached as `message/rfc822` (what security teams' tools read).
fn phishing_report(account: &Account, m: &MessageSummary, to: &str, raw: Vec<u8>) -> OutgoingMessage {
    let subject = match m.subject.trim() {
        "" => "(no subject)",
        s => s,
    };
    let sender = format_addresses([(m.from_name.as_str(), m.from_address.as_str())]);
    OutgoingMessage {
        from_name: account.display_name.clone(),
        from_address: account.email.clone(),
        to_address: to.to_string(),
        subject: format!("Phishing report: {subject}"),
        body_text: format!(
            "I reported this message as phishing. The original is attached.\n\nFrom: {sender}\nSubject: {subject}\nDate: {}\n",
            m.date
        ),
        attachments: vec![FileAttachment { name: eml_name(subject), content_type: "message/rfc822".into(), data: raw }],
        ..OutgoingMessage::default()
    }
}

/// File name for an attached message: its subject without characters file
/// systems refuse, shortened.
fn eml_name(subject: &str) -> String {
    let clean: String =
        subject.chars().map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { '_' } else { c }).collect();
    let short: String = clean.trim().trim_matches('.').chars().take(80).collect();
    match short.trim() {
        "" => "message.eml".into(),
        name => format!("{name}.eml"),
    }
}

// ── Folder paths (display names, split on the delimiter) ─────────────────────

/// `(parent path, own name)`.
fn split_path(f: &Folder) -> (Option<&str>, &str) {
    match f.delimiter.as_deref().filter(|d| !d.is_empty()).and_then(|d| f.name.rsplit_once(d)) {
        Some((parent, leaf)) => (Some(parent), leaf),
        None => (None, f.name.as_str()),
    }
}

fn leaf_name(f: &Folder) -> &str {
    split_path(f).1
}

fn parent_path(f: &Folder) -> Option<&str> {
    split_path(f).0
}

/// `inner` is somewhere below `outer`.
fn is_within(inner: &Folder, outer: &Folder) -> bool {
    outer.delimiter.as_deref().filter(|d| !d.is_empty()).is_some_and(|d| {
        inner.name.strip_prefix(outer.name.as_str()).is_some_and(|rest| rest.starts_with(d))
    })
}

fn find_folder<'a>(folders: &'a [Folder], id: &str) -> ApiResult<&'a Folder> {
    folders
        .iter()
        .find(|f| f.id == id)
        .ok_or_else(|| ApiError::not_found("The folder wasn't found. It may have been deleted."))
}

/// A folder the user may rename, move or delete: not a built-in one, nor
/// one with a built-in folder inside (e.g. a server's `Old/Trash`).
fn editable<'a>(folders: &'a [Folder], id: &str) -> ApiResult<&'a Folder> {
    let folder = find_folder(folders, id)?;
    if folder.system {
        return Err(ApiError::invalid(format!(
            "{} is a built-in folder, so it can't be renamed, moved or deleted",
            leaf_name(folder)
        )));
    }
    if let Some(inside) = folders.iter().find(|f| f.system && is_within(f, folder)) {
        return Err(ApiError::invalid(format!(
            "{} holds the built-in folder {}, so it can't be renamed, moved or deleted",
            leaf_name(folder),
            leaf_name(inside)
        )));
    }
    Ok(folder)
}

/// A folder name as typed: trimmed, not empty, one line.
fn folder_name(name: &str) -> ApiResult<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ApiError::invalid("Type a name for the folder"));
    }
    if name.chars().any(char::is_control) {
        return Err(ApiError::invalid("Folder names can't contain line breaks or tabs"));
    }
    if name.chars().count() > 200 {
        return Err(ApiError::invalid("That name is too long"));
    }
    Ok(name.to_string())
}

/// Refuse a name another folder in the same place already has (in any case).
fn check_unique(folders: &[Folder], parent: Option<&str>, name: &str, except: Option<&str>) -> ApiResult<()> {
    let lower = name.to_lowercase();
    let taken = folders
        .iter()
        .any(|f| Some(f.id.as_str()) != except && parent_path(f) == parent && leaf_name(f).to_lowercase() == lower);
    if taken {
        return Err(ApiError::invalid(format!("There's already a folder called \"{name}\" there")));
    }
    Ok(())
}

/// The cached folders whose ids change when `folder` gets `new_id`: it and,
/// where ids are paths (IMAP), everything below it.
fn id_changes(folders: &[Folder], folder: &Folder, new_id: &str) -> Vec<FolderIdChange> {
    if new_id == folder.id {
        return Vec::new();
    }
    let delimiter = folder.delimiter.as_deref().unwrap_or_default();
    folders
        .iter()
        .filter_map(|f| {
            let rest = f.id.strip_prefix(folder.id.as_str())?;
            let below = !delimiter.is_empty() && rest.starts_with(delimiter);
            (rest.is_empty() || below).then(|| FolderIdChange { from: f.id.clone(), to: format!("{new_id}{rest}") })
        })
        .collect()
}

/// What a new-mail notification shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeContent {
    /// Sender, subject and preview.
    Full,
    /// Sender and subject.
    Subject,
    /// Only that mail arrived, and how much.
    Count,
}

/// How to handle arrivals on desktops that can detect an absent user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AwayNotifications {
    Summary,
    Skip,
    Usual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MailNotice {
    pub content: NoticeContent,
    pub away:    AwayNotifications,
}

/// Global new-mail settings and the account's opt-out.
fn mail_notice(settings: &serde_json::Value, account_id: &str) -> Option<MailNotice> {
    let on = settings.pointer("/general/notifyNewMail").and_then(serde_json::Value::as_bool).unwrap_or(true);
    if !on || !account_notifies(settings, account_id) {
        return None;
    }
    let content = match settings.pointer("/general/notificationPreview").and_then(serde_json::Value::as_str) {
        Some("subject") => NoticeContent::Subject,
        Some("count") => NoticeContent::Count,
        _ => NoticeContent::Full,
    };
    let away = match settings.pointer("/general/awayNotifications").and_then(serde_json::Value::as_str) {
        Some("skip") => AwayNotifications::Skip,
        Some("usual") => AwayNotifications::Usual,
        _ => AwayNotifications::Summary,
    };
    Some(MailNotice { content, away })
}

/// `accounts.<id>.notify` in the settings blob (on unless turned off).
fn account_notifies(settings: &serde_json::Value, account_id: &str) -> bool {
    let account = settings.get("accounts").and_then(|a| a.get(account_id));
    account.and_then(|a| a.get("notify")).and_then(serde_json::Value::as_bool).unwrap_or(true)
}

#[cfg(test)]
mod notice_tests {
    use super::{account_notifies, mail_notice, AwayNotifications, MailNotice, NoticeContent};
    use serde_json::json;

    #[test]
    fn reads_the_settings_blob() {
        let default = MailNotice { content: NoticeContent::Full, away: AwayNotifications::Summary };
        assert_eq!(mail_notice(&json!({}), "a"), Some(default), "on by default");
        assert_eq!(mail_notice(&json!({ "general": { "notifyNewMail": false } }), "a"), None);
        let blob = json!({
            "general": { "notificationPreview": "count", "awayNotifications": "skip" },
            "accounts": { "a": { "notify": false }, "b": { "signature": "" } },
        });
        let skip = MailNotice { content: NoticeContent::Count, away: AwayNotifications::Skip };
        assert_eq!(mail_notice(&blob, "a"), None, "turned off for this account");
        assert_eq!(mail_notice(&blob, "b"), Some(skip));
        assert_eq!(mail_notice(&blob, "c"), Some(skip), "accounts without settings");
        let usual = json!({ "general": { "awayNotifications": "usual" } });
        assert_eq!(mail_notice(&usual, "b"), Some(MailNotice { away: AwayNotifications::Usual, ..default }));

        // The tray dot follows the account's switch, not the notifications'.
        let off = json!({ "general": { "notifyNewMail": false }, "accounts": { "a": { "notify": false } } });
        assert!(!account_notifies(&off, "a"));
        assert!(account_notifies(&off, "b"));
    }
}

/// `general.blockAttachments` in the settings blob.
fn blocks_attachments(settings: &serde_json::Value) -> bool {
    settings.pointer("/general/blockAttachments").and_then(serde_json::Value::as_bool).unwrap_or(false)
}

#[cfg(test)]
mod attachment_block_tests {
    use super::blocks_attachments;
    use serde_json::json;

    #[test]
    fn reads_the_setting_from_the_settings_blob() {
        assert!(blocks_attachments(&json!({ "general": { "blockAttachments": true } })));
        assert!(!blocks_attachments(&json!({ "general": { "blockAttachments": false } })));
        assert!(!blocks_attachments(&json!({ "general": {} })), "older settings: allowed");
        assert!(!blocks_attachments(&json!({})));
    }
}

#[path = "outbox.rs"]
mod outbox;

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;

/// Editing a whole series from one occurrence: the series' first occurrence
/// moves by as much as this one did, and takes the new length.
fn already_added(email: &str, provider: crate::account::ProviderKind) -> ApiError {
    let kind = match provider {
        crate::account::ProviderKind::Outlook => "Microsoft",
        crate::account::ProviderKind::Gmail => "Gmail",
        crate::account::ProviderKind::Zoho => "Zoho",
        crate::account::ProviderKind::Imap => "IMAP",
    };
    ApiError::invalid(format!("{email} is already added as a {kind} account"))
}

/// An event from an email (not in a calendar) shown like a cached one.
/// When an email was sent (now when its date can't be read).
fn sent_at(msg: &CachedMessage) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::parse_from_rfc3339(&msg.summary.date).map_or_else(|_| chrono::Utc::now(), |t| t.to_utc())
}

/// An email that a reply answers.
struct Answered {
    text: String,
    sent: chrono::DateTime<chrono::Utc>,
    /// `None`: only known from the reply's quote.
    msg:  Option<CachedMessage>,
}

/// The event an email's text makes.
struct TextEvent {
    title:     String,
    /// A join link in the text, and the service it's for.
    join_url:  Option<String>,
    service:   Option<&'static str>,
    time:      Option<(chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>)>,
    time_zone: Option<String>,
    /// The time is one someone suggests, not a meeting's details.
    suggested: bool,
    /// Suggested in the email this one answers.
    answered:  bool,
}

impl TextEvent {
    /// Meeting details with a join link; without a time there, one the text suggests.
    /// `me`: the account's address.
    fn read(text: &str, msg: &CachedMessage, me: &str) -> Self {
        let sent = sent_at(msg);
        let details = meeting_text::find(text, sent);
        let service = details.as_ref().map(|m| m.service);
        let (topic, join_url, time, time_zone) = match details {
            Some(m) => (m.title, Some(m.join_url), m.start.zip(m.end), m.time_zone),
            None => (None, None, None, None),
        };
        let suggestion = if time.is_none() { meeting_text::suggest(text, sent) } else { None };
        let title = topic.unwrap_or_else(|| meeting_title(&msg.summary.subject, service.unwrap_or_default()));
        let mut event = Self { title, join_url, service, time, time_zone, suggested: false, answered: false };
        if let Some(s) = suggestion {
            event.suggest(s, msg, me);
        }
        event
    }

    /// Take a suggested time.
    fn suggest(&mut self, s: meeting_text::Suggestion, msg: &CachedMessage, me: &str) {
        self.time = Some((s.start, s.end));
        self.time_zone = s.time_zone;
        self.suggested = true;
        if self.title.is_empty() {
            let from = &msg.summary;
            self.title = if from.from_address.trim().eq_ignore_ascii_case(me) {
                "Meeting".to_string()
            } else {
                format!("Meeting with {}", if from.from_name.trim().is_empty() { &from.from_address } else { &from.from_name })
            };
        }
    }
}

/// An address nobody writes from ("no-reply@…").
fn is_automatic(address: &str) -> bool {
    let name: String = address.split('@').next().unwrap_or_default().chars().filter(|c| c.is_alphanumeric()).collect();
    let name = name.to_ascii_lowercase();
    ["noreply", "donotreply", "mailerdaemon"].iter().any(|n| name.contains(n))
}

/// An event's title from an email's subject, without its reply and forward
/// prefixes ("RE: FW: Plans" → "Plans"); "Zoom meeting" when it has none.
fn meeting_title(subject: &str, service: &str) -> String {
    const PREFIXES: &[&str] = &["re:", "fw:", "fwd:", "aw:", "wg:", "tr:", "sv:", "vs:", "antw:", "rif:", "r:", "i:"];
    let mut s = subject.trim();
    while let Some(p) = PREFIXES.iter().find(|p| s.get(..p.len()).is_some_and(|head| head.eq_ignore_ascii_case(p))) {
        s = s[p.len()..].trim_start();
    }
    match (s.is_empty(), service.is_empty()) {
        (false, _) => s.to_string(),
        (true, false) => format!("{service} meeting"),
        (true, true) => String::new(),
    }
}

/// The largest char boundary at or below `max`.
fn floor_char(text: &str, max: usize) -> usize {
    if text.len() <= max {
        return text.len();
    }
    (0..=max).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0)
}

fn transient_event(account_id: &str, e: crate::calendar::RemoteEvent) -> CalendarEvent {
    CalendarEvent {
        id: 0,
        account_id: account_id.to_string(),
        calendar_id: String::new(),
        series_id: e.series_id,
        kind: e.kind,
        title: e.title,
        location: e.location,
        start: crate::store::utc_text(e.start),
        end: crate::store::utc_text(e.end),
        all_day: e.all_day,
        time_zone: e.time_zone,
        show_as: e.show_as,
        sensitivity: e.sensitivity,
        categories: e.categories,
        organizer: e.organizer,
        is_organizer: e.is_organizer,
        attendees: e.attendees,
        my_response: e.my_response,
        reminder_minutes: e.reminder_minutes,
        online_url: e.online_url,
        is_cancelled: e.is_cancelled,
        preview: e.preview,
        has_attachments: e.has_attachments,
    }
}

fn shift_to_series(occurrence: &CalendarEvent, input: &mut EventInput, series_start: chrono::DateTime<chrono::Utc>) -> ApiResult<()> {
    use chrono::{DateTime, Duration, NaiveDate, Utc};
    let instant = |s: &str| {
        DateTime::parse_from_rfc3339(s).map(|t| t.to_utc()).map_err(|_| ApiError::invalid(format!("Not a date and time: {s}")))
    };
    let date = |s: &str| {
        NaiveDate::parse_from_str(s.get(..10).unwrap_or(s), "%Y-%m-%d").map_err(|_| ApiError::invalid(format!("Not a date: {s}")))
    };
    if input.all_day {
        let (first, after) = (date(&input.start)?, date(&input.end)?);
        let moved = first - date(&occurrence.start)?;
        let series_first = series_start.date_naive() + moved;
        input.start = series_first.format("%Y-%m-%d").to_string();
        input.end = (series_first + (after - first).max(Duration::days(1))).format("%Y-%m-%d").to_string();
    } else {
        let (start, end) = (instant(&input.start)?, instant(&input.end)?);
        let moved = start - instant(&occurrence.start)?;
        let series_first: DateTime<Utc> = series_start + moved;
        input.start = crate::store::utc_text(series_first);
        input.end = crate::store::utc_text(series_first + (end - start));
    }
    Ok(())
}
