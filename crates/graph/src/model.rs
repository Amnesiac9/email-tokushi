//! Graph JSON shapes and their mapping to core types.

use serde::Deserialize;
use serde_json::{json, Value};
use tokushi_core::provider::{format_addresses, parse_addresses, FileAttachment, InlineImage, OutgoingMessage, RemoteMessage};
use tokushi_core::types::Flags;

/// Message fields requested for lists and delta sync.
pub const MESSAGE_SELECT: &str =
    "id,subject,from,toRecipients,ccRecipients,receivedDateTime,sentDateTime,isRead,isDraft,flag,hasAttachments,bodyPreview,internetMessageId,categories,conversationId";

// ── Pins ─────────────────────────────────────────────────────────────────────
// Graph has no pin property.  Outlook pins a message by setting both "renew
// time" MAPI properties far into the future (seen on a real mailbox: pinned
// messages carry 4500-09-01 in both; unpinned ones have 0x0F02 = received).

pub const RENEW_TIME: &str = "SystemTime 0x0F01";
pub const RENEW_TIME2: &str = "SystemTime 0x0F02";
pub const PINNED_TIME: &str = "4500-09-01T00:00:00Z";
/// Messages Outlook shows as pinned.  The `cast` is required: a plain string
/// comparison on a SystemTime property is rejected.
pub const PINNED_FILTER: &str =
    "singleValueExtendedProperties/Any(ep: ep/id eq 'SystemTime 0x0F02' and cast(ep/value, Edm.DateTimeOffset) gt 4000-01-01T00:00:00Z)";

/// `PidTagDeferredSendTime`: when Exchange should send a message.  A
/// message sent with it waits on the server (in the Outbox) until then.
pub const DEFERRED_SEND_TIME: &str = "SystemTime 0x3FEF";

/// PATCH body giving a draft its send time (UTC, RFC 3339).
pub fn deferred_send_patch(at: &str) -> Value {
    json!({ "singleValueExtendedProperties": [{ "id": DEFERRED_SEND_TIME, "value": at }] })
}

/// Whether a message (read with the property expanded) has a send time.
pub fn has_deferred_send(message: &Value) -> bool {
    message["singleValueExtendedProperties"]
        .as_array()
        .is_some_and(|props| props.iter().any(|p| p["id"].as_str().is_some_and(|id| id.eq_ignore_ascii_case(DEFERRED_SEND_TIME)) && p["value"].is_string()))
}

/// PATCH body that pins (or, with the received time, unpins) a message.
pub fn renew_time_patch(value: &str) -> Value {
    json!({ "singleValueExtendedProperties": [
        { "id": RENEW_TIME, "value": value },
        { "id": RENEW_TIME2, "value": value },
    ]})
}

// ── Categories ───────────────────────────────────────────────────────────────

/// Outlook's category colours, preset0–preset24, as Outlook 365 and the new
/// Outlook draw them (names from Outlook's colour picker; Graph's own names
/// differ for some, e.g. preset2 "Brown").  `src/lib/tagColors.ts` lists the
/// same colours for the tag picker: keep them in step.
const CATEGORY_PRESETS: [(&str, &str); 25] = [
    ("preset0", "#dc626d"),  // Red
    ("preset1", "#e8825d"),  // Orange
    ("preset2", "#ffcd8f"),  // Peach
    ("preset3", "#fdee65"),  // Yellow
    ("preset4", "#52ce90"),  // Light green
    ("preset5", "#57d2da"),  // Light teal
    ("preset6", "#b6d767"),  // Lime green
    ("preset7", "#5ca9e5"),  // Blue
    ("preset8", "#b1aaeb"),  // Lavender
    ("preset9", "#ee5fb7"),  // Magenta
    ("preset10", "#c5ced1"), // Light gray
    ("preset11", "#4497a9"), // Steel
    ("preset12", "#c3c5bb"), // Warm gray
    ("preset13", "#9fadb1"), // Gray
    ("preset14", "#8f8f8f"), // Dark gray
    ("preset15", "#ac4e5e"), // Dark red
    ("preset16", "#df8e64"), // Dark orange
    ("preset17", "#bc8f6f"), // Brown
    ("preset18", "#dac257"), // Gold
    ("preset19", "#4ca64c"), // Dark green
    ("preset20", "#4bb4b7"), // Teal
    ("preset21", "#85b44c"), // Green
    ("preset22", "#4179a3"), // Navy blue
    ("preset23", "#a589cb"), // Dark purple
    ("preset24", "#c34e98"), // Dark pink
];

pub fn preset_to_hex(preset: &str) -> Option<String> {
    CATEGORY_PRESETS.iter().find(|(p, _)| p.eq_ignore_ascii_case(preset)).map(|(_, hex)| hex.to_string())
}

fn rgb(hex: &str) -> Option<(i32, i32, i32)> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let c = |i: usize| i32::from_str_radix(&h[i..i + 2], 16).ok();
    Some((c(0)?, c(2)?, c(4)?))
}

/// The preset closest to a `#rrggbb` colour (`preset0` if it can't be read).
pub fn hex_to_preset(hex: &str) -> &'static str {
    let Some((r, g, b)) = rgb(hex) else { return "preset0" };
    CATEGORY_PRESETS
        .iter()
        .min_by_key(|(_, p)| {
            let (pr, pg, pb) = rgb(p).expect("valid preset");
            (r - pr).pow(2) + (g - pg).pow(2) + (b - pb).pow(2)
        })
        .map_or("preset0", |(p, _)| p)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutlookCategory {
    #[serde(default)]
    pub id:           String,
    pub display_name: String,
    pub color:        Option<String>,
}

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
    pub categories:          Option<Vec<String>>,
    pub conversation_id:     Option<String>,
    pub to_recipients:       Option<Vec<Recipient>>,
    pub cc_recipients:       Option<Vec<Recipient>>,
}

/// `Name <addr>, ...` for a recipient list.
fn address_list(list: &Option<Vec<Recipient>>) -> Option<String> {
    list.as_ref().map(|list| {
        format_addresses(list.iter().map(|r| {
            (r.email_address.name.as_deref().unwrap_or(""), r.email_address.address.as_deref().unwrap_or(""))
        }))
    })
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
            categories:          self.categories.clone(),
            conversation_id:     self.conversation_id.clone(),
            to:                  address_list(&self.to_recipients),
            cc:                  address_list(&self.cc_recipients),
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
    parse_addresses(to)
        .into_iter()
        .map(|(name, address)| {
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
        "ccRecipients": recipients(&msg.cc_address),
        "bccRecipients": recipients(&msg.bcc_address),
    })
}

/// Graph `fileAttachment` for a small attached file (≤ 3 MB).
pub fn file_attachment_json(file: &FileAttachment) -> Value {
    use base64::Engine;
    json!({
        "@odata.type": "#microsoft.graph.fileAttachment",
        "name": file.name,
        "contentType": file.content_type,
        "contentBytes": base64::engine::general_purpose::STANDARD.encode(&file.data),
        "isInline": false,
    })
}

/// Graph `fileAttachment` for an image the HTML body shows inline.
pub fn inline_attachment_json(image: &InlineImage) -> Value {
    let name = image.content_id.split('@').next().filter(|n| !n.is_empty()).unwrap_or("image");
    json!({
        "@odata.type": "#microsoft.graph.fileAttachment",
        "name": name,
        "contentType": image.content_type,
        "contentBytes": image.base64,
        "contentId": image.content_id,
        "isInline": true,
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

/// `name`, or `name (2)`, `name (3)`, ...: the first no folder in `taken`
/// has (Exchange compares names without case).
pub fn unused_name(name: &str, taken: &[String]) -> String {
    let free = |n: &str| !taken.iter().any(|t| t.to_lowercase() == n.to_lowercase());
    (1..)
        .map(|i| if i == 1 { name.to_string() } else { format!("{name} ({i})") })
        .find(|n| free(n))
        .expect("some suffix is free")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_send_time_is_set_and_read_back() {
        assert_eq!(
            deferred_send_patch("2026-12-01T08:00:00Z"),
            json!({ "singleValueExtendedProperties": [{ "id": "SystemTime 0x3FEF", "value": "2026-12-01T08:00:00Z" }] })
        );
        let read = json!({ "id": "x", "singleValueExtendedProperties": [{ "id": "SystemTime 0x3fef", "value": "2026-12-01T08:00:00Z" }] });
        assert!(has_deferred_send(&read));
        assert!(!has_deferred_send(&json!({ "id": "x", "singleValueExtendedProperties": [] })));
        assert!(!has_deferred_send(&json!({ "id": "x" })));
    }

    #[test]
    fn deleted_folders_get_a_free_name() {
        let taken = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(unused_name("Projects", &taken(&["Old"])), "Projects");
        assert_eq!(unused_name("Projects", &taken(&["projects", "Projects (2)"])), "Projects (3)");
    }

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
            "internetMessageId": "<abc@x.com>",
            "conversationId": "AAQkADU=",
            "toRecipients": [
                { "emailAddress": { "name": "Me", "address": "me@x.com" } },
                { "emailAddress": { "name": "Doe, Jo", "address": "jo@x.com" } }
            ],
            "ccRecipients": []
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
        assert_eq!(r.conversation_id.as_deref(), Some("AAQkADU="));
        assert_eq!(r.to.as_deref(), Some("Me <me@x.com>, \"Doe, Jo\" <jo@x.com>"));
        assert_eq!(r.cc.as_deref(), Some(""));
        assert_eq!(recipients(r.to.as_deref().unwrap()).len(), 2, "quoted names with commas survive a round trip");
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
    fn category_colours_round_trip() {
        assert_eq!(preset_to_hex("preset7").as_deref(), Some("#5ca9e5"));
        assert_eq!(preset_to_hex("Preset24").as_deref(), Some("#c34e98"));
        assert_eq!(preset_to_hex("none"), None);
        for i in 0..25 {
            let preset = format!("preset{i}");
            assert_eq!(hex_to_preset(&preset_to_hex(&preset).unwrap()), preset);
        }
        assert_eq!(hex_to_preset("#5CA9E5"), "preset7");
        // Colours saved by earlier versions find their category.
        assert_eq!(hex_to_preset("#e74c4c"), "preset0", "old red");
        assert_eq!(hex_to_preset("#4a90d9"), "preset7", "old blue");
        assert_eq!(hex_to_preset("#d4614e"), "preset0", "Tokushi coral → red");
        assert_eq!(hex_to_preset("bad"), "preset0");
    }

    #[test]
    fn escapes_odata_strings() {
        assert_eq!(odata_string("<o'neil@x>"), "'<o''neil@x>'");
    }
}
