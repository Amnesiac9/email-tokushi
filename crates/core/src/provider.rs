//! The contract every mail backend (IMAP, Microsoft Graph, ...) implements.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use async_trait::async_trait;
use chrono::NaiveDate;

use crate::types::{Flags, Folder, MessageAttachment, MessageBody, ReportKind, TagDefinition};

/// Identifies a message on the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageRef {
    pub folder_id: String,
    /// IMAP: UID as a string; Graph: immutable message id.
    pub remote_id: String,
}

/// Message metadata as reported by the server.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteMessage {
    pub remote_id:           String,
    pub subject:             String,
    pub from_name:           String,
    pub from_address:        String,
    /// RFC 3339, UTC (`+00:00`) so stored strings sort chronologically.
    pub date:                String,
    pub flags:               Flags,
    pub has_attachments:     bool,
    pub preview:             String,
    pub internet_message_id: Option<String>,
    /// Server-side tags (Graph: categories).  `None` when the provider has
    /// no such thing, so local tags are left alone.
    pub categories:          Option<Vec<String>>,
    /// Conversation (thread) key: Graph `conversationId`; IMAP the thread's
    /// root Message-ID.  `None` keeps whatever is cached.
    pub conversation_id:     Option<String>,
    /// Recipients, `Name <addr>, ...` (see [`format_addresses`]).  `None`
    /// keeps whatever is cached.
    pub to:                  Option<String>,
    pub cc:                  Option<String>,
}

/// A file sent with a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileAttachment {
    pub name:         String,
    pub content_type: String,
    pub data:         Vec<u8>,
}

/// A long provider operation reports through this, and checks it to stop
/// when the user asks.
pub trait JobProgress: Send + Sync {
    /// `done` of `total` items (`total` may grow while it's still counting).
    fn report(&self, done: u32, total: u32);
    fn stopped(&self) -> bool;
}

/// For callers that don't follow progress (tests, one-off use).
pub struct NoProgress;

impl JobProgress for NoProgress {
    fn report(&self, _done: u32, _total: u32) {}
    fn stopped(&self) -> bool {
        false
    }
}

fn folders_unsupported() -> anyhow::Error {
    anyhow::anyhow!(crate::MailError::Invalid("This account can't change its folders".into()))
}

/// `Name <addr>, ...`; names with commas, semicolons or quotes are quoted.
pub fn format_addresses<'a>(list: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    list.into_iter()
        .filter(|(_, addr)| !addr.trim().is_empty())
        .map(|(name, addr)| {
            let (name, addr) = (name.trim(), addr.trim());
            if name.is_empty() || name.eq_ignore_ascii_case(addr) {
                addr.to_string()
            } else if name.contains([',', ';', '"', '<', '>']) {
                format!("\"{}\" <{addr}>", name.replace('"', "'"))
            } else {
                format!("{name} <{addr}>")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Split a recipient field (`a@b.com, "Last, First" <c@d.com>; ...`) into
/// `(name, address)` pairs, respecting quotes and angle brackets.
pub fn parse_addresses(field: &str) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    let (mut current, mut quoted, mut angle) = (String::new(), false, false);
    for c in field.chars() {
        match c {
            '"' => quoted = !quoted,
            '<' if !quoted => angle = true,
            '>' if !quoted => angle = false,
            ',' | ';' if !quoted && !angle => {
                entries.push(std::mem::take(&mut current));
                continue;
            }
            _ => {}
        }
        current.push(c);
    }
    entries.push(current);
    entries
        .into_iter()
        .filter_map(|e| {
            let e = e.trim();
            if e.is_empty() {
                return None;
            }
            match (e.rfind('<'), e.rfind('>')) {
                (Some(open), Some(close)) if open < close => {
                    let name = e[..open].trim().trim_matches('"').trim().to_string();
                    Some((name, e[open + 1..close].trim().to_string()))
                }
                _ => Some((String::new(), e.trim_matches('"').to_string())),
            }
        })
        .filter(|(_, addr)| !addr.is_empty())
        .collect()
}

pub struct FetchedBody {
    pub body:          MessageBody,
    /// `cid` (lower-case, no angle brackets) → `data:` URI.
    pub inline_images: HashMap<String, String>,
    /// The message's attached files, when fetching the body listed them
    /// (`None`: ask [`MailProvider::list_attachments`]).
    pub attachments:   Option<Vec<MessageAttachment>>,
    /// A meeting message (invitation, answer, cancellation) it carries, as
    /// iCalendar (`text/calendar` with a `METHOD`).
    pub calendar:      Option<String>,
}

/// Where a reported message ended up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reported {
    /// The folder it's in now (the same one when it wasn't moved).
    pub folder_id: String,
    /// Its id there, when the provider knows it.
    pub remote_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlagChange {
    Read(bool),
    Flagged(bool),
    Pinned(bool),
    /// Completing also clears `Flagged`.
    Completed(bool),
}

/// An image the HTML body shows through `cid:<content_id>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineImage {
    /// As written in the body (no `cid:`, no angle brackets).
    pub content_id:   String,
    pub content_type: String,
    pub base64:       String,
}

/// A message to send or save as a draft.
#[derive(Debug, Clone, Default)]
pub struct OutgoingMessage {
    pub from_name:     String,
    pub from_address:  String,
    pub to_address:    String,
    pub cc_address:    String,
    pub bcc_address:   String,
    pub subject:       String,
    /// Includes the quoted original for replies.
    pub body_html:     Option<String>,
    pub body_text:     String,
    pub in_reply_to:   Option<String>,
    /// `References` header (space-separated Message-IDs, root first).
    pub references:    Option<String>,
    /// Images the HTML body references (e.g. from the quoted original).
    pub inline_images: Vec<InlineImage>,
    /// Files attached by the user (or carried over by a forward).
    pub attachments:   Vec<FileAttachment>,
    /// A meeting message (invitation, answer, cancellation) sent with it.
    pub calendar:      Option<CalendarPart>,
}

/// An iCalendar meeting message (iTIP) carried by an email.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarPart {
    /// `REQUEST`, `REPLY`, `CANCEL`, `COUNTER`.
    pub method: String,
    pub ics:    String,
}

pub struct SyncRequest<'a> {
    pub folder: &'a Folder,
    /// Opaque provider state from the previous successful sync of this folder.
    pub cursor: Option<serde_json::Value>,
    /// Only mail on/after this date belongs in the cache (`None` = all).
    pub since: Option<NaiveDate>,
    /// Re-check every cached message for deletions and flag changes.  Needed
    /// by providers without a change log (IMAP without CONDSTORE); providers
    /// with delta sync may ignore it.
    pub full_reconcile: bool,
}

/// Receives sync results.  Implemented by the core over the local store so
/// the UI sees mail as each batch lands.
#[async_trait]
pub trait SyncSink: Send {
    /// Insert or update messages (by `remote_id`).
    async fn upsert(&mut self, messages: Vec<RemoteMessage>) -> Result<()>;
    /// [`upsert`](Self::upsert) for changes since the last sync (mail that
    /// may just have arrived), as opposed to a first download, a back-fill or
    /// a refresh of cached mail.  New unread Inbox mail is announced.
    async fn upsert_arrivals(&mut self, messages: Vec<RemoteMessage>) -> Result<()> {
        self.upsert(messages).await
    }
    /// Update flags of cached messages.
    async fn update_flags(&mut self, changes: Vec<(String, Flags)>) -> Result<()>;
    /// Remove cached messages that no longer exist in the folder.
    async fn remove(&mut self, remote_ids: Vec<String>) -> Result<()>;
    /// Drop everything cached for the folder (e.g. IMAP UIDVALIDITY changed).
    async fn reset(&mut self) -> Result<()>;
    /// `(remote_id, flags)` for every cached message in the folder.
    async fn cached_flags(&mut self) -> Result<Vec<(String, Flags)>>;
    /// Download progress for the current folder.
    fn progress(&mut self, done: u32, total: Option<u32>);
    /// Tags of cached messages as the server has them (`remote_id`, tags);
    /// messages whose tags differ are updated.
    async fn update_tags(&mut self, _tags: Vec<(String, Vec<String>)>) -> Result<()> {
        Ok(())
    }
    /// The server's unread count for the folder, reported after syncing it.
    async fn set_unread_count(&mut self, _unread: u32) -> Result<()> {
        Ok(())
    }
    /// How many messages the folder holds on the server (including mail
    /// outside the sync window), reported after syncing it.
    async fn set_total_count(&mut self, _total: u32) -> Result<()> {
        Ok(())
    }
}

/// Current credential for a connection.
#[derive(Clone)]
pub enum Credential {
    OAuth2 { access_token: String },
    Password(String),
}

/// Supplies (and refreshes) credentials for an account.
#[async_trait]
pub trait CredentialSource: Send + Sync {
    async fn credential(&self) -> Result<Credential>;
}

/// Where a message handed to the server for later is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduledState {
    /// Still a draft: prepared, never submitted.
    Draft,
    /// Submitted: the server holds it until its time.
    Waiting,
    /// Sent (or gone from the server).
    Gone,
}

#[async_trait]
pub trait MailProvider: Send + Sync {
    /// Check that the account can connect and authenticate (add-account flow).
    async fn verify(&self) -> Result<()>;

    async fn list_folders(&self) -> Result<Vec<Folder>>;

    /// Create a folder called `name` under `parent_id` (top level when
    /// `None`).  Returns its id.
    async fn create_folder(&self, _parent_id: Option<&str>, _name: &str) -> Result<String> {
        Err(folders_unsupported())
    }

    /// Give a folder a new name (its own, not its path).  Returns its id
    /// now; its subfolders' ids change the same way (IMAP ids are paths).
    async fn rename_folder(&self, _folder_id: &str, _name: &str) -> Result<String> {
        Err(folders_unsupported())
    }

    /// Move a folder, with its subfolders and mail, under `parent_id` (top
    /// level when `None`).  Returns its id now.
    async fn move_folder(&self, _folder_id: &str, _parent_id: Option<&str>) -> Result<String> {
        Err(folders_unsupported())
    }

    /// Delete a folder with its subfolders.  With `trash_id`, what can be
    /// kept goes there: the folder itself (Graph), or its mail (IMAP; Gmail
    /// keeps it in All Mail, as deleting a label does).  Without, everything
    /// is deleted for good.
    async fn delete_folder(&self, _folder_id: &str, _trash_id: Option<&str>) -> Result<()> {
        Err(folders_unsupported())
    }

    /// Bring one folder up to date, pushing results into `sink`.  Returns the
    /// new cursor to pass next time.
    async fn sync_folder(&self, req: SyncRequest<'_>, sink: &mut dyn SyncSink) -> Result<serde_json::Value>;

    async fn fetch_body(&self, msg: &MessageRef) -> Result<FetchedBody>;

    /// The message's attached files (not inline images), for forwarding.
    async fn fetch_attachments(&self, _msg: &MessageRef) -> Result<Vec<FileAttachment>> {
        Ok(Vec::new())
    }

    /// The message's attached files (not inline images), without their data.
    async fn list_attachments(&self, _msg: &MessageRef) -> Result<Vec<MessageAttachment>> {
        Ok(Vec::new())
    }

    /// One attached file's data (`attachment_id` from `list_attachments`).
    async fn fetch_attachment(&self, _msg: &MessageRef, _attachment_id: &str) -> Result<Vec<u8>> {
        Err(anyhow::anyhow!(crate::MailError::NotFound("This account can't download attachments".into())))
    }

    /// The whole message as received (RFC 5322), for forwarding it as an
    /// attachment (phishing reports).
    async fn fetch_raw(&self, _msg: &MessageRef) -> Result<Vec<u8>> {
        Err(anyhow::anyhow!(crate::MailError::Invalid("This account can't download the original message".into())))
    }

    /// Up to `limit` messages of a folder older than `before` (RFC 3339; the
    /// oldest cached message's date), newest first, skipping `known` remote
    /// ids.  Used to show mail from beyond the sync window on request.
    async fn fetch_older(
        &self,
        _folder_id: &str,
        _before: &str,
        _known: &HashSet<String>,
        _limit: u32,
    ) -> Result<Vec<RemoteMessage>> {
        Ok(Vec::new())
    }

    async fn set_flag(&self, msg: &MessageRef, change: FlagChange) -> Result<()>;

    /// Mark every message in a folder read on the server (including mail
    /// outside the sync window).  Can take long (Graph sets each message on
    /// its own): report progress, and return early (`Ok`) once
    /// `job.stopped()`.
    async fn mark_folder_read(&self, folder_id: &str, job: &dyn JobProgress) -> Result<()>;

    /// Move to another folder.  Returns the message's id there when the
    /// provider knows it (Graph: the same immutable id); `None` otherwise.
    async fn move_message(&self, msg: &MessageRef, to_folder_id: &str) -> Result<Option<String>>;

    /// Report a message to the server's filter: junk or phishing (moving it
    /// to `to_folder_id`, the Junk folder) or not junk (moving it to the
    /// Inbox).  When it's already there it stays put.  The default just
    /// moves it, which is what trains the filter on most servers.
    async fn report_message(&self, msg: &MessageRef, _kind: ReportKind, to_folder_id: &str) -> Result<Reported> {
        let remote_id = if msg.folder_id == to_folder_id {
            Some(msg.remote_id.clone())
        } else {
            self.move_message(msg, to_folder_id).await?
        };
        Ok(Reported { folder_id: to_folder_id.to_string(), remote_id })
    }

    /// Id of the message with this RFC 5322 Message-ID in a folder (used to
    /// undo a delete when the moved message's id isn't known).
    async fn find_message(&self, _folder_id: &str, _internet_message_id: &str) -> Result<Option<String>> {
        Ok(None)
    }

    /// Store a message's tags on the server, if the provider has tags
    /// (Graph: categories).  Others keep tags local.
    async fn set_tags(&self, _msg: &MessageRef, _tags: &[String]) -> Result<()> {
        Ok(())
    }

    /// The account's tag list with colours (Graph: master categories), or
    /// `None` if the provider has none.
    async fn tag_definitions(&self) -> Result<Option<Vec<TagDefinition>>> {
        Ok(None)
    }

    /// Add a tag to the account's tag list (no-op if it exists).
    async fn create_tag_definition(&self, _tag: &TagDefinition) -> Result<()> {
        Ok(())
    }

    /// Change a tag's colour in the account's tag list (adding it if it's missing).
    async fn update_tag_definition(&self, _tag: &TagDefinition) -> Result<()> {
        Ok(())
    }

    async fn delete_permanently(&self, msg: &MessageRef) -> Result<()>;

    /// Remove the server copy of a local draft (sent or discarded).
    /// `remote_id` is what `save_draft` returned for it.  Providers that also
    /// find drafts another way (IMAP: by `X-Draft-Id`) override this.
    async fn discard_draft(&self, drafts_folder_id: &str, _draft_id: &str, remote_id: Option<&str>) -> Result<()> {
        match remote_id {
            Some(remote_id) => {
                let msg = MessageRef { folder_id: drafts_folder_id.to_string(), remote_id: remote_id.to_string() };
                self.delete_permanently(&msg).await
            }
            None => Ok(()),
        }
    }

    /// Move a draft's server copy from Drafts to Trash (deleted, as Outlook
    /// does), returning its id there when known.  `remote_id` as for
    /// `discard_draft`; providers that find drafts another way override this.
    async fn trash_draft(
        &self,
        drafts_folder_id: &str,
        trash_folder_id: &str,
        _draft_id: &str,
        remote_id: Option<&str>,
    ) -> Result<Option<String>> {
        match remote_id {
            Some(remote_id) => {
                let msg = MessageRef { folder_id: drafts_folder_id.to_string(), remote_id: remote_id.to_string() };
                self.move_message(&msg, trash_folder_id).await
            }
            None => Ok(None),
        }
    }

    /// Move a draft's server copy back from Trash to Drafts (`remote_id`:
    /// what `trash_draft` returned), returning its id there when known.
    async fn untrash_draft(
        &self,
        trash_folder_id: &str,
        drafts_folder_id: &str,
        _draft_id: &str,
        remote_id: Option<&str>,
    ) -> Result<Option<String>> {
        match remote_id {
            Some(remote_id) => {
                let msg = MessageRef { folder_id: trash_folder_id.to_string(), remote_id: remote_id.to_string() };
                self.move_message(&msg, drafts_folder_id).await
            }
            None => Ok(None),
        }
    }

    /// Create or replace the server copy of a local draft.  `remote_id` is
    /// what this returned for the draft last time (or the copy a draft
    /// taken over from elsewhere came from).  Returns the new copy's id to
    /// remember, `None` when it isn't known.
    async fn save_draft(
        &self,
        drafts_folder_id: &str,
        draft_id: &str,
        remote_id: Option<&str>,
        msg: &OutgoingMessage,
    ) -> Result<Option<String>>;

    /// Send `msg`.  `draft_remote_id` is the server copy of the draft being
    /// sent (from `save_draft`), which providers may send directly.
    async fn send(&self, msg: &OutgoingMessage, draft_remote_id: Option<&str>) -> Result<()>;

    /// Whether `send` sends the draft's server copy itself when given its
    /// id, so none is left in Drafts (Graph).  Otherwise the copy is
    /// removed after sending.
    fn sends_server_draft(&self) -> bool {
        false
    }

    /// Whether the server can hold a message and send it later itself
    /// (scheduled send), so it goes even while Tokushi isn't running.
    fn can_schedule(&self) -> bool {
        false
    }

    /// First half of handing a message to the server for later: put it on
    /// the server as a draft that's to go at `at` (UTC, RFC 3339), without
    /// sending it.  Returns its server id.  On failure nothing is left
    /// behind (a draft this created is removed).
    async fn prepare_scheduled(&self, _msg: &OutgoingMessage, _draft_remote_id: Option<&str>, _at: &str) -> Result<String> {
        Err(anyhow::anyhow!(crate::MailError::Invalid("This account can't schedule mail on the server".into())))
    }

    /// Second half: submit the prepared message; the server holds it until
    /// its time.
    async fn submit_scheduled(&self, _remote_id: &str) -> Result<()> {
        Err(anyhow::anyhow!(crate::MailError::Invalid("This account can't schedule mail on the server".into())))
    }

    /// Where a message handed to the server is now.
    async fn scheduled_state(&self, _remote_id: &str) -> Result<ScheduledState> {
        Err(anyhow::anyhow!(crate::MailError::Invalid("This account can't schedule mail on the server".into())))
    }

    /// Take back a message handed to the server: `true` if it hadn't gone
    /// (it's deleted from the server), `false` if it already went.
    async fn unschedule(&self, _remote_id: &str) -> Result<bool> {
        Err(anyhow::anyhow!(crate::MailError::Invalid("This account can't schedule mail on the server".into())))
    }

    /// Search the server, including mail outside the cached window.  Returns
    /// `(folder_id, message)` hits, or `None` if the provider can't search.
    async fn search(&self, _text: &str) -> Result<Option<Vec<(String, RemoteMessage)>>> {
        Ok(None)
    }

    /// How often the Inbox can be checked between full sync cycles, for
    /// providers where an up-to-date folder costs next to nothing to check
    /// (Graph delta).  `None`: only full cycles.
    fn inbox_check_interval(&self) -> Option<std::time::Duration> {
        None
    }

    /// Whether the server can tell us about changes as they happen
    /// ([`wait_for_change`](Self::wait_for_change)).
    fn supports_push(&self) -> bool {
        false
    }

    /// Wait until the server reports a change in the folder (IMAP IDLE).
    /// `Ok(true)`: something changed (new mail, deletions, flags), so sync it.
    /// `Ok(false)`: nothing happened for a while; call again.  Fails with
    /// [`MailError::Invalid`](crate::MailError::Invalid) when the server can't push.
    async fn wait_for_change(&self, _folder_id: &str) -> Result<bool> {
        Err(anyhow::anyhow!(crate::MailError::Invalid("This account can't push changes".into())))
    }

    /// Release connections (account removed or app shutting down).
    async fn close(&self) {}

    /// What a meeting email (invitation, cancellation, answer) is about;
    /// `None` for other mail.
    /// The meeting message (iCalendar) in an email, downloading it (for
    /// mail cached before these were recorded).
    async fn calendar_part(&self, _msg: &MessageRef) -> Result<Option<String>> {
        Ok(None)
    }

    async fn meeting_invite(&self, _msg: &MessageRef) -> Result<Option<crate::calendar::RemoteInvite>> {
        Ok(None)
    }

    /// The account's calendars, when this provider also serves them (Graph).
    fn calendar(&self) -> Option<std::sync::Arc<dyn crate::calendar::CalendarProvider>> {
        None
    }
}
