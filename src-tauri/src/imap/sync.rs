use anyhow::{Context, Result};
use futures::StreamExt;
use mailparse::MailHeaderMap;
use crate::types::{Folder, MessageMeta, MessageBody};
use super::client::ImapSession;

// ── Folders ───────────────────────────────────────────────────────────────────

pub async fn list_folders(session: &mut ImapSession) -> Result<Vec<Folder>> {
    let stream = session.list(Some(""), Some("*")).await?;
    // Propagate per-item errors: callers prune folders missing from this list,
    // so a silently truncated list would delete real folders from the cache.
    let names = stream.collect::<Vec<_>>().await.into_iter().collect::<Result<Vec<_>, _>>()?;

    let folders = names
        .into_iter()
        .map(|name| {
            let special_use = detect_special_use(name.name(), name.attributes());
            Folder {
                name: name.name().to_string(),
                delimiter: name.delimiter().map(|c| c.to_string()),
                special_use,
            }
        })
        .collect();

    Ok(folders)
}

fn detect_special_use(name: &str, attrs: &[async_imap::types::NameAttribute]) -> Option<String> {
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

    // Fetch newest messages first using sequence numbers (1-based, newest = total)
    let end = total.saturating_sub(offset);
    if end == 0 {
        return Ok(vec![]);
    }
    let start = end.saturating_sub(limit - 1).max(1);

    let fetch_set = format!("{}:{}", start, end);
    let stream = session
        .fetch(&fetch_set, "(UID FLAGS ENVELOPE BODY.PEEK[TEXT]<0.200>)")
        .await?;

    let fetches: Vec<_> = stream.collect::<Vec<_>>().await;

    let mut messages: Vec<MessageMeta> = fetches
        .into_iter()
        .filter_map(|r| r.ok())
        .filter_map(|f| parse_message_meta(&f))
        .collect();

    messages.reverse(); // newest first
    Ok(messages)
}

pub(crate) fn parse_message_meta(fetch: &async_imap::types::Fetch) -> Option<MessageMeta> {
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
        .unwrap_or_else(|| chrono::Utc::now().to_rfc3339());

    let is_read = fetch
        .flags()
        .any(|f| matches!(f, async_imap::types::Flag::Seen));

    let is_flagged = fetch
        .flags()
        .any(|f| matches!(f, async_imap::types::Flag::Flagged));

    // Exchange Online stores pinned messages with the `$Pinned` keyword.
    let is_pinned = fetch.flags().any(|f| {
        if let async_imap::types::Flag::Custom(name) = f {
            name.eq_ignore_ascii_case("$Pinned")
        } else {
            false
        }
    });

    // Exchange Online marks a completed follow-up with `$FollowUpComplete`.
    // When set, Outlook shows a grey checkmark instead of an orange flag.
    let is_completed = fetch.flags().any(|f| {
        if let async_imap::types::Flag::Custom(name) = f {
            name.eq_ignore_ascii_case("$FollowUpComplete")
        } else {
            false
        }
    });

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

    let uid = fetch.uid.unwrap_or(fetch.message);

    Some(MessageMeta {
        uid,
        subject,
        from_name,
        from_address,
        date,
        is_read,
        has_attachments: false,
        preview,
        is_flagged,
        is_pinned,
        is_completed,
        internet_message_id,
    })
}

// ── Message body ──────────────────────────────────────────────────────────────

/// Download the raw RFC 2822 bytes for a message over IMAP.
/// Callers should release the session lock *before* calling `parse_body_with_images`
/// so other requests are not blocked during CPU-only parsing.
pub async fn download_raw_body(
    session: &mut ImapSession,
    folder: &str,
    uid: u32,
) -> Result<Vec<u8>> {
    session.select(folder).await?;

    // PEEK so opening a message doesn't implicitly set \Seen on the server;
    // read state is written explicitly according to the user's setting.
    let stream = session.uid_fetch(uid.to_string(), "BODY.PEEK[]").await?;
    let fetches: Vec<_> = stream.collect::<Vec<_>>().await;
    let ok_fetches: Vec<_> = fetches.into_iter().filter_map(|r| r.ok()).collect();

    eprintln!("[download_raw_body] uid={} ok_fetches={}", uid, ok_fetches.len());

    let first = ok_fetches
        .into_iter()
        .next()
        .ok_or_else(|| anyhow::anyhow!(
            "Message not found — UID {} is not in folder \"{}\". \
             It may have been moved or deleted.",
            uid, folder
        ))?;

    let raw = first.body().map(|b| b.to_vec()).unwrap_or_default();
    eprintln!("[download_raw_body] uid={} raw_len={}", uid, raw.len());
    Ok(raw)
}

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
    eprintln!(
        "[parse_body_with_images] ct={:?} html={} text={}",
        parsed.ctype.mimetype,
        html.as_deref().map(|s| s.len()).unwrap_or(0),
        text.as_deref().map(|s| s.len()).unwrap_or(0),
    );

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
        eprintln!("[collect_cid_images_recursive] cid={:?} mime={} b64_len={}", cid_key, mime_type, b64.len());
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

fn parse_date(bytes: &[u8]) -> String {
    let s = String::from_utf8_lossy(bytes);
    if let Ok(dt) = chrono::DateTime::parse_from_rfc2822(s.trim()) {
        return dt.to_rfc3339();
    }
    s.into_owned()
}

// ── Flag / pin STORE ──────────────────────────────────────────────────────────

/// Set or unset a single IMAP flag on a message using UID STORE.
///
/// `flag` examples:
///   - `"\\Flagged"`   — standard flag (maps to Outlook "Flag for follow-up")
///   - `"$Pinned"`     — Exchange Online keyword (Outlook pinned messages)
///
/// The folder must already be known; this function SELECTs it first.
/// Non-fatal errors are logged and propagated so callers can decide whether to
/// surface them to the user.
pub async fn store_message_flag(
    session: &mut ImapSession,
    folder: &str,
    uid: u32,
    flag: &str,
    add: bool,
) -> Result<()> {
    session.select(folder).await?;

    let op    = if add { "+FLAGS.SILENT" } else { "-FLAGS.SILENT" };
    let query = format!("{} ({})", op, flag);

    let responses: Vec<_> = session
        .uid_store(&uid.to_string(), &query)
        .await
        .context("UID STORE failed")?
        .collect()
        .await;
    for r in responses {
        r.context("UID STORE failed")?;
    }

    eprintln!(
        "[store_message_flag] uid={} flag={} add={} → ok",
        uid, flag, add
    );
    Ok(())
}

// ── Draft APPEND / UPSERT ─────────────────────────────────────────────────────

/// UPSERT a draft to the Drafts mailbox:
///   1. SELECT the folder.
///   2. SEARCH for any existing message carrying `X-Draft-Id: <draft_id>`.
///   3. Mark those messages `\Deleted` and EXPUNGE them.
///   4. APPEND the new message (with the `X-Draft-Id` header prepended).
///
/// This prevents duplicate messages accumulating in the Drafts folder when a
/// draft is autosaved multiple times.  Any step after (1) that fails is logged
/// but does not abort the APPEND — worst case we end up with one extra copy
/// rather than silently losing the draft.
pub async fn upsert_to_drafts(
    session: &mut ImapSession,
    drafts_folder: &str,
    draft_id: &str,
    message_bytes: &[u8],
) -> Result<()> {
    // Select the Drafts folder so SEARCH / STORE / EXPUNGE target it.
    session.select(drafts_folder).await?;

    // Search for existing messages carrying our custom header.
    let search_query = format!("HEADER X-Draft-Id {}", draft_id);
    match session.uid_search(&search_query).await {
        Ok(uids) if !uids.is_empty() => {
            let uid_set = uids
                .iter()
                .map(|u| u.to_string())
                .collect::<Vec<_>>()
                .join(",");

            // Mark them \Deleted.
            match session.uid_store(&uid_set, "+FLAGS.SILENT (\\Deleted)").await {
                Ok(stream) => { stream.for_each(|_| async {}).await; }
                Err(e)     => { eprintln!("[upsert_to_drafts] uid_store failed (non-fatal): {}", e); }
            }

            // Expunge the marked messages.
            match session.expunge().await {
                Ok(stream) => { stream.for_each(|_| async {}).await; }
                Err(e)     => { eprintln!("[upsert_to_drafts] expunge failed (non-fatal): {}", e); }
            }

            eprintln!("[upsert_to_drafts] removed {} existing draft copy(ies)", uids.len());
        }
        Ok(_)  => {} // no existing draft to replace
        Err(e) => {
            // Non-fatal: some servers may not support the HEADER search criterion.
            // We log and proceed — worst case the user gets one extra copy.
            eprintln!("[upsert_to_drafts] SEARCH failed (non-fatal): {}", e);
        }
    }

    // Prepend the tracking header so future saves can locate this message.
    let header_line = format!("X-Draft-Id: {}\r\n", draft_id);
    let full_bytes: Vec<u8> = [header_line.as_bytes(), message_bytes].concat();

    session
        .append(drafts_folder, &full_bytes)
        .await
        .context("IMAP APPEND failed")?;

    eprintln!("[upsert_to_drafts] APPEND ok for draft_id={}", draft_id);
    Ok(())
}
