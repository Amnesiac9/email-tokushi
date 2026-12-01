//! The outbox.  Send queues a message, which goes at its send time (now, or
//! after the account's delay) unless it's taken back first; the draft stays
//! until the message is sent, so a cancelled or failed send goes back to it.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, SecondsFormat, Utc};

use super::MailService;
use crate::error::{ApiError, ApiResult};
use crate::events::CoreEvent;
use crate::provider::OutgoingMessage;
use crate::sync::Trigger;
use crate::types::{OutboxItem, OutboxStatus, OutgoingInput};

/// Longest single wait for a send time.  Waits are checked against the
/// clock again after each, so a computer that slept doesn't delay a send.
const WAIT_STEP: Duration = Duration::from_secs(15);

/// After sending, the Sent folder is synced again after each of these
/// pauses (seconds): servers file their copy when they get to it (Outlook
/// takes a few seconds), so an immediate sync often misses it.
const SENT_CHECKS: [u64; 3] = [2, 8, 30];

fn parse_time(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text).ok().map(|t| t.to_utc())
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
            .outbox_insert(&id, &input, &send_at.to_rfc3339_opts(SecondsFormat::Millis, true))
            .await?
            .ok_or_else(|| ApiError::invalid("This message is already being sent"))?;
        tokio::spawn(self.clone().deliver(id));
        Ok(item)
    }

    /// Take back a message that hasn't started sending (its draft is
    /// listed again).  `false` when it's too late.
    pub async fn cancel_send(&self, id: &str) -> ApiResult<bool> {
        Ok(self.store.outbox_cancel(id).await?)
    }

    /// Messages waiting or being sent.
    pub async fn outbox(&self) -> ApiResult<Vec<OutboxItem>> {
        Ok(self.store.outbox_pending().await?)
    }

    /// At startup: send what was waiting when the app stopped (when it's
    /// due), and give back what was being sent (it may not have gone).
    pub async fn resume_outbox(self: &Arc<Self>) {
        match self.store.outbox_recover().await {
            Ok(ids) => {
                for id in ids {
                    tokio::spawn(self.clone().deliver(id));
                }
            }
            Err(e) => tracing::error!(error = %format!("{e:#}"), "couldn't read the outbox"),
        }
    }

    /// Wait for a queued message's send time, then send it (unless it was
    /// cancelled meanwhile).
    async fn deliver(self: Arc<Self>, id: String) {
        loop {
            let entry = match self.store.outbox_entry(&id).await {
                Ok(Some(entry)) if entry.item.status == OutboxStatus::Queued => entry,
                Ok(_) => return,
                Err(e) => {
                    tracing::warn!(error = %format!("{e:#}"), "couldn't read the outbox; the message waits until restart");
                    return;
                }
            };
            let due = parse_time(&entry.item.send_at).unwrap_or_else(Utc::now);
            let wait = (due - Utc::now()).to_std().unwrap_or_default();
            if wait.is_zero() {
                break;
            }
            tokio::time::sleep(wait.min(WAIT_STEP)).await;
        }
        if !self.store.outbox_claim(&id).await.unwrap_or(false) {
            return;
        }
        let entry = match self.store.outbox_entry(&id).await {
            Ok(Some(entry)) => entry,
            _ => return,
        };
        let mut item = entry.item;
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

    /// Send now, then delete the draft.
    async fn send_now(self: &Arc<Self>, input: &OutgoingInput) -> ApiResult<()> {
        let account = self.account(&input.account_id).await?;
        let provider = self.provider(&account.id).await?;
        let attachments = match &input.draft_id {
            Some(id) => self.store.draft_files(id).await?,
            None => Vec::new(),
        };
        let mut message = OutgoingMessage {
            from_name: account.display_name.clone(),
            from_address: account.email.clone(),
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
        // An upload of the draft in progress finishes first, so its server
        // copy is the one sent (later uploads skip a draft being sent).
        drop(self.draft_uploads.lock().await);
        let draft_remote_id = match &input.draft_id {
            Some(id) => self.store.draft_remote_id(id).await?.flatten(),
            None => None,
        };
        provider.send(&message, draft_remote_id.as_deref()).await?;

        // Sent: tidying up can't fail the send (it would be sent again).
        if let Some(draft_id) = &input.draft_id {
            if let Err(e) = self.store.delete_draft(&account.id, draft_id).await {
                tracing::warn!(error = %format!("{e:#}"), "couldn't delete a sent draft");
            }
            // A server draft that was sent is gone; any other copy (IMAP
            // keeps one in Drafts) is removed.
            if draft_remote_id.is_none() {
                self.delete_server_draft(&account.id, draft_id, None).await;
            }
        }
        self.check_sent_soon(&account.id).await;
        Ok(())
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
