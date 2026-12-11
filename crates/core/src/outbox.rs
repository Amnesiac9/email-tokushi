//! The outbox.  Send queues a message, which goes at its send time (now,
//! after the account's delay, or when scheduled) unless it's taken back
//! first; the draft stays until the message is sent, so a cancelled or
//! failed send goes back to it.  Scheduled mail is handed to the server
//! where it can hold it (Outlook), so it goes even while Tokushi isn't
//! running; elsewhere Tokushi sends it when the time comes.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, SecondsFormat, Utc};

use super::MailService;
use crate::error::{ApiError, ApiResult, ErrorKind};
use crate::events::CoreEvent;
use crate::provider::{OutgoingMessage, ScheduledState};
use crate::store::OutboxEntry;
use crate::sync::Trigger;
use crate::types::{OutboxItem, OutboxStatus, OutgoingInput};

/// Longest single wait for a send time.  Waits are checked against the
/// clock again after each, so a computer that slept doesn't delay a send.
const WAIT_STEP: Duration = Duration::from_secs(15);

/// After sending, the Sent folder is synced again after each of these
/// pauses (seconds): servers file their copy when they get to it (Outlook
/// takes a few seconds), so an immediate sync often misses it.
const SENT_CHECKS: [u64; 3] = [2, 8, 30];

/// Scheduled mail due sooner than this isn't handed to the server.
const HAND_OVER_AHEAD: chrono::Duration = chrono::Duration::minutes(2);

/// After a failed hand-over, the next try.
const HAND_OVER_RETRY: chrono::Duration = chrono::Duration::minutes(5);

fn parse_time(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text).ok().map(|t| t.to_utc())
}

fn time_text(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Millis, true)
}

impl MailService {
    /// Queue a message: it goes at `input.send_at` (now when absent or
    /// past), and until then [`Self::cancel_send`] takes it back.  Returns
    /// at once; `OutboxChanged` events report sending, sent and failed.
    pub async fn send(self: &Arc<Self>, input: OutgoingInput) -> ApiResult<OutboxItem> {
        self.account(&input.account_id).await?;
        let send_at = match input.send_at.as_deref() {
            Some(at) => parse_time(at).ok_or_else(|| ApiError::invalid(format!("Not a date and time: {at}")))?,
            None => Utc::now(),
        };
        let id = uuid::Uuid::new_v4().to_string();
        let item = self
            .store
            .outbox_insert(&id, &input, &time_text(send_at))
            .await?
            .ok_or_else(|| ApiError::invalid("This message is already being sent"))?;
        tokio::spawn(self.clone().deliver(id));
        Ok(item)
    }

    /// Take back a message that hasn't gone (its draft is listed again;
    /// the server's copy of a scheduled one is deleted).  `false` when it's
    /// too late.
    pub async fn cancel_send(self: &Arc<Self>, id: &str) -> ApiResult<bool> {
        if self.take_back(id).await?.is_none() {
            return Ok(false);
        }
        self.store.outbox_sent(id).await?;
        Ok(true)
    }

    /// Send a waiting message at another time (now: send it now).  `None`
    /// when it's too late to change.
    pub async fn reschedule_send(self: &Arc<Self>, id: &str, send_at: &str) -> ApiResult<Option<OutboxItem>> {
        let at = parse_time(send_at).ok_or_else(|| ApiError::invalid(format!("Not a date and time: {send_at}")))?;
        if self.take_back(id).await?.is_none() {
            return Ok(None);
        }
        // Sent now, it's no longer scheduled mail.
        let scheduled = at > Utc::now() + chrono::Duration::seconds(30);
        self.store.outbox_requeue(id, Some(&time_text(at)), Some(scheduled)).await?;
        tokio::spawn(self.clone().deliver(id.to_string()));
        Ok(self.store.outbox_entry(id).await?.map(|e| e.item))
    }

    /// Messages waiting or being sent, and ones found cut off mid-send at
    /// startup (failed).
    pub async fn outbox(&self) -> ApiResult<Vec<OutboxItem>> {
        let mut items = self.store.outbox_pending().await?;
        items.extend(self.outbox_notices.lock().unwrap().iter().cloned());
        Ok(items)
    }

    /// At startup, before the UI can ask: settle what an earlier run left
    /// mid-way (see `Store::outbox_recover`).  Returns the waiting
    /// messages, for [`Self::resume_outbox`].
    pub async fn recover_outbox(&self) -> Vec<String> {
        // Files kept for Undo of deleted drafts, which ended with the last run.
        if let Err(e) = self.store.drop_unclaimed_draft_files().await {
            tracing::warn!(error = %format!("{e:#}"), "couldn't clear the files of deleted drafts");
        }
        match self.store.outbox_recover().await {
            Ok((waiting, failed)) => {
                *self.outbox_notices.lock().unwrap() = failed;
                waiting
            }
            Err(e) => {
                tracing::error!(error = %format!("{e:#}"), "couldn't read the outbox");
                Vec::new()
            }
        }
    }

    /// Send what was waiting when the app stopped (each when it's due).
    pub fn resume_outbox(self: &Arc<Self>, waiting: Vec<String>) {
        for id in waiting {
            tokio::spawn(self.clone().deliver(id));
        }
    }

    /// Claim a waiting message so nothing else sends it, taking it off the
    /// server if the server has it.  `None` when it already went (or is
    /// going); otherwise the caller holds it (status `sending`) and must
    /// requeue or remove it.
    async fn take_back(self: &Arc<Self>, id: &str) -> ApiResult<Option<OutboxEntry>> {
        // A hand-over to the server in progress takes a few requests: wait
        // for it rather than calling the message gone.
        for _ in 0..120 {
            let Some(entry) = self.store.outbox_entry(id).await? else { return Ok(None) };
            let due = parse_time(&entry.item.send_at).unwrap_or_else(Utc::now);
            match entry.item.status {
                OutboxStatus::Queued => {}
                OutboxStatus::Sending if due > Utc::now() => {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    continue;
                }
                _ => return Ok(None),
            }
            if !self.store.outbox_claim(id).await? {
                continue;
            }
            let Some(remote_id) = entry.remote_id.clone() else { return Ok(Some(entry)) };
            let unscheduled = match self.provider(&entry.item.account_id).await {
                Ok(provider) => provider.unschedule(&remote_id).await.map_err(ApiError::from),
                Err(e) => Err(e),
            };
            return match unscheduled {
                Ok(true) => {
                    // The server copy (the draft's, too) is gone.
                    if let Some(draft_id) = &entry.input.draft_id {
                        self.store.clear_draft_remote_id(draft_id).await?;
                    }
                    self.store.outbox_forget_remote(id).await?;
                    Ok(Some(entry))
                }
                Ok(false) => {
                    self.finish_sent(entry).await;
                    Ok(None)
                }
                Err(e) => {
                    self.store.outbox_unclaim(id).await?;
                    // In case its own task gave up while this held it.
                    tokio::spawn(self.clone().deliver(id.to_string()));
                    Err(e)
                }
            };
        }
        Err(ApiError::new(crate::error::ErrorKind::Network, "The message is busy being scheduled; try again"))
    }

    /// Wait for a queued message's send time, then send it (unless it was
    /// taken back meanwhile).  Scheduled mail is handed to the server first
    /// where it can hold it; then this only checks that it went.
    async fn deliver(self: Arc<Self>, id: String) {
        let mut next_hand_over = Utc::now();
        loop {
            let now = Utc::now();
            let entry = match self.store.outbox_entry(&id).await {
                Ok(Some(entry)) if entry.item.status == OutboxStatus::Queued => entry,
                // Briefly held elsewhere (handed over or taken back): wait.
                Ok(Some(entry))
                    if entry.item.status == OutboxStatus::Sending
                        && parse_time(&entry.item.send_at).is_some_and(|due| due > now) =>
                {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                }
                Ok(_) => return,
                Err(e) => {
                    tracing::warn!(error = %format!("{e:#}"), "couldn't read the outbox; the message waits until restart");
                    return;
                }
            };
            let due = parse_time(&entry.item.send_at).unwrap_or(now);
            if due > now {
                if entry.item.scheduled && !entry.held && now >= next_hand_over && due - now > HAND_OVER_AHEAD {
                    match self.hand_over(&id, &entry).await {
                        Ok(()) => next_hand_over = due,
                        Err(e) => {
                            tracing::warn!(error = %e.message, "couldn't schedule on the server; Tokushi will send it");
                            // A server that won't keep the time won't later either.
                            next_hand_over = if e.kind == ErrorKind::Invalid { due } else { now + HAND_OVER_RETRY };
                        }
                    }
                    continue;
                }
                tokio::time::sleep((due - now).to_std().unwrap_or_default().min(WAIT_STEP)).await;
                continue;
            }

            // Due.
            if !self.store.outbox_claim(&id).await.unwrap_or(false) {
                return;
            }
            let entry = match self.store.outbox_entry(&id).await {
                Ok(Some(entry)) => entry,
                _ => return,
            };
            if let Some(remote_id) = &entry.remote_id {
                if entry.held {
                    self.finish_sent(entry).await; // the server sends it
                    return;
                }
                // Prepared, but its submission was never confirmed.
                let state = match self.provider(&entry.item.account_id).await {
                    Ok(provider) => provider.scheduled_state(remote_id).await.map_err(ApiError::from),
                    Err(e) => Err(e),
                };
                match state {
                    Ok(ScheduledState::Waiting | ScheduledState::Gone) => {
                        self.finish_sent(entry).await;
                        return;
                    }
                    Ok(ScheduledState::Draft) => {} // never submitted: send it (that draft) now
                    Err(e) => {
                        tracing::warn!(error = %e.message, "couldn't check a scheduled message on the server; trying again");
                        let _ = self.store.outbox_unclaim(&id).await;
                        tokio::time::sleep(Duration::from_secs(60)).await;
                        continue;
                    }
                }
            }
            self.deliver_now(entry).await;
            return;
        }
    }

    /// Send a claimed message now and report how it went.
    async fn deliver_now(self: &Arc<Self>, entry: OutboxEntry) {
        let mut item = entry.item;
        let id = item.id.clone();
        self.events.emit(CoreEvent::OutboxChanged { item: item.clone() });
        match self.send_now(&entry.input).await {
            Ok(()) => {
                if let Err(e) = self.store.outbox_sent(&id).await {
                    tracing::warn!(error = %format!("{e:#}"), "couldn't clear a sent message from the outbox");
                }
                item.status = OutboxStatus::Sent;
            }
            Err(e) => {
                tracing::warn!(error = %e.message, "send failed");
                if let Err(e) = self.store.outbox_failed(&id, &e.message).await {
                    tracing::warn!(error = %format!("{e:#}"), "couldn't record a failed send");
                }
                item.status = OutboxStatus::Failed;
                item.error = Some(e);
            }
        }
        self.events.emit(CoreEvent::OutboxChanged { item });
    }

    /// Have the server hold a scheduled message, in two steps: prepare it
    /// there (a draft with its send time; its id is noted), then submit it.
    /// A submission that may or may not have arrived is checked on the next
    /// try, so the server never gets it twice.  `Ok` also when this
    /// account's server can't hold mail (Tokushi sends it when it's time).
    pub(super) async fn hand_over(self: &Arc<Self>, id: &str, entry: &OutboxEntry) -> ApiResult<()> {
        let provider = self.provider(&entry.item.account_id).await?;
        if !provider.can_schedule() || !self.store.outbox_claim(id).await? {
            return Ok(());
        }
        let result = async {
            let remote_id = match &entry.remote_id {
                Some(remote_id) => match provider.scheduled_state(remote_id).await? {
                    ScheduledState::Draft => remote_id.clone(),
                    ScheduledState::Waiting => return Ok(true),
                    ScheduledState::Gone => return Ok(false),
                },
                None => {
                    let message = self.outgoing_message(&entry.input).await?;
                    let draft_remote_id = self.draft_server_copy(&entry.input).await?;
                    let at = parse_time(&entry.item.send_at).unwrap_or_else(Utc::now);
                    let at = at.to_rfc3339_opts(SecondsFormat::Secs, true);
                    let remote_id = provider.prepare_scheduled(&message, draft_remote_id.as_deref(), &at).await?;
                    self.store.outbox_prepared(id, &remote_id).await?;
                    if let Some(draft_id) = &entry.input.draft_id {
                        self.store.set_draft_remote_id(draft_id, &remote_id).await?;
                    }
                    remote_id
                }
            };
            provider.submit_scheduled(&remote_id).await?;
            Ok::<_, ApiError>(true)
        }
        .await;
        match result {
            Ok(true) => {
                self.store.outbox_held(id).await?;
                self.store.outbox_requeue(id, None, None).await?;
                if let Some(entry) = self.store.outbox_entry(id).await? {
                    self.events.emit(CoreEvent::OutboxChanged { item: entry.item });
                }
                Ok(())
            }
            Ok(false) => {
                // Gone from the server before its time: it went.
                if let Some(entry) = self.store.outbox_entry(id).await? {
                    self.finish_sent(entry).await;
                }
                Ok(())
            }
            Err(e) => {
                self.store.outbox_unclaim(id).await?;
                Err(e)
            }
        }
    }

    /// The message as it's sent: the account as sender, the draft's files,
    /// the quoted original, inline images.
    async fn outgoing_message(&self, input: &OutgoingInput) -> ApiResult<OutgoingMessage> {
        let account = self.account(&input.account_id).await?;
        let attachments = match &input.draft_id {
            Some(id) => self.store.draft_files(id).await?,
            None => Vec::new(),
        };
        let mut message = OutgoingMessage {
            from_name: account.display_name,
            from_address: account.email,
            to_address: input.to_address.clone(),
            cc_address: input.cc_address.clone(),
            bcc_address: input.bcc_address.clone(),
            subject: input.subject.clone(),
            body_html: input.body_html.clone(),
            body_text: input.body_text.clone(),
            in_reply_to: input.in_reply_to.clone(),
            attachments,
            ..OutgoingMessage::default()
        };
        self.quote_original(input.reply_to_id, &mut message).await;
        crate::inline::extract_data_images(&mut message);
        Ok(message)
    }

    /// The draft's server copy, once any upload of it in progress has
    /// finished (later uploads skip a draft that's waiting or sending).
    async fn draft_server_copy(&self, input: &OutgoingInput) -> ApiResult<Option<String>> {
        drop(self.draft_uploads.lock().await);
        Ok(match &input.draft_id {
            Some(id) => self.store.draft_remote_id(id).await?.flatten(),
            None => None,
        })
    }

    /// Send now, then delete the draft.
    async fn send_now(self: &Arc<Self>, input: &OutgoingInput) -> ApiResult<()> {
        let provider = self.provider(&input.account_id).await?;
        let message = self.outgoing_message(input).await?;
        let draft_remote_id = self.draft_server_copy(input).await?;
        provider.send(&message, draft_remote_id.as_deref()).await?;

        // Sent: tidying up can't fail the send (it would be sent again).
        if let Some(draft_id) = &input.draft_id {
            if let Err(e) = self.store.delete_draft(&input.account_id, draft_id).await {
                tracing::warn!(error = %format!("{e:#}"), "couldn't delete a sent draft");
            }
            // A server draft that was sent is gone (Graph); any other copy
            // (IMAP keeps one in Drafts) is removed.
            if draft_remote_id.is_none() || !provider.sends_server_draft() {
                self.delete_server_draft(&input.account_id, draft_id, draft_remote_id).await;
            }
        }
        self.check_sent_soon(&input.account_id).await;
        Ok(())
    }

    /// A message the server held has gone: clear it and its draft (the
    /// server draft was the message itself), and say so.
    async fn finish_sent(self: &Arc<Self>, entry: OutboxEntry) {
        let mut item = entry.item;
        if let Err(e) = self.store.outbox_sent(&item.id).await {
            tracing::warn!(error = %format!("{e:#}"), "couldn't clear a sent message from the outbox");
        }
        if let Some(draft_id) = &entry.input.draft_id {
            if let Err(e) = self.store.delete_draft(&item.account_id, draft_id).await {
                tracing::warn!(error = %format!("{e:#}"), "couldn't delete a sent draft");
            }
        }
        self.check_sent_soon(&item.account_id).await;
        item.status = OutboxStatus::Sent;
        self.events.emit(CoreEvent::OutboxChanged { item });
    }

    /// Sync the Sent folder a few times over the next half minute, so the
    /// server's copy shows up (in its conversation too) once it's there.
    async fn check_sent_soon(self: &Arc<Self>, account_id: &str) {
        let Ok(Some(sent)) = self.store.folder_by_special_use(account_id, "Sent").await else { return };
        let (this, account_id) = (self.clone(), account_id.to_string());
        tokio::spawn(async move {
            for pause in SENT_CHECKS {
                tokio::time::sleep(Duration::from_secs(pause)).await;
                this.sync.trigger(&account_id, Trigger::Folder(sent.id.clone())).await;
            }
        });
    }
}
