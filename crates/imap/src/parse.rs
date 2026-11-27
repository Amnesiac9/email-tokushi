//! Pure parsing: FETCH responses → message metadata, MIME → body + inline
//! images, header decoding.  No I/O.

use anyhow::Result;
use async_imap::types::Fetch;
use mailparse::MailHeaderMap;
use tokushi_core::provider::RemoteMessage;
use tokushi_core::types::{Flags, MessageBody};

// ── Folders ──────────────────────────────────────────────────────────────────

pub(crate) fn detect_special_use(name: &str, attrs: &[async_imap::types::NameAttribute]) -> Option<String> {
    use async_imap::types::NameAttribute;

    for attr in attrs {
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

    // Name-based fallback (Exchange / Outlook folder names)
    let lower = name.to_lowercase();
    if lower == "inbox"                                          { return Some("Inbox".into()); }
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
        .map(|b| extract_preview_from_text_section(b))
        .unwrap_or_default();

    // RFC 2822 Message-ID (e.g. "<ABC123@outlook.com>") — used for Graph API lookups.
    let internet_message_id = envelope
        .message_id
        .as_ref()
        .map(|b| String::from_utf8_lossy(b).trim().to_string())
        .filter(|s| !s.is_empty());

    let uid = fetch.uid?;

    Some(RemoteMessage {
        remote_id: uid.to_string(),
        subject,
        from_name,
        from_address,
        date,
        flags,
        has_attachments: false,
        preview,
        internet_message_id,
    })
}


// ── Message body ─────────────────────────────────────────────────────────────

/// Parse downloaded MIME bytes into an HTML/text body **and** a map of
/// Content-ID → data-URI for any inline images.
///
/// Both artifacts are extracted in a single `mailparse` call so the raw bytes
/// are only traversed once.  `MessageBody.html` is returned with `cid:`
/// references *intact*; the caller is responsible for caching the CID map.
pub fn parse_body_with_images(
    raw: &[u8],
) -> Result<(MessageBody, std::collections::HashMap<String, String>)> {
    let parsed = mailparse::parse_mail(raw)
        .map_err(|e| anyhow::anyhow!("MIME parse error: {}", e))?;

    let (html, text) = extract_body_parts(&parsed);
    tracing::debug!("ct={:?} html={} text={}",
        parsed.ctype.mimetype,
        html.as_deref().map(|s| s.len()).unwrap_or(0),
        text.as_deref().map(|s| s.len()).unwrap_or(0),);

    let mut cid_map = std::collections::HashMap::new();
    collect_cid_images_recursive(&parsed, &mut cid_map);

    Ok((MessageBody { html, text }, cid_map))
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

// ── Preview extractor ─────────────────────────────────────────────────────────

/// Build a short plain-text preview from raw `BODY[TEXT]` bytes.
///
/// For simple (non-multipart) messages, `BODY[TEXT]` is the HTML or plain-text
/// body — easy.  For multipart messages it's the raw MIME body starting with a
/// boundary marker (`--...`), which is not user-readable.  In that case we skip
/// past boundary and header lines to reach the first content line.
fn extract_preview_from_text_section(raw: &[u8]) -> String {
    const MAX: usize = 160;

    let text = String::from_utf8_lossy(raw);
    let trimmed = text.trim_start_matches(['\r', '\n'].as_slice());

    if !trimmed.starts_with("--") {
        // Not a MIME body — strip HTML tags and normalise whitespace.
        return strip_html_for_preview(trimmed, MAX);
    }

    // Multipart MIME body: skip past boundary lines and per-part headers until
    // we hit the first blank line that signals the start of an actual part body.
    let mut past_headers = false;
    let mut result = String::new();

    'outer: for line in trimmed.lines() {
        let l = line.trim();

        if l.starts_with("--") {
            // A new boundary (or closing boundary) — reset header-skip mode.
            // If we already collected content, stop here.
            if !result.is_empty() { break; }
            past_headers = false;
            continue;
        }

        if !past_headers {
            if l.is_empty() {
                past_headers = true;
            }
            continue;
        }

        // We are inside a part body.
        // Skip HTML tags; treat everything else as potential preview text.
        let plain = strip_html_for_preview(l, MAX);
        if plain.is_empty() { continue; }

        if !result.is_empty() { result.push(' '); }
        result.push_str(&plain);

        if result.len() >= MAX { break 'outer; }
    }

    result.chars().take(MAX).collect()
}

/// Very fast, heuristic HTML-tag stripper for preview generation.
/// Does not need to be perfect — just readable.
fn strip_html_for_preview(html: &str, max: usize) -> String {
    let mut out = String::with_capacity(html.len().min(max * 2));
    let mut in_tag = false;

    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => { in_tag = false; out.push(' '); }
            _ if !in_tag => out.push(c),
            _ => {}
        }
        if out.len() > max * 2 { break; } // rough cap before whitespace collapse
    }

    // Collapse whitespace and trim
    let collapsed: String = out.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(max).collect()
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

