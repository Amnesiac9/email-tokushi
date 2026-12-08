//! Pure parsing: FETCH responses → message metadata, MIME → body + inline
//! images, header decoding.  No I/O.

use anyhow::Result;
use async_imap::types::Fetch;
use mailparse::MailHeaderMap;
use tokushi_core::calendar::ical;
use tokushi_core::provider::{format_addresses, FileAttachment, RemoteMessage};
use tokushi_core::types::{Flags, MessageAttachment, MessageBody};

// ── Folders ──────────────────────────────────────────────────────────────────

pub(crate) fn detect_special_use(
    name: &str,
    delimiter: Option<&str>,
    attrs: &[async_imap::types::NameAttribute],
) -> Option<String> {
    use async_imap::types::NameAttribute;

    for attr in attrs {
        // RFC 6154 attributes have their own variants (Gmail: "[Gmail]/Sent Mail").
        match attr {
            NameAttribute::Sent    => return Some("Sent".into()),
            NameAttribute::Drafts  => return Some("Drafts".into()),
            NameAttribute::Trash   => return Some("Trash".into()),
            NameAttribute::Junk    => return Some("Junk".into()),
            NameAttribute::Archive => return Some("Archive".into()),
            NameAttribute::Flagged => return Some("Starred".into()),
            _ => {}
        }
        if let NameAttribute::Extension(ext) = attr {
            match ext.to_lowercase().as_str() {
                "\\sent"      => return Some("Sent".into()),
                "\\drafts"    => return Some("Drafts".into()),
                "\\trash"     => return Some("Trash".into()),
                "\\junk"      => return Some("Junk".into()),
                "\\spam"      => return Some("Junk".into()),
                "\\archive"   => return Some("Archive".into()),
                "\\flagged"   => return Some("Starred".into()),
                "\\important" => return Some("Important".into()),
                _ => {}
            }
        }
    }

    // Name-based fallback (Exchange / Outlook folder names), for top-level
    // folders and those right under the Inbox (Courier's `INBOX.Trash`):
    // a user's `Clients/Deleted` isn't the account's Trash.
    let lower = name.to_lowercase();
    if lower == "inbox"                                          { return Some("Inbox".into()); }
    let lower = match delimiter.filter(|d| !d.is_empty()).and_then(|d| lower.rsplit_once(d)) {
        Some(("inbox", leaf)) => leaf.to_string(),
        Some(_) => return None,
        None => lower,
    };
    if lower.contains("sent items") || lower == "sent"          { return Some("Sent".into()); }
    if lower.contains("draft")                                  { return Some("Drafts".into()); }
    if lower.contains("trash") || lower.contains("deleted")     { return Some("Trash".into()); }
    if lower.contains("junk") || lower.contains("spam")         { return Some("Junk".into()); }
    if lower.contains("archive")                                { return Some("Archive".into()); }

    None
}

// ── Flags ────────────────────────────────────────────────────────────────────

pub(crate) fn flags_from_fetch(fetch: &Fetch) -> Flags {
    use async_imap::types::Flag;
    let mut out = Flags::default();
    for flag in fetch.flags() {
        match flag {
            Flag::Seen    => out.read = true,
            Flag::Flagged => out.flagged = true,
            // Exchange Online keywords for Outlook pinned / "mark as complete".
            Flag::Custom(name) if name.eq_ignore_ascii_case("$Pinned") => out.pinned = true,
            Flag::Custom(name) if name.eq_ignore_ascii_case("$FollowUpComplete") => out.completed = true,
            _ => {}
        }
    }
    out
}

// ── Message metadata ─────────────────────────────────────────────────────────

/// `(name, address)` for an envelope address.
fn envelope_address(addr: &async_imap::imap_proto::types::Address) -> (String, String) {
    let name = addr.name.as_ref().map(|b| decode_mime_text(b)).unwrap_or_default();
    let mailbox = addr.mailbox.as_ref().map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
    let host = addr.host.as_ref().map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
    let email = if host.is_empty() { mailbox } else { format!("{mailbox}@{host}") };
    (name, email)
}

/// `Name <addr>, ...` for an envelope address list.
fn envelope_list(list: &Option<Vec<async_imap::imap_proto::types::Address>>) -> String {
    let pairs: Vec<(String, String)> = list.iter().flatten().map(envelope_address).collect();
    format_addresses(pairs.iter().map(|(n, a)| (n.as_str(), a.as_str())))
}

pub(crate) fn parse_message_meta(fetch: &Fetch) -> Option<RemoteMessage> {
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
            let email = if host.is_empty() { mailbox } else { format!("{}@{}", mailbox, host) };
            (name, email)
        })
        .unwrap_or_default();

    let date = envelope
        .date
        .as_ref()
        .map(|b| parse_date(b))
        .unwrap_or_else(|| chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false));

    let flags = flags_from_fetch(fetch);

    let preview = fetch
        .text()
        .map(|text| preview_from_partial(fetch.header().unwrap_or_default(), text))
        .unwrap_or_default();

    // RFC 2822 Message-ID (e.g. "<ABC123@outlook.com>") — used for Graph API lookups.
    let internet_message_id = envelope
        .message_id
        .as_ref()
        .map(|b| String::from_utf8_lossy(b).trim().to_string())
        .filter(|s| !s.is_empty());

    let uid = fetch.uid?;

    let in_reply_to = envelope.in_reply_to.as_ref().map(|b| String::from_utf8_lossy(b).into_owned());
    let content_type = header_value(fetch.header().unwrap_or_default(), "Content-Type");
    let conversation_id = thread_root(
        &header_value(fetch.header().unwrap_or_default(), "References"),
        in_reply_to.as_deref().unwrap_or_default(),
        internet_message_id.as_deref(),
    );

    Some(RemoteMessage {
        remote_id: uid.to_string(),
        subject,
        from_name,
        from_address,
        date,
        flags,
        has_attachments: likely_has_files(&content_type),
        preview,
        internet_message_id,
        categories: None,
        conversation_id,
        to: Some(envelope_list(&envelope.to)),
        cc: Some(envelope_list(&envelope.cc)),
    })
}

/// Whether a message probably carries files, from its top-level Content-Type
/// (`multipart/mixed`).  A guess until the message is opened: then the parts
/// themselves are listed (signed mail with files is missed until then).
pub(crate) fn likely_has_files(content_type: &str) -> bool {
    mailparse::parse_content_type(content_type).mimetype.eq_ignore_ascii_case("multipart/mixed")
}

fn header_value(headers: &[u8], name: &str) -> String {
    mailparse::parse_headers(headers)
        .ok()
        .and_then(|(h, _)| h.get_first_value(name))
        .unwrap_or_default()
}

/// The first `<...>` Message-ID in a header value.
fn first_message_id(value: &str) -> Option<String> {
    let start = value.find('<')?;
    let end = value[start..].find('>')? + start;
    let id = value[start..=end].trim();
    (id.len() > 2).then(|| id.to_string())
}

/// A thread's key: its root Message-ID, which replies carry first in
/// `References` (else as `In-Reply-To`); a message starting a thread is
/// its own root.
pub(crate) fn thread_root(references: &str, in_reply_to: &str, message_id: Option<&str>) -> Option<String> {
    first_message_id(references)
        .or_else(|| first_message_id(in_reply_to))
        .or_else(|| message_id.map(str::trim).filter(|id| !id.is_empty()).map(String::from))
}


// ── Message body ─────────────────────────────────────────────────────────────

/// A downloaded message, parsed once.
pub struct ParsedMessage {
    pub body:          MessageBody,
    /// Content-ID (lower-case) → `data:` URI for inline images.  `cid:`
    /// references in the HTML are left intact.
    pub inline_images: std::collections::HashMap<String, String>,
    /// Attached files, in [`parse_attachments`] order.
    pub files:         Vec<FileAttachment>,
    /// A meeting message (iCalendar with a `METHOD`) or calendar file.
    pub calendar:      Option<String>,
}

/// The meeting message in a message: a `text/calendar` part when it's an
/// iTIP message (has a `METHOD`), else an attached calendar file (`.ics`).
fn calendar_part(mail: &mailparse::ParsedMail) -> Option<String> {
    fn find(part: &mailparse::ParsedMail, attached: bool) -> Option<String> {
        let ct = part.ctype.mimetype.to_ascii_lowercase();
        if ct.starts_with("multipart/") {
            return part.subparts.iter().find_map(|p| find(p, attached));
        }
        let name = part
            .get_content_disposition()
            .params
            .get("filename")
            .or_else(|| part.ctype.params.get("name"))
            .map(|n| n.to_ascii_lowercase())
            .unwrap_or_default();
        if attached {
            if !ical::is_calendar_file(&name, &ct) {
                return None;
            }
            return ical::calendar_text(&part.get_body_raw().ok()?);
        }
        if ct != "text/calendar" {
            return None;
        }
        let text = String::from_utf8_lossy(&part.get_body_raw().ok()?).into_owned();
        let is_itip = text.lines().any(|l| l.trim_end().to_ascii_uppercase().starts_with("METHOD:"));
        is_itip.then_some(text)
    }
    find(mail, false).or_else(|| find(mail, true))
}

/// Parse downloaded MIME bytes into the body, inline images and files.
pub fn parse_message(raw: &[u8]) -> Result<ParsedMessage> {
    let parsed = mailparse::parse_mail(raw)
        .map_err(|e| anyhow::anyhow!("MIME parse error: {}", e))?;

    let (html, text) = extract_body_parts(&parsed);
    tracing::debug!("ct={:?} html={} text={}",
        parsed.ctype.mimetype,
        html.as_deref().map(|s| s.len()).unwrap_or(0),
        text.as_deref().map(|s| s.len()).unwrap_or(0),);

    let mut inline_images = std::collections::HashMap::new();
    collect_cid_images_recursive(&parsed, &mut inline_images);
    let mut files = Vec::new();
    collect_attachments(&parsed, &mut files);
    let calendar = calendar_part(&parsed);

    Ok(ParsedMessage { body: MessageBody { html, text }, inline_images, files, calendar })
}

/// The files without their data; ids are positions in `files`.
pub fn file_list(files: &[FileAttachment]) -> Vec<MessageAttachment> {
    files
        .iter()
        .enumerate()
        .map(|(i, f)| MessageAttachment {
            id:           i.to_string(),
            name:         f.name.clone(),
            content_type: f.content_type.clone(),
            size:         f.data.len().min(u32::MAX as usize) as u32,
        })
        .collect()
}

// ── mailparse-based MIME body extractor ───────────────────────────────────────

/// Recursively walk a parsed MIME tree and return the best (html, text) body.
///
/// Strategy:
/// - multipart/* → recurse into subparts, keep the first html and first text found
/// - message/rfc822 → recurse into the embedded message (forwarded emails)
/// - text/html   → use as html
/// - text/plain  → use as text (fallback only — html is always preferred)
/// - anything else (images, attachments) → skip
fn extract_body_parts(mail: &mailparse::ParsedMail) -> (Option<String>, Option<String>) {
    let ct = mail.ctype.mimetype.to_ascii_lowercase();

    if ct.starts_with("multipart/") {
        let mut html: Option<String> = None;
        let mut text: Option<String> = None;

        for part in &mail.subparts {
            let (sub_html, sub_text) = extract_body_parts(part);
            if html.is_none() { html = sub_html; }
            if text.is_none() { text = sub_text; }
            if html.is_some() && text.is_some() { break; }
        }

        (html, text)

    } else if ct == "message/rfc822" || ct == "message/global" {
        // Embedded forwarded message — recurse into first subpart
        mail.subparts.first().map(extract_body_parts).unwrap_or_default()

    } else if ct == "text/html" {
        let body = mail.get_body().unwrap_or_default();
        (Some(body), None)

    } else if ct == "text/plain" {
        let body = mail.get_body().unwrap_or_default();
        (None, Some(body))

    } else {
        (None, None)
    }
}

/// Recursively collect all inline images (those with a Content-ID header)
/// and build a content-id → data-URI map for the `src` substitution step.
fn collect_cid_images_recursive(
    part: &mailparse::ParsedMail,
    map: &mut std::collections::HashMap<String, String>,
) {
    let ct = part.ctype.mimetype.to_ascii_lowercase();

    if ct.starts_with("multipart/") || ct.starts_with("message/") {
        for sub in &part.subparts {
            collect_cid_images_recursive(sub, map);
        }
        return;
    }

    if !ct.starts_with("image/") {
        return;
    }

    let cid_raw = part.headers.get_first_value("Content-ID").unwrap_or_default();
    if cid_raw.trim().is_empty() {
        return;
    }

    let cid_key = cid_raw.trim()
        .trim_matches('<')
        .trim_matches('>')
        .to_ascii_lowercase();

    if let Ok(bytes) = part.get_body_raw() {
        use base64::Engine;
        let b64      = base64::engine::general_purpose::STANDARD.encode(&bytes);
        let mime_type = ct.split(';').next().unwrap_or("image/jpeg").trim();
        let data_uri = format!("data:{};base64,{}", mime_type, b64);
        tracing::debug!("cid={:?} mime={} b64_len={}", cid_key, mime_type, b64.len());
        map.insert(cid_key, data_uri);
    }
}

/// Attached files (not inline images or the body's text parts) in a raw
/// message, for forwarding.
pub fn parse_attachments(raw: &[u8]) -> Result<Vec<FileAttachment>> {
    let parsed = mailparse::parse_mail(raw).map_err(|e| anyhow::anyhow!("MIME parse error: {e}"))?;
    let mut out = Vec::new();
    collect_attachments(&parsed, &mut out);
    Ok(out)
}

fn collect_attachments(part: &mailparse::ParsedMail, out: &mut Vec<FileAttachment>) {
    let ct = part.ctype.mimetype.to_ascii_lowercase();
    if ct.starts_with("multipart/") {
        for sub in &part.subparts {
            collect_attachments(sub, out);
        }
        return;
    }
    let disposition = part.get_content_disposition();
    let name = disposition
        .params
        .get("filename")
        .or_else(|| part.ctype.params.get("name"))
        .map(|n| decode_mime_text(n.as_bytes()));
    let inline_image = ct.starts_with("image/") && part.headers.get_first_value("Content-ID").is_some()
        && disposition.disposition != mailparse::DispositionType::Attachment;
    let is_file = disposition.disposition == mailparse::DispositionType::Attachment || name.is_some();
    if !is_file || inline_image {
        return;
    }
    if let Ok(data) = part.get_body_raw() {
        let fallback = if ct == "message/rfc822" { "Attached message.eml" } else { "attachment" };
        out.push(FileAttachment {
            name: name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| fallback.into()),
            content_type: ct,
            data,
        });
    }
}

// ── Preview extractor ─────────────────────────────────────────────────────────

/// What [`crate::sync`] fetches per message for the list: envelope, flags,
/// the top-level content headers, and the first bytes of the body.
pub(crate) const META_FETCH: &str = "(UID FLAGS ENVELOPE \
    BODY.PEEK[HEADER.FIELDS (CONTENT-TYPE CONTENT-TRANSFER-ENCODING REFERENCES)] BODY.PEEK[TEXT]<0.4096>)";

/// Preview from the message's top-level content headers and the first bytes
/// of its body (`BODY[TEXT]<0.N>`, so MIME parts may be cut off).
/// Prefers a text/plain part; falls back to text/html.  Returns "" when
/// nothing readable fits in the sample (e.g. an HTML head full of CSS); the
/// preview is rebuilt from the full body when the message is opened.
pub(crate) fn preview_from_partial(content_headers: &[u8], text: &[u8]) -> String {
    let headers = mailparse::parse_headers(content_headers).map(|(h, _)| h).ok();
    let get = |name: &str| headers.as_ref().and_then(|h| h.get_first_value(name)).unwrap_or_default();
    let content_type = match get("Content-Type") {
        ct if ct.trim().is_empty() => "text/plain".to_string(),
        ct => ct,
    };
    let mut found = Found::default();
    collect_parts(&content_type, &get("Content-Transfer-Encoding"), text, 0, &mut found);
    // HTML is what the reader sees; the sample often cuts it off inside its
    // <head>, though, so fall back to the plain-text part.
    found.html.or(found.plain).unwrap_or_default()
}

#[derive(Default)]
struct Found {
    plain: Option<String>,
    html:  Option<String>,
}

/// Walk a (possibly truncated) MIME entity, recording the first non-empty
/// plain and HTML previews.
fn collect_parts(content_type: &str, cte: &str, body: &[u8], depth: u8, found: &mut Found) {
    use tokushi_core::preview::{html_to_text, plain_to_text, snippet};

    let ctype = mailparse::parse_content_type(content_type);
    let mime = ctype.mimetype.to_ascii_lowercase();

    if mime.starts_with("multipart/") {
        let Some(boundary) = ctype.params.get("boundary") else { return };
        if depth > 4 {
            return;
        }
        let delimiter = format!("--{boundary}");
        // The first chunk is the preamble ("This is a multi-part message...").
        for chunk in split_bytes(body, delimiter.as_bytes()).skip(1) {
            if chunk.starts_with(b"--") || (found.plain.is_some() && found.html.is_some()) {
                break; // closing delimiter, or nothing left to find
            }
            let chunk = chunk.strip_prefix(b"\r\n").or_else(|| chunk.strip_prefix(b"\n")).unwrap_or(chunk);
            let Ok((headers, offset)) = mailparse::parse_headers(chunk) else { continue };
            let ct = headers.get_first_value("Content-Type").unwrap_or_else(|| "text/plain".into());
            let enc = headers.get_first_value("Content-Transfer-Encoding").unwrap_or_default();
            collect_parts(&ct, &enc, &chunk[offset.min(chunk.len())..], depth + 1, found);
        }
        return;
    }

    let slot = match mime.as_str() {
        "text/plain" => &mut found.plain,
        "text/html" => &mut found.html,
        _ => return, // attachments, images, message/rfc822, ...
    };
    if slot.is_some() {
        return;
    }
    let Some(decoded) = decode_part(content_type, cte, body) else { return };
    let text = if mime == "text/html" { snippet(&html_to_text(&decoded)) } else { snippet(&plain_to_text(&decoded)) };
    if !text.is_empty() {
        *slot = Some(text);
    }
}

/// Decode a possibly truncated leaf part (transfer encoding + charset) by
/// handing mailparse a minimal message built from its headers.
fn decode_part(content_type: &str, cte: &str, body: &[u8]) -> Option<String> {
    // Drop a partial last line so base64 / quoted-printable stay decodable.
    let complete = match body.iter().rposition(|&b| b == b'\n') {
        Some(i) if cte.trim().eq_ignore_ascii_case("base64") => &body[..=i],
        _ => body,
    };
    let mut raw = format!("Content-Type: {content_type}\r\n").into_bytes();
    if !cte.trim().is_empty() {
        raw.extend_from_slice(format!("Content-Transfer-Encoding: {cte}\r\n").as_bytes());
    }
    raw.extend_from_slice(b"\r\n");
    raw.extend_from_slice(complete);
    mailparse::parse_mail(&raw).ok()?.get_body().ok()
}

fn split_bytes<'a>(haystack: &'a [u8], needle: &'a [u8]) -> impl Iterator<Item = &'a [u8]> + 'a {
    let mut rest = Some(haystack);
    std::iter::from_fn(move || {
        let current = rest?;
        match current.windows(needle.len()).position(|w| w == needle) {
            Some(i) => {
                rest = Some(&current[i + needle.len()..]);
                Some(&current[..i])
            }
            None => {
                rest = None;
                Some(current)
            }
        }
    })
}

// ── Transfer encoding decoders (used by decode_mime_text only) ────────────────

fn decode_base64(input: &str) -> String {
    use base64::Engine;
    // Strip whitespace (base64 in email is line-wrapped at 76 chars)
    let clean: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    base64::engine::general_purpose::STANDARD
        .decode(clean.as_bytes())
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_else(|_| input.to_string())
}

/// Decode quoted-printable at the *byte* level so that multi-byte UTF-8
/// sequences (e.g. =C3=A9 for 'é') are reassembled correctly before the
/// final UTF-8 conversion.
fn decode_quoted_printable(input: &str) -> String {
    String::from_utf8_lossy(&decode_qp_to_bytes(input)).into_owned()
}

/// Inner QP decoder that works on raw bytes — used both for text (via
/// `decode_quoted_printable`) and for binary image parts that need the raw
/// bytes before re-encoding as base64.
fn decode_qp_to_bytes(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut result: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] != b'=' {
            result.push(bytes[i]);
            i += 1;
            continue;
        }

        // We have '='
        if i + 1 >= bytes.len() {
            result.push(b'=');
            i += 1;
            continue;
        }

        let next = bytes[i + 1];

        if next == b'\r' {
            // Soft line break: =\r\n → skip all three (or just the two if no \n)
            i += if i + 2 < bytes.len() && bytes[i + 2] == b'\n' { 3 } else { 2 };
        } else if next == b'\n' {
            // Soft line break Unix-style: =\n → skip both
            i += 2;
        } else if i + 2 < bytes.len()
            && next.is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
        {
            let hi = hex_val(next);
            let lo = hex_val(bytes[i + 2]);
            result.push((hi << 4) | lo);
            i += 3;
        } else {
            // Not a valid QP escape — emit the '=' literally
            result.push(b'=');
            i += 1;
        }
    }

    result
}

#[inline]
fn hex_val(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        b'A'..=b'F' => b - b'A' + 10,
        _ => 0,
    }
}

// ── Misc helpers ──────────────────────────────────────────────────────────────

fn decode_mime_text(bytes: &[u8]) -> String {
    let s = String::from_utf8_lossy(bytes).into_owned();
    if !s.contains("=?") { return s; }

    let mut result = String::new();
    let mut remaining = s.as_str();

    while let Some(start) = remaining.find("=?") {
        result.push_str(&remaining[..start]);
        remaining = &remaining[start + 2..];

        let Some(charset_end) = remaining.find('?') else { break };
        remaining = &remaining[charset_end + 1..];

        let encoding = remaining.chars().next().unwrap_or(' ');
        remaining = &remaining[2..]; // skip 'B?' or 'Q?'

        let Some(end) = remaining.find("?=") else { break };
        let encoded = &remaining[..end];
        remaining = &remaining[end + 2..];

        let decoded = match encoding.to_ascii_uppercase() {
            'B' => decode_base64(encoded),
            'Q' => decode_quoted_printable(&encoded.replace('_', " ")),
            _   => encoded.to_string(),
        };
        result.push_str(&decoded);

        // Skip optional whitespace between adjacent encoded words
        remaining = remaining.trim_start_matches(|c: char| c == ' ' || c == '\t');
    }

    result.push_str(remaining);
    result
}

/// Normalise an RFC 2822 Date header to RFC 3339 **UTC** so that sorting the
/// stored strings sorts by time (mixed offsets would sort incorrectly).
fn parse_date(bytes: &[u8]) -> String {
    let s = String::from_utf8_lossy(bytes);
    if let Ok(dt) = chrono::DateTime::parse_from_rfc2822(s.trim()) {
        return dt.with_timezone(&chrono::Utc).to_rfc3339();
    }
    s.into_owned()
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn special_folders_by_name_only_at_the_top() {
        use async_imap::types::NameAttribute;
        let guess = |name: &str| detect_special_use(name, Some("/"), &[]);
        assert_eq!(guess("Trash").as_deref(), Some("Trash"));
        assert_eq!(guess("Deleted Items").as_deref(), Some("Trash"));
        assert_eq!(guess("INBOX/Sent").as_deref(), Some("Sent"), "Courier-style, under the Inbox");
        assert_eq!(guess("Clients/Deleted"), None, "a user's folder");
        assert_eq!(guess("Projects/Archive 2023"), None);
        let flagged = detect_special_use("Clients/Old", Some("/"), &[NameAttribute::Trash]);
        assert_eq!(flagged.as_deref(), Some("Trash"), "the server's word counts anywhere");
    }

    #[test]
    fn preview_skips_html_head_and_decodes_quoted_printable() {
        let headers = b"Content-Type: text/html; charset=windows-1252\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n";
        let text = b"<html><head><title>Chewy.com =96 Autoship</title><style>body, table tr, table td, a,=\r\nspan { font-family: x }</style></head><body><p>Your Autoship order ships =\r\nsoon &amp; more</p>";
        assert_eq!(preview_from_partial(headers, text), "Your Autoship order ships soon & more");
    }

    #[test]
    fn preview_prefers_html_part_when_readable() {
        let headers = b"Content-Type: multipart/alternative; boundary=\"b1\"\r\n\r\n";
        let text = b"This is a multi-part message in MIME format.\r\n--b1\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\nSGVsbG8gZnJvbSB0aGUgcGxhaW4gcGFydA==\r\n--b1\r\nContent-Type: text/html\r\n\r\n<p>html version</p>\r\n--b1--\r\n";
        assert_eq!(preview_from_partial(headers, text), "html version");
    }

    #[test]
    fn preview_falls_back_to_plain_when_html_is_cut_off_in_head() {
        let headers = b"Content-Type: multipart/alternative; boundary=b1\r\n\r\n";
        let text = b"--b1\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\nSGVsbG8gZnJvbSB0aGUgcGxhaW4gcGFydA==\r\n--b1\r\nContent-Type: text/html\r\n\r\n<html><head><style>body { color: red; } .x { mar";
        assert_eq!(preview_from_partial(headers, text), "Hello from the plain part");
    }

    #[test]
    fn preview_handles_nested_and_truncated_parts() {
        let headers = b"Content-Type: multipart/mixed; boundary=outer\r\n\r\n";
        let text = b"--outer\r\nContent-Type: multipart/alternative; boundary=inner\r\n\r\n--inner\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<div>Only html, cut off mid-sent";
        assert_eq!(preview_from_partial(headers, text), "Only html, cut off mid-sent");
    }

    #[test]
    fn preview_without_content_headers_is_plain_text() {
        assert_eq!(preview_from_partial(b"", b"Just   some\r\ntext"), "Just some text");
    }

    #[test]
    fn thread_root_prefers_references_then_in_reply_to() {
        assert_eq!(thread_root("<root@x>\r\n <mid@x> <parent@x>", "<parent@x>", Some("<me@x>")).as_deref(), Some("<root@x>"));
        assert_eq!(thread_root("", "<parent@x> (comment)", Some("<me@x>")).as_deref(), Some("<parent@x>"));
        assert_eq!(thread_root("", "", Some(" <me@x> ")).as_deref(), Some("<me@x>"));
        assert_eq!(thread_root("garbage", "", None), None);
    }

    #[test]
    fn reads_references_from_header_fields() {
        let headers = b"Content-Type: text/plain\r\nReferences: <a@x>\r\n <b@x>\r\n\r\n";
        assert_eq!(first_message_id(&header_value(headers, "References")).as_deref(), Some("<a@x>"));
    }

    #[test]
    fn finds_attached_files_but_not_inline_images() {
        let raw = b"Content-Type: multipart/mixed; boundary=\"m\"\r\n\r\n--m\r\nContent-Type: multipart/related; boundary=\"r\"\r\n\r\n--r\r\nContent-Type: text/html\r\n\r\n<img src=cid:logo>\r\n--r\r\nContent-Type: image/png\r\nContent-ID: <logo>\r\nContent-Transfer-Encoding: base64\r\n\r\niVBORw0KGgo=\r\n--r--\r\n--m\r\nContent-Type: application/pdf; name=\"q.pdf\"\r\nContent-Disposition: attachment; filename=\"q.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0=\r\n--m--\r\n";
        let files = parse_attachments(raw).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!((files[0].name.as_str(), files[0].content_type.as_str()), ("q.pdf", "application/pdf"));
        assert_eq!(files[0].data, b"%PDF-");
    }

    #[test]
    fn finds_meeting_messages() {
        let invite = b"Content-Type: multipart/mixed; boundary=\"m\"\r\n\r\n--m\r\nContent-Type: multipart/alternative; boundary=\"a\"\r\n\r\n--a\r\nContent-Type: text/plain\r\n\r\nHi\r\n--a\r\nContent-Type: text/calendar; method=REQUEST; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\nQkVHSU46VkNBTEVOREFSDQpNRVRIT0Q6UkVRVUVTVA0KRU5EOlZDQUxFTkRBUg0K\r\n--a--\r\n--m\r\nContent-Type: application/ics; name=\"invite.ics\"\r\nContent-Disposition: attachment; filename=\"invite.ics\"\r\n\r\nBEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n--m--\r\n";
        let parsed = parse_message(invite).unwrap();
        assert_eq!(parsed.calendar.as_deref(), Some("BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nEND:VCALENDAR\r\n"));
        assert_eq!(parsed.body.text.as_deref().map(str::trim), Some("Hi"));
        // An attached calendar file without a METHOD counts when it has events.
        let file = |ics: &str| format!("Content-Type: multipart/mixed; boundary=\"m\"\r\n\r\n--m\r\nContent-Type: text/plain\r\n\r\nSee attached\r\n--m\r\nContent-Type: text/calendar; name=\"holidays.ics\"\r\nContent-Disposition: attachment; filename=\"holidays.ics\"\r\n\r\n{ics}\r\n--m--\r\n");
        assert!(parse_message(file("BEGIN:VCALENDAR\r\nEND:VCALENDAR").as_bytes()).unwrap().calendar.is_none());
        let holiday = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:h1\r\nDTSTART;VALUE=DATE:20261225\r\nEND:VEVENT\r\nEND:VCALENDAR";
        assert!(parse_message(file(holiday).as_bytes()).unwrap().calendar.is_some_and(|c| c.contains("UID:h1")));
    }

    #[test]
    fn lists_files_with_positions_as_ids() {
        let raw = b"Content-Type: multipart/mixed; boundary=\"m\"\r\n\r\n--m\r\nContent-Type: text/plain\r\n\r\nHi\r\n--m\r\nContent-Type: application/pdf; name=\"a.pdf\"\r\nContent-Disposition: attachment\r\nContent-Transfer-Encoding: base64\r\n\r\nJVBERi0=\r\n--m\r\nContent-Type: message/rfc822\r\nContent-Disposition: attachment\r\n\r\nSubject: x\r\n\r\nbody\r\n--m--\r\n";
        let parsed = parse_message(raw).unwrap();
        assert_eq!(parsed.body.text.as_deref().map(str::trim), Some("Hi"));
        let list = file_list(&parsed.files);
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].id.as_str(), list[0].name.as_str(), list[0].size), ("0", "a.pdf", 5));
        assert_eq!((list[1].id.as_str(), list[1].name.as_str()), ("1", "Attached message.eml"));
    }

    #[test]
    fn guesses_files_from_content_type() {
        assert!(likely_has_files("multipart/mixed; boundary=\"x\""));
        assert!(!likely_has_files("multipart/alternative; boundary=x"));
        assert!(!likely_has_files("text/html; charset=utf-8"));
        assert!(!likely_has_files(""));
    }

    #[test]
    fn parse_date_normalises_to_utc() {
        assert_eq!(
            parse_date(b"Thu, 1 Jan 2026 09:00:00 -0800"),
            "2026-01-01T17:00:00+00:00",
        );
    }

    #[test]
    fn parse_date_passes_through_garbage() {
        assert_eq!(parse_date(b"not a date"), "not a date");
    }
}

