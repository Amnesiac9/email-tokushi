use anyhow::Result;
use crate::types::{Folder, MessageMeta, MessageBody};
use super::client::ImapSession;

// ── Folders ───────────────────────────────────────────────────────────────────

pub async fn list_folders(session: &mut ImapSession) -> Result<Vec<Folder>> {
    let names = session.list(Some(""), Some("*")).await?;

    let folders = names
        .iter()
        .map(|name| {
            let special_use = detect_special_use(name.name(), &name.attributes());
            Folder {
                name: name.name().to_string(),
                delimiter: name.delimiter().map(|c| c.to_string()),
                special_use,
            }
        })
        .collect();

    Ok(folders)
}

fn detect_special_use(
    name: &str,
    attrs: &[async_imap::types::NameAttribute],
) -> Option<String> {
    use async_imap::types::NameAttribute;

    for attr in attrs {
        let kind = match attr {
            NameAttribute::Inbox      => Some("Inbox"),
            NameAttribute::Sent       => Some("Sent"),
            NameAttribute::Drafts     => Some("Drafts"),
            NameAttribute::Trash      => Some("Trash"),
            NameAttribute::Junk       => Some("Junk"),
            NameAttribute::Archive    => Some("Archive"),
            NameAttribute::Flagged    => Some("Starred"),
            _                         => None,
        };
        if let Some(k) = kind {
            return Some(k.to_string());
        }
    }

    // Fall back to name-based detection
    let lower = name.to_lowercase();
    if lower == "inbox"                      { return Some("Inbox".into()); }
    if lower.contains("sent")               { return Some("Sent".into()); }
    if lower.contains("draft")              { return Some("Drafts".into()); }
    if lower.contains("trash") || lower.contains("deleted") { return Some("Trash".into()); }
    if lower.contains("junk") || lower.contains("spam")     { return Some("Junk".into()); }
    if lower.contains("archive")            { return Some("Archive".into()); }

    None
}

// ── Messages ──────────────────────────────────────────────────────────────────

pub async fn fetch_message_list(
    session: &mut ImapSession,
    folder: &str,
    offset: u32,
    limit: u32,
) -> Result<Vec<MessageMeta>> {
    let mailbox = session.select(folder).await?;
    let total = mailbox.exists;

    if total == 0 {
        return Ok(vec![]);
    }

    // Fetch newest messages first using sequence numbers (not UIDs for simplicity)
    // Sequence numbers are 1-based; most recent = total, oldest = 1
    let end = total.saturating_sub(offset);
    if end == 0 {
        return Ok(vec![]);
    }
    let start = end.saturating_sub(limit - 1).max(1);

    let fetch_set = format!("{}:{}", start, end);
    let fetches = session
        .fetch(&fetch_set, "(FLAGS ENVELOPE BODY.PEEK[TEXT]<0.200>)")
        .await?;

    let mut messages: Vec<MessageMeta> = fetches
        .iter()
        .filter_map(|f| parse_message_meta(f))
        .collect();

    // Reverse so newest is first
    messages.reverse();
    Ok(messages)
}

fn parse_message_meta(fetch: &async_imap::types::Fetch) -> Option<MessageMeta> {
    let envelope = fetch.envelope()?;

    let subject = envelope
        .subject
        .as_ref()
        .map(|b| decode_mime_text(b))
        .unwrap_or_default();

    let (from_name, from_address) = envelope
        .from
        .as_ref()
        .and_then(|v| v.first())
        .map(|addr| {
            let name = addr
                .name
                .as_ref()
                .map(|b| decode_mime_text(b))
                .unwrap_or_default();
            let mailbox = addr
                .mailbox
                .as_ref()
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .unwrap_or_default();
            let host = addr
                .host
                .as_ref()
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .unwrap_or_default();
            let email = if host.is_empty() {
                mailbox
            } else {
                format!("{}@{}", mailbox, host)
            };
            (name, email)
        })
        .unwrap_or_default();

    let date = envelope
        .date
        .as_ref()
        .map(|b| parse_date(b))
        .unwrap_or_else(|| chrono::Utc::now().to_rfc3339());

    let is_read = fetch
        .flags()
        .any(|f| matches!(f, async_imap::types::Flag::Seen));

    let preview = fetch
        .text()
        .map(|b| {
            let s = String::from_utf8_lossy(b);
            s.chars().take(160).collect::<String>()
        })
        .unwrap_or_default();

    let uid = fetch.uid.unwrap_or_else(|| fetch.message);

    Some(MessageMeta {
        uid,
        subject,
        from_name,
        from_address,
        date,
        is_read,
        has_attachments: false, // TODO: check BODYSTRUCTURE for attachments
        preview,
    })
}

// ── Message body ──────────────────────────────────────────────────────────────

pub async fn fetch_message_body(
    session: &mut ImapSession,
    folder: &str,
    uid: u32,
) -> Result<MessageBody> {
    session.select(folder).await?;

    let fetches = session
        .uid_fetch(uid.to_string(), "BODY[]")
        .await?;

    let raw = fetches
        .iter()
        .next()
        .and_then(|f| f.body())
        .map(|b| b.to_vec())
        .unwrap_or_default();

    parse_body_from_raw(&raw)
}

fn parse_body_from_raw(raw: &[u8]) -> Result<MessageBody> {
    // Split headers from body at the first blank line
    let raw_str = String::from_utf8_lossy(raw);
    let (headers, body) = if let Some(pos) = raw_str.find("\r\n\r\n") {
        (&raw_str[..pos], &raw_str[pos + 4..])
    } else if let Some(pos) = raw_str.find("\n\n") {
        (&raw_str[..pos], &raw_str[pos + 2..])
    } else {
        ("", raw_str.as_ref())
    };

    let content_type = headers
        .lines()
        .find(|l| l.to_lowercase().starts_with("content-type:"))
        .map(|l| l.to_lowercase())
        .unwrap_or_default();

    if content_type.contains("text/html") {
        Ok(MessageBody { html: Some(body.to_string()), text: None })
    } else if content_type.contains("multipart/") {
        // Extract first text/html part from multipart
        let (html, text) = extract_multipart(headers, body);
        Ok(MessageBody { html, text })
    } else {
        // Plain text or unknown — wrap in minimal HTML for consistent rendering
        Ok(MessageBody { html: None, text: Some(body.to_string()) })
    }
}

fn extract_multipart(headers: &str, body: &str) -> (Option<String>, Option<String>) {
    let boundary = headers
        .lines()
        .find(|l| l.to_lowercase().contains("boundary="))
        .and_then(|l| {
            let start = l.find("boundary=")? + 9;
            let rest = &l[start..];
            let val = rest.trim_matches('"').split(';').next()?.trim();
            Some(val.to_string())
        });

    let Some(boundary) = boundary else {
        return (None, Some(body.to_string()));
    };

    let delimiter = format!("--{}", boundary);
    let mut html_part: Option<String> = None;
    let mut text_part: Option<String> = None;

    for part in body.split(&delimiter) {
        let part = part.trim_start_matches('-').trim();
        if part.is_empty() || part == "--" {
            continue;
        }

        let (part_headers, part_body) = if let Some(pos) = part.find("\r\n\r\n") {
            (&part[..pos], &part[pos + 4..])
        } else if let Some(pos) = part.find("\n\n") {
            (&part[..pos], &part[pos + 2..])
        } else {
            continue;
        };

        let ct = part_headers
            .lines()
            .find(|l| l.to_lowercase().starts_with("content-type:"))
            .map(|l| l.to_lowercase())
            .unwrap_or_default();

        let encoding = part_headers
            .lines()
            .find(|l| l.to_lowercase().contains("content-transfer-encoding:"))
            .map(|l| l.to_lowercase())
            .unwrap_or_default();

        let decoded = if encoding.contains("base64") {
            let clean: String = part_body.chars().filter(|c| !c.is_whitespace()).collect();
            use base64::Engine;
            base64::engine::general_purpose::STANDARD
                .decode(clean.as_bytes())
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_else(|_| part_body.to_string())
        } else if encoding.contains("quoted-printable") {
            decode_quoted_printable(part_body)
        } else {
            part_body.to_string()
        };

        if ct.contains("text/html") && html_part.is_none() {
            html_part = Some(decoded);
        } else if ct.contains("text/plain") && text_part.is_none() {
            text_part = Some(decoded);
        }
    }

    (html_part, text_part)
}

// ── Helpers ───────────────────────────────────────────────────────────────────

fn decode_mime_text(bytes: &[u8]) -> String {
    // Minimal RFC 2047 decode — handles =?utf-8?B?...?= and =?utf-8?Q?...?=
    let s = String::from_utf8_lossy(bytes).into_owned();
    if !s.contains("=?") {
        return s;
    }

    let mut result = String::new();
    let mut remaining = s.as_str();

    while let Some(start) = remaining.find("=?") {
        result.push_str(&remaining[..start]);
        remaining = &remaining[start + 2..];

        let Some(charset_end) = remaining.find('?') else { break };
        let _charset = &remaining[..charset_end];
        remaining = &remaining[charset_end + 1..];

        let encoding = remaining.chars().next().unwrap_or(' ');
        remaining = &remaining[2..]; // skip 'B?' or 'Q?'

        let Some(end) = remaining.find("?=") else { break };
        let encoded = &remaining[..end];
        remaining = &remaining[end + 2..];

        let decoded = match encoding.to_ascii_uppercase() {
            'B' => {
                use base64::Engine;
                base64::engine::general_purpose::STANDARD
                    .decode(encoded)
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .unwrap_or_else(|_| encoded.to_string())
            }
            'Q' => decode_quoted_printable(&encoded.replace('_', " ")),
            _   => encoded.to_string(),
        };
        result.push_str(&decoded);
    }

    result.push_str(remaining);
    result
}

fn decode_quoted_printable(input: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '=' {
            let h1 = chars.next().unwrap_or(' ');
            let h2 = chars.next().unwrap_or(' ');
            if h1 == '\r' || h1 == '\n' {
                // Soft line break — skip
                if h1 == '\r' { chars.next(); } // skip \n
            } else {
                let hex = format!("{}{}", h1, h2);
                if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                    result.push(byte as char);
                }
            }
        } else {
            result.push(c);
        }
    }
    result
}

fn parse_date(bytes: &[u8]) -> String {
    let s = String::from_utf8_lossy(bytes);
    // Try to parse RFC 2822 date
    if let Ok(dt) = chrono::DateTime::parse_from_rfc2822(s.trim()) {
        return dt.to_rfc3339();
    }
    // Return as-is if parsing fails
    s.into_owned()
}
