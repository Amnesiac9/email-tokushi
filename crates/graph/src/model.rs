//! Graph JSON shapes and their mapping to core types.

use serde::Deserialize;
use serde_json::{json, Value};
use tokushi_core::provider::{OutgoingMessage, RemoteMessage};
use tokushi_core::types::Flags;

/// Message fields requested for lists and delta sync.
pub const MESSAGE_SELECT: &str =
    "id,subject,from,receivedDateTime,sentDateTime,isRead,isDraft,flag,hasAttachments,bodyPreview,internetMessageId";

#[derive(Debug, Deserialize)]
pub struct Page<T> {
    #[serde(default = "Vec::new")]
    pub value:      Vec<T>,
    #[serde(rename = "@odata.nextLink")]
    pub next_link:  Option<String>,
    #[serde(rename = "@odata.deltaLink")]
    pub delta_link: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailAddress {
    pub name:    Option<String>,
    pub address: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recipient {
    #[serde(default)]
    pub email_address: EmailAddress,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FollowupFlag {
    pub flag_status: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphMessage {
    pub id:                  String,
    /// Present (with a reason) when delta reports a deletion.
    #[serde(rename = "@removed")]
    pub removed:             Option<Value>,
    pub subject:             Option<String>,
    pub from:                Option<Recipient>,
    pub received_date_time:  Option<String>,
    pub sent_date_time:      Option<String>,
    pub is_read:             Option<bool>,
    pub flag:                Option<FollowupFlag>,
    pub has_attachments:     Option<bool>,
    pub body_preview:        Option<String>,
    pub internet_message_id: Option<String>,
}

impl GraphMessage {
    /// Apply whatever flag fields this (possibly partial) message carries.
    pub fn apply_flags(&self, flags: &mut Flags) {
        if let Some(read) = self.is_read {
            flags.read = read;
        }
        if let Some(status) = self.flag.as_ref().and_then(|f| f.flag_status.as_deref()) {
            flags.flagged = status == "flagged";
            flags.completed = status == "complete";
        }
    }

    /// Full metadata, or `None` if this is a partial update (no date), which
    /// callers treat as a flag change.  `pinned` is local-only for Graph, so
    /// the caller passes the cached value through.
    pub fn to_remote(&self, pinned: bool) -> Option<RemoteMessage> {
        let date = self.received_date_time.as_deref().or(self.sent_date_time.as_deref())?;
        let date = chrono::DateTime::parse_from_rfc3339(date).ok()?.with_timezone(&chrono::Utc).to_rfc3339();
        let mut flags = Flags { pinned, ..Flags::default() };
        self.apply_flags(&mut flags);
        let from = self.from.as_ref().map(|r| &r.email_address);
        Some(RemoteMessage {
            remote_id:           self.id.clone(),
            subject:             self.subject.clone().unwrap_or_default(),
            from_name:           from.and_then(|a| a.name.clone()).unwrap_or_default(),
            from_address:        from.and_then(|a| a.address.clone()).unwrap_or_default(),
            date,
            flags,
            has_attachments:     self.has_attachments.unwrap_or(false),
            preview:             self.body_preview.as_deref().unwrap_or_default().trim().to_string(),
            internet_message_id: self.internet_message_id.clone(),
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MailFolder {
    pub id:                 String,
    pub display_name:       String,
    #[serde(default)]
    pub child_folder_count: u32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemBody {
    pub content_type: Option<String>,
    pub content:      Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub content_id:    Option<String>,
    pub content_type:  Option<String>,
    /// Base64; only file attachments have it.
    pub content_bytes: Option<String>,
    #[serde(default)]
    pub is_inline:     bool,
}

/// Recipients from a free-form "To" field: `a@b.com, Name <c@d.com>; ...`.
pub fn recipients(to: &str) -> Vec<Value> {
    to.split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|entry| {
            let (name, address) = match (entry.rfind('<'), entry.rfind('>')) {
                (Some(open), Some(close)) if open < close => {
                    (entry[..open].trim().trim_matches('"').trim(), entry[open + 1..close].trim())
                }
                _ => ("", entry),
            };
            if name.is_empty() {
                json!({ "emailAddress": { "address": address } })
            } else {
                json!({ "emailAddress": { "name": name, "address": address } })
            }
        })
        .collect()
}

/// Graph `message` resource for a draft or a message to send.
pub fn outgoing_json(msg: &OutgoingMessage) -> Value {
    let body = match &msg.body_html {
        Some(html) => json!({ "contentType": "html", "content": html }),
        None => json!({ "contentType": "text", "content": msg.body_text }),
    };
    json!({
        "subject": msg.subject,
        "body": body,
        "toRecipients": recipients(&msg.to_address),
    })
}

/// OData string literal (single quotes doubled).
pub fn odata_string(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Folder display name safe to join into a `/`-separated path.
pub fn path_segment(name: &str) -> String {
    name.replace('/', "\u{2215}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_message_json() {
        let m: GraphMessage = serde_json::from_value(json!({
            "id": "AAMk1",
            "subject": "Hello",
            "from": { "emailAddress": { "name": "Ann", "address": "ann@x.com" } },
            "receivedDateTime": "2026-11-27T10:15:00Z",
            "isRead": false,
            "flag": { "flagStatus": "complete" },
            "hasAttachments": true,
            "bodyPreview": "  Hi there ",
            "internetMessageId": "<abc@x.com>"
        }))
        .unwrap();
        let r = m.to_remote(true).unwrap();
        assert_eq!(r.remote_id, "AAMk1");
        assert_eq!((r.from_name.as_str(), r.from_address.as_str()), ("Ann", "ann@x.com"));
        assert_eq!(r.date, "2026-11-27T10:15:00+00:00");
        assert_eq!(r.flags, Flags { read: false, flagged: false, pinned: true, completed: true });
        assert!(r.has_attachments);
        assert_eq!(r.preview, "Hi there");
        assert_eq!(r.internet_message_id.as_deref(), Some("<abc@x.com>"));
    }

    #[test]
    fn partial_updates_only_touch_present_flags() {
        let m: GraphMessage = serde_json::from_value(json!({ "id": "x", "isRead": true })).unwrap();
        assert!(m.to_remote(false).is_none());
        let mut flags = Flags { flagged: true, ..Flags::default() };
        m.apply_flags(&mut flags);
        assert_eq!(flags, Flags { read: true, flagged: true, ..Flags::default() });
    }

    #[test]
    fn parses_recipients() {
        let r = recipients("a@b.com; \"Bo Li\" <bo@c.com>, ");
        assert_eq!(r.len(), 2);
        assert_eq!(r[0]["emailAddress"]["address"], "a@b.com");
        assert_eq!(r[1]["emailAddress"], json!({ "name": "Bo Li", "address": "bo@c.com" }));
    }

    #[test]
    fn escapes_odata_strings() {
        assert_eq!(odata_string("<o'neil@x>"), "'<o''neil@x>'");
    }
}
