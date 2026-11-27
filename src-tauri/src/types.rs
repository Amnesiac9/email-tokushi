use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub email: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Folder {
    pub name: String,
    pub delimiter: Option<String>,
    pub special_use: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MessageMeta {
    pub uid: u32,
    pub subject: String,
    pub from_name: String,
    pub from_address: String,
    pub date: String,
    pub is_read: bool,
    pub has_attachments: bool,
    pub preview: String,
    /// IMAP `\Flagged` — mirrors Outlook "Flag for follow-up".
    pub is_flagged: bool,
    /// IMAP `$Pinned` keyword — mirrors Outlook pinned messages (Exchange Online).
    pub is_pinned: bool,
    /// IMAP `$FollowUpComplete` keyword — mirrors Outlook "Mark as Complete" (Exchange Online).
    pub is_completed: bool,
    /// RFC 2822 Message-ID header value (e.g. `<ABC@outlook.com>`).
    /// Used to look up the message via Microsoft Graph API.
    pub internet_message_id: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MessageBody {
    pub html: Option<String>,
    pub text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DraftRow {
    pub id:              String,
    pub account_id:      String,
    pub reply_to_uid:    Option<i64>,
    pub folder_name:     Option<String>,
    pub to_address:      String,
    pub subject:         String,
    pub body_html:       Option<String>,
    pub body_text:       String,
    pub in_reply_to:     Option<String>,
    pub is_html_capable: bool,
    pub created_at:      String,
    pub updated_at:      String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboxRow {
    pub id:         String,
    pub to_address: String,
    pub subject:    String,
    pub status:     String,
    pub error_msg:  Option<String>,
    pub created_at: String,
}

/// Local tags applied to one message, in the order they were applied.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MessageTags {
    pub account_id:  String,
    pub folder_name: String,
    pub uid:         u32,
    pub tags:        Vec<String>,
}
