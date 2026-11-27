//! The contract every mail backend (IMAP, Microsoft Graph, ...) implements.

use std::collections::HashMap;

use anyhow::Result;
use async_trait::async_trait;
use chrono::NaiveDate;

use crate::types::{Flags, Folder, MessageBody, TagDefinition};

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
}

pub struct FetchedBody {
    pub body:          MessageBody,
    /// `cid` (lower-case, no angle brackets) → `data:` URI.
    pub inline_images: HashMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlagChange {
    Read(bool),
    Flagged(bool),
    Pinned(bool),
    /// Completing also clears `Flagged`.
    Completed(bool),
}

/// A message to send or save as a draft.
#[derive(Debug, Clone)]
pub struct OutgoingMessage {
    pub from_name:    String,
    pub from_address: String,
    pub to_address:   String,
    pub subject:      String,
    pub body_html:    Option<String>,
    pub body_text:    String,
    pub in_reply_to:  Option<String>,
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

#[async_trait]
pub trait MailProvider: Send + Sync {
    /// Check that the account can connect and authenticate (add-account flow).
    async fn verify(&self) -> Result<()>;

    async fn list_folders(&self) -> Result<Vec<Folder>>;

    /// Bring one folder up to date, pushing results into `sink`.  Returns the
    /// new cursor to pass next time.
    async fn sync_folder(&self, req: SyncRequest<'_>, sink: &mut dyn SyncSink) -> Result<serde_json::Value>;

    async fn fetch_body(&self, msg: &MessageRef) -> Result<FetchedBody>;

    async fn set_flag(&self, msg: &MessageRef, change: FlagChange) -> Result<()>;

    /// Move to another folder.  Returns the message's id there when the
    /// provider knows it (Graph: the same immutable id); `None` otherwise.
    async fn move_message(&self, msg: &MessageRef, to_folder_id: &str) -> Result<Option<String>>;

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

    async fn delete_permanently(&self, msg: &MessageRef) -> Result<()>;

    /// Create or replace the server copy of a local draft.  `remote_id` is
    /// what this returned for the draft last time; providers that track
    /// drafts by id (Graph) return the id to remember, others `None`.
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

    /// Release connections (account removed or app shutting down).
    async fn close(&self) {}
}
