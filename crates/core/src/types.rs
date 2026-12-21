//! DTOs shared with the frontend (exported to TypeScript via specta).

use serde::{Deserialize, Serialize};
use specta::Type;

/// A mailbox folder.  `id` is the provider's identifier (IMAP: mailbox path;
/// Graph: folder id) and is what the UI uses as a key; `name` is the display
/// path, split on `delimiter` for the tree.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Folder {
    pub id:          String,
    pub name:        String,
    pub delimiter:   Option<String>,
    /// Inbox, Sent, Drafts, Trash, Junk, Archive, ...
    pub special_use: Option<String>,
    /// Unread messages (from the store; providers leave it `None`).
    #[serde(default)]
    pub unread_count: Option<u32>,
    /// Messages in the folder on the server, including mail outside the
    /// sync window (from the store, once synced; providers leave it `None`).
    #[serde(default)]
    pub total_count: Option<u32>,
    /// A built-in folder (Inbox, Sent, Trash, ..., Gmail's `[Gmail]`) that
    /// can't be renamed, moved or deleted (from the store; providers leave
    /// it `false`).
    #[serde(default)]
    pub system: bool,
}

/// A cached folder whose id changed when it (or a folder above it) was
/// renamed or moved (IMAP ids are paths; Graph ids never change).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct FolderIdChange {
    pub from: String,
    pub to:   String,
}

/// One folder of one account (a unified inbox spans several).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct FolderRef {
    pub account_id: String,
    pub folder_id:  String,
}

/// Server-side message state mirrored locally.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Type)]
pub struct Flags {
    pub read:      bool,
    pub flagged:   bool,
    /// Exchange `$Pinned`.
    pub pinned:    bool,
    /// Exchange `$FollowUpComplete` ("Mark as complete").
    pub completed: bool,
}

/// Order of a message list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum MessageSort {
    #[default]
    Newest,
    Oldest,
    /// Sender name (or address), A–Z; newest first within a sender.
    Sender,
    /// Subject, A–Z; newest first within a subject.
    Subject,
}

/// Which messages a list shows and in what order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Type)]
pub struct MessageQuery {
    pub sort:         MessageSort,
    pub unread_only:  bool,
    pub flagged_only: bool,
}

/// One row of a message list.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct MessageSummary {
    /// Local id; stable while the message stays in this folder.
    pub id:                  i64,
    pub account_id:          String,
    pub folder_id:           String,
    pub subject:             String,
    pub from_name:           String,
    pub from_address:        String,
    /// RFC 3339, UTC.
    pub date:                String,
    pub is_read:             bool,
    pub is_flagged:          bool,
    pub is_pinned:           bool,
    pub is_completed:        bool,
    pub has_attachments:     bool,
    pub preview:             String,
    /// RFC 2822 Message-ID (threading, Graph lookups).
    pub internet_message_id: Option<String>,
    /// Tags in the order applied (Outlook categories for Graph accounts).
    pub tags:                Vec<String>,
    /// Conversation (thread) this message belongs to.
    pub conversation_id:     Option<String>,
    /// Messages in the conversation across the account's folders (Sent
    /// included; Trash, Junk and Drafts not), counting this one.
    pub thread_count:        u32,
    /// Your reply or forward to this message: the next message in its
    /// conversation, when you sent it.
    pub response:            Option<Response>,
    /// Recipients, `Name <addr>, ...` (empty until synced with them).
    pub to_addresses:        String,
    pub cc_addresses:        String,
}

/// A message you sent in answer to another (`MessageSummary::response`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Response {
    pub kind: ResponseKind,
    /// When you sent it (RFC 3339, UTC).
    pub date: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ResponseKind {
    Replied,
    /// Its subject starts with "Fw:" or "Fwd:".
    Forwarded,
}

/// A search of cached mail (the search box; see `crate::search` for what it
/// understands).
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct SearchRequest {
    pub account_ids:      Vec<String>,
    /// Only this folder (else every folder of those accounts).
    pub folder:           Option<FolderRef>,
    pub text:             String,
    pub query:            MessageQuery,
    /// Only mail with files, and words match file names too (the
    /// Attachments tab).
    pub attachments_only: bool,
    pub limit:            u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Type)]
pub struct SearchResults {
    pub messages:  Vec<MessageSummary>,
    /// Close matches, after the results: for a property search (`from:`,
    /// `subject:`, ...), mail that matches it loosely (to or mentioning
    /// that person, the words anywhere).
    pub related:   Vec<MessageSummary>,
    /// What matched where the list can't show it (text, recipients, files).
    pub hits:      Vec<SearchHit>,
    /// Words to mark in the list.
    pub highlight: Vec<String>,
    /// Parts of the search that couldn't be read.
    pub warnings:  Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct SearchHit {
    pub message_id:  i64,
    pub kind:        SearchHitKind,
    /// A bit of the text around the match, or the recipient that matched.
    pub text:        String,
    /// File names (attachment searches), matching ones first.
    pub attachments: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SearchHitKind {
    Body,
    To,
    Cc,
    Attachment,
}

/// Someone mail was exchanged with, found by a search.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct PersonResult {
    pub name:    String,
    pub address: String,
    /// Messages from or to them in the cache.
    pub count:   u32,
}

/// A draft deleted with `MailService::trash_draft`, for `restore_draft`.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct TrashedDraft {
    pub account_id:      String,
    pub draft_id:        String,
    /// Where its server copy went (Trash / Deleted Items); `None` when it
    /// had none, or the account has no Trash (the copy was deleted).
    pub trash_folder_id: Option<String>,
    /// The copy's id there, when the server reports it (Graph).
    pub remote_id:       Option<String>,
}

/// What a delete (or a junk report) did, so it can be undone: the message
/// moves back from `trash_folder_id` (Trash, or Junk / Inbox after a report).
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct DeletedMessage {
    pub account_id:          String,
    /// Folder the message was deleted from.
    pub folder_id:           String,
    /// Folder it went to.
    pub trash_folder_id:     String,
    /// Local id, kept when the provider reports the moved message's id
    /// (Graph); otherwise the message re-syncs under a new id after undo.
    pub message_id:          Option<i64>,
    pub internet_message_id: Option<String>,
}

/// How a message is reported to the mail server's filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ReportKind {
    /// Spam: moved to Junk.
    Junk,
    /// Phishing (Outlook tells Microsoft; elsewhere treated as junk and
    /// marked `$Phishing`): moved to Junk.
    Phishing,
    /// A good message the filter caught: moved to the Inbox.
    NotJunk,
}

/// A tag the account defines (Outlook master category for Graph accounts).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct TagDefinition {
    pub name:  String,
    /// `#rrggbb`, or `None` when the server has no colour for it.
    pub color: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct MessageBody {
    pub html: Option<String>,
    pub text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct MessageTags {
    pub message_id: i64,
    /// In the order applied; last = most recent.
    pub tags:       Vec<String>,
}

/// A file attached to a received message.  Its data is downloaded when it's
/// opened or saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct MessageAttachment {
    /// The provider's id for the file within its message (Graph: attachment
    /// id; IMAP: position among the message's files).
    pub id:           String,
    pub name:         String,
    pub content_type: String,
    /// Bytes (approximate for IMAP before download: encoded size).
    pub size:         u32,
}

/// A file attached to a draft (its data stays in the backend).
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct DraftAttachment {
    pub id:           String,
    pub draft_id:     String,
    pub name:         String,
    pub content_type: String,
    pub size:         u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct Draft {
    pub id:              String,
    pub account_id:      String,
    /// Local id of the message this replies to (or forwards: then
    /// `in_reply_to` is empty).
    pub reply_to_id:     Option<i64>,
    /// Folder of the message this replies to.
    pub folder_id:       Option<String>,
    pub to_address:      String,
    pub cc_address:      String,
    pub bcc_address:     String,
    pub attachments:     Vec<DraftAttachment>,
    pub subject:         String,
    pub body_html:       Option<String>,
    pub body_text:       String,
    pub in_reply_to:     Option<String>,
    pub is_html_capable: bool,
    /// Closed with Save: out of the draft bar until it's opened again.
    pub closed:          bool,
    pub created_at:      String,
    pub updated_at:      String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct DraftInput {
    pub id:              String,
    pub account_id:      String,
    pub reply_to_id:     Option<i64>,
    pub folder_id:       Option<String>,
    pub to_address:      String,
    pub cc_address:      String,
    pub bcc_address:     String,
    pub subject:         String,
    pub body_html:       Option<String>,
    pub body_text:       String,
    pub in_reply_to:     Option<String>,
    pub is_html_capable: bool,
}

/// A message to send.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct OutgoingInput {
    pub account_id:  String,
    pub to_address:  String,
    pub cc_address:  String,
    pub bcc_address: String,
    pub subject:     String,
    /// Rich HTML body; `None` sends plain text only.
    pub body_html:   Option<String>,
    pub body_text:   String,
    pub in_reply_to: Option<String>,
    /// Local id of the message this replies to; its text is quoted below
    /// the reply.
    pub reply_to_id: Option<i64>,
    /// Local draft to delete after a successful send (its attachments go
    /// with the message).
    pub draft_id:    Option<String>,
    /// When to send (UTC, RFC 3339); now when absent or past.  Until then
    /// the message waits in the outbox and can be taken back.
    pub send_at:     Option<String>,
    /// Chosen with Send later (rather than the account's short delay): the
    /// server holds it where it can.
    #[serde(default)]
    pub scheduled:   bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum OutboxStatus {
    /// Waiting for its send time.
    Queued,
    Sending,
    Sent,
    /// Not sent; the draft is kept.
    Failed,
}

/// A message in the outbox (see `MailService::send`).
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct OutboxItem {
    pub id:          String,
    pub account_id:  String,
    pub draft_id:    Option<String>,
    /// Local id of the message it replies to or forwards.
    pub reply_to_id: Option<i64>,
    /// A reply (it joins the original's conversation).
    pub is_reply:    bool,
    pub to_address:  String,
    pub subject:     String,
    /// The start of the text.
    pub preview:     String,
    /// When it goes (UTC, RFC 3339).
    pub send_at:     String,
    /// Chosen with Send later.
    pub scheduled:   bool,
    /// The server holds it and sends it itself (Outlook), so it goes even
    /// while Tokushi isn't running.
    pub on_server:   bool,
    pub status:      OutboxStatus,
    /// Why it failed.
    pub error:       Option<crate::error::ApiError>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SyncState {
    Idle,
    Syncing,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct SyncProgress {
    pub done:  u32,
    /// Total to fetch, when the provider knows it.
    pub total: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct SyncStatus {
    pub account_id:     String,
    pub state:          SyncState,
    /// Folder currently syncing.
    pub folder_id:      Option<String>,
    /// Download progress in `folder_id` (initial sync / back-fill).
    pub progress:       Option<SyncProgress>,
    /// RFC 3339 UTC time of the last fully successful sync.
    pub last_synced_at: Option<String>,
    pub error:          Option<String>,
}

impl SyncStatus {
    pub fn idle(account_id: &str) -> Self {
        Self {
            account_id: account_id.to_string(),
            state: SyncState::Idle,
            folder_id: None,
            progress: None,
            last_synced_at: None,
            error: None,
        }
    }
}

/// Input for adding a password-authenticated (IMAP/SMTP) account.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct NewPasswordAccount {
    pub provider:      crate::account::ProviderKind,
    pub display_name:  String,
    pub email:         String,
    pub password:      String,
    pub config:        crate::account::ServerConfig,
    pub sync_lookback: crate::account::SyncLookback,
    /// Sync its mail / its calendars.
    pub use_mail:      bool,
    pub use_calendar:  bool,
}
