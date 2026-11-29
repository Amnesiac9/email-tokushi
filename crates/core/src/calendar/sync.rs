//! Background calendar sync: one task per account, beside its mail engine.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use super::provider::{CalendarProvider, CalendarSink, CalendarSyncRequest, SyncWindow};
use super::types::{CalendarStatus, RemoteEvent};
use crate::error::ApiError;
use crate::events::{CoreEvent, EventSink};
use crate::store::{now_rfc3339, Store};

/// Upper bound for syncing one calendar.
const CALENDAR_TIMEOUT: Duration = Duration::from_secs(300);
/// Calendars sync at least this often and at most this rarely, whatever
/// the account's mail interval (manual accounts: only when asked).
const MIN_INTERVAL: Duration = Duration::from_secs(5 * 60);
const MAX_INTERVAL: Duration = Duration::from_secs(30 * 60);

/// [`CalendarSink`] over the store: skips unchanged events and remembers
/// what a full listing saw.
pub struct StoreCalendarSink {
    store:       Store,
    account_id:  String,
    calendar_id: String,
    cached:      HashMap<String, Option<String>>,
    seen:        HashSet<String>,
    pub changed: bool,
}

impl StoreCalendarSink {
    pub async fn new(store: Store, account_id: &str, calendar_id: &str) -> Result<Self> {
        let cached = store.event_change_keys(account_id, calendar_id).await?;
        Ok(Self {
            store,
            account_id: account_id.to_string(),
            calendar_id: calendar_id.to_string(),
            cached,
            seen: HashSet::new(),
            changed: false,
        })
    }
}

#[async_trait]
impl CalendarSink for StoreCalendarSink {
    async fn upsert(&mut self, events: Vec<RemoteEvent>) -> Result<()> {
        let changed: Vec<RemoteEvent> = events
            .into_iter()
            .filter(|e| {
                self.seen.insert(e.remote_id.clone());
                match (self.cached.get(&e.remote_id), &e.change_key) {
                    (Some(Some(cached)), Some(key)) => cached != key,
                    _ => true,
                }
            })
            .collect();
        if changed.is_empty() {
            return Ok(());
        }
        self.store.upsert_events(&self.account_id, &self.calendar_id, &changed).await?;
        for e in changed {
            self.cached.insert(e.remote_id, e.change_key);
        }
        self.changed = true;
        Ok(())
    }

    async fn remove(&mut self, remote_ids: Vec<String>) -> Result<()> {
        let ids: Vec<String> = remote_ids.into_iter().filter(|id| self.cached.remove(id).is_some()).collect();
        if ids.is_empty() {
            return Ok(());
        }
        self.store.remove_events(&self.account_id, &self.calendar_id, &ids).await?;
        self.changed = true;
        Ok(())
    }

    async fn remove_unseen(&mut self) -> Result<()> {
        let unseen: Vec<String> = self.cached.keys().filter(|id| !self.seen.contains(*id)).cloned().collect();
        self.remove(unseen).await
    }
}

/// List one calendar of an account into the cache (under the account's
/// calendar lock); returns whether anything changed.
pub async fn sync_calendar_into_store(
    store: &Store,
    provider: &dyn CalendarProvider,
    account_id: &str,
    calendar_id: &str,
    window: SyncWindow,
) -> Result<bool> {
    let _lock = store.lock_calendars(account_id).await;
    let cursor = store.calendar_cursor(account_id, calendar_id).await?;
    let mut sink = StoreCalendarSink::new(store.clone(), account_id, calendar_id).await?;
    let req = CalendarSyncRequest { calendar_id, cursor, window };
    let cursor = tokio::time::timeout(CALENDAR_TIMEOUT, provider.sync_calendar(req, &mut sink))
        .await
        .map_err(|_| anyhow::anyhow!(crate::MailError::Network("Calendar sync timed out".into())))??;
    store.set_calendar_cursor(account_id, calendar_id, &cursor).await?;
    Ok(sink.changed)
}

struct Task {
    cancel_tx:  watch::Sender<bool>,
    trigger_tx: mpsc::Sender<()>,
    handle:     JoinHandle<()>,
}

type Statuses = Arc<Mutex<HashMap<String, CalendarStatus>>>;

/// Runs each account's calendar sync.
pub struct CalendarManager {
    store:    Store,
    events:   Arc<dyn EventSink>,
    statuses: Statuses,
    tasks:    tokio::sync::Mutex<HashMap<String, Task>>,
}

impl CalendarManager {
    pub fn new(store: Store, events: Arc<dyn EventSink>) -> Self {
        Self { store, events, statuses: Statuses::default(), tasks: Default::default() }
    }

    /// Start (or restart) an account's calendar sync.
    pub async fn start(&self, account_id: &str, provider: Arc<dyn CalendarProvider>) {
        self.stop(account_id).await;
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let (trigger_tx, trigger_rx) = mpsc::channel(4);
        let worker = Worker {
            account_id: account_id.to_string(),
            provider,
            store: self.store.clone(),
            events: self.events.clone(),
            statuses: self.statuses.clone(),
            cancel_rx,
            trigger_rx,
        };
        let handle = tokio::spawn(worker.run());
        self.tasks.lock().await.insert(account_id.to_string(), Task { cancel_tx, trigger_tx, handle });
    }

    pub async fn stop(&self, account_id: &str) {
        let task = self.tasks.lock().await.remove(account_id);
        if let Some(task) = task {
            let _ = task.cancel_tx.send(true);
            let mut handle = task.handle;
            if tokio::time::timeout(Duration::from_secs(5), &mut handle).await.is_err() {
                handle.abort();
            }
        }
        self.statuses.lock().unwrap().remove(account_id);
    }

    /// Sync an account's calendars now (no-op if it has none, or one is queued).
    pub async fn trigger(&self, account_id: &str) {
        if let Some(task) = self.tasks.lock().await.get(account_id) {
            let _ = task.trigger_tx.try_send(());
        }
    }

    pub async fn has_calendar(&self, account_id: &str) -> bool {
        self.tasks.lock().await.contains_key(account_id)
    }

    pub fn status(&self, account_id: &str) -> CalendarStatus {
        self.statuses
            .lock()
            .unwrap()
            .get(account_id)
            .cloned()
            .unwrap_or_else(|| CalendarStatus::idle(account_id))
    }
}

struct Worker {
    account_id: String,
    provider:   Arc<dyn CalendarProvider>,
    store:      Store,
    events:     Arc<dyn EventSink>,
    statuses:   Statuses,
    cancel_rx:  watch::Receiver<bool>,
    trigger_rx: mpsc::Receiver<()>,
}

impl Worker {
    async fn run(mut self) {
        let interval = self.interval().await;
        let has_calendars = self.store.calendars(Some(&self.account_id)).await.is_ok_and(|c| !c.is_empty());
        if interval.is_some() || !has_calendars {
            self.cycle().await;
        }
        loop {
            let interval = self.interval().await;
            let timer = async {
                match interval {
                    Some(wait) => tokio::time::sleep(wait).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                _ = timer => {}
                trigger = self.trigger_rx.recv() => if trigger.is_none() { break },
                _ = self.cancel_rx.changed() => break,
            }
            if *self.cancel_rx.borrow() {
                break;
            }
            self.cycle().await;
        }
    }

    /// The account's mail interval, kept between 5 and 30 minutes; `None` for manual.
    async fn interval(&self) -> Option<Duration> {
        let mode = match self.store.sync_settings(&self.account_id).await {
            Ok(s) => s.sync_mode.poll_interval(),
            Err(_) => Some(MAX_INTERVAL),
        };
        mode.map(|i| i.clamp(MIN_INTERVAL, MAX_INTERVAL))
    }

    fn publish(&self, f: impl FnOnce(&mut CalendarStatus)) {
        let status = {
            let mut map = self.statuses.lock().unwrap();
            let entry = map.entry(self.account_id.clone()).or_insert_with(|| CalendarStatus::idle(&self.account_id));
            f(entry);
            entry.clone()
        };
        self.events.emit(CoreEvent::CalendarStatus { status });
    }

    async fn cycle(&self) {
        self.publish(|s| s.syncing = true);
        let result = self.sync_all().await;
        let (changed, error) = match result {
            Ok(changed) => (changed, None),
            Err(e) => {
                tracing::warn!(account_id = %self.account_id, error = %format!("{e:#}"), "calendar sync failed");
                (false, Some(ApiError::from(e)))
            }
        };
        if changed {
            self.events.emit(CoreEvent::CalendarChanged { account_id: self.account_id.clone() });
        }
        let ok = error.is_none();
        self.publish(|s| {
            s.syncing = false;
            s.error = error;
            if ok {
                s.last_synced_at = Some(now_rfc3339());
            }
        });
    }

    /// List the calendars, then sync each.  A calendar that fails (e.g. one
    /// shared with you that you can't read) is skipped; the cycle fails only
    /// when the list does, or every calendar did.
    async fn sync_all(&self) -> Result<bool> {
        let calendars = self.provider.list_calendars().await?;
        if calendars.is_empty() {
            // Every account has a calendar: almost certainly a server hiccup.
            return Ok(false);
        }
        let mut changed = {
            let _lock = self.store.lock_calendars(&self.account_id).await;
            self.store.replace_calendars(&self.account_id, &calendars).await?
        };
        let window = SyncWindow::around(chrono::Utc::now());
        let mut first_error = None;
        let mut synced = 0;
        for calendar in &calendars {
            if *self.cancel_rx.borrow() {
                break;
            }
            match self.sync_one(&calendar.id, window).await {
                Ok(c) => {
                    changed |= c;
                    synced += 1;
                }
                Err(e) => {
                    tracing::warn!(account_id = %self.account_id, calendar = %calendar.name, error = %format!("{e:#}"), "calendar didn't sync");
                    first_error.get_or_insert(e);
                }
            }
        }
        match first_error {
            Some(e) if synced == 0 => Err(e),
            _ => Ok(changed),
        }
    }

    async fn sync_one(&self, calendar_id: &str, window: SyncWindow) -> Result<bool> {
        sync_calendar_into_store(&self.store, &*self.provider, &self.account_id, calendar_id, window).await
    }
}

#[cfg(test)]
mod tests;
