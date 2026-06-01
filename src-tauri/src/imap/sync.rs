use anyhow::Result;
use futures::StreamExt;
use crate::types::{Folder, MessageMeta, MessageBody};
use super::client::ImapSession;

// ── Folders ───────────────────────────────────────────────────────────────────

pub async fn list_folders(session: &mut ImapSession) -> Result<Vec<Folder>> {
    let stream = session.list(Some(""), Some("*")).await?;
    let names: Vec<_> = stream.collect::<Vec<_>>().await;

    let folders = names
        .into_iter()
        .filter_map(|r| r.ok())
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

    let preview = fetch
        .text()
        .map(|b| String::from_utf8_lossy(b).chars().take(160).collect::<String>())
        .unwrap_or_default();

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

    let stream = session.uid_fetch(uid.to_string(), "BODY[]").await?;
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
/// The `MessageBody.html` field is returned with `cid:` references *intact*
/// (not substituted) so the body can be cached and transmitted over IPC cheaply.
/// The caller is responsible for caching the CID map separately.
pub fn parse_body_with_images(
    raw: &[u8],
) -> Result<(MessageBody, std::collections::HashMap<String, String>)> {
    let body = parse_body_from_raw(raw)?;
    let cid_map = extract_cid_images(raw);
    Ok((body, cid_map))
}

/// Extract inline images from raw MIME bytes without modifying the HTML.
/// Returns a map of normalised content-id (lower-case, no angle brackets) → data-URI.
pub fn extract_cid_images(raw: &[u8]) -> std::collections::HashMap<String, String> {
    let raw_str = String::from_utf8_lossy(raw);
    let (headers, body) = split_headers_body(raw_str.as_ref());
    let content_type = header_value(headers, "content-type");

    if !content_type.contains("multipart/") {
        return std::collections::HashMap::new();
    }

    let result = collect_multipart_parts(headers, body);
    result
        .cid_parts
        .into_iter()
        .map(|p| (p.content_id_lower, p.data_uri))
        .collect()
}

// ── MIME body parser ──────────────────────────────────────────────────────────

fn parse_body_from_raw(raw: &[u8]) -> Result<MessageBody> {
    let raw_str = String::from_utf8_lossy(raw);

    // Split off the top-level headers from the body
    let (headers, body) = split_headers_body(raw_str.as_ref());

    let content_type = header_value(headers, "content-type");
    let transfer_encoding = header_value(headers, "content-transfer-encoding");

    eprintln!(
        "[parse_body_from_raw] raw={} headers={} body={} ct={:?} cte={:?}",
        raw.len(),
        headers.len(),
        body.len(),
        &content_type[..content_type.len().min(80)],
        &transfer_encoding[..transfer_encoding.len().min(40)],
    );

    if content_type.contains("text/html") {
        let html = decode_body(body, &transfer_encoding);
        eprintln!("[parse_body_from_raw] branch=text/html decoded_len={}", html.len());
        Ok(MessageBody { html: Some(html), text: None })
    } else if content_type.contains("multipart/") {
        let result = collect_multipart_parts(headers, body);
        eprintln!(
            "[parse_body_from_raw] branch=multipart html={} text={} cid_parts={}",
            result.html.as_deref().map(|s| s.len()).unwrap_or(0),
            result.text.as_deref().map(|s| s.len()).unwrap_or(0),
            result.cid_parts.len(),
        );
        // cid: refs are left intact — the caller retrieves the image map separately
        Ok(MessageBody { html: result.html, text: result.text })
    } else {
        // text/plain or anything else
        let text = decode_body(body, &transfer_encoding);
        eprintln!("[parse_body_from_raw] branch=else decoded_len={}", text.len());
        Ok(MessageBody { html: None, text: Some(text) })
    }
}

/// Split a raw RFC 2822 / MIME message into its headers block and body.
/// Returns (headers, body) — both as `&str` slices of the input.
fn split_headers_body(raw: &str) -> (&str, &str) {
    if let Some(pos) = raw.find("\r\n\r\n") {
        (&raw[..pos], &raw[pos + 4..])
    } else if let Some(pos) = raw.find("\n\n") {
        (&raw[..pos], &raw[pos + 2..])
    } else {
        ("", raw)
    }
}

/// Return the *lowercased* value of the first header named `name`.
///
/// Handles MIME header folding: a line that starts with whitespace is a
/// continuation of the previous header and is joined with a space.
fn header_value(headers: &str, name: &str) -> String {
    header_value_inner(headers, name, true)
}

/// Same as `header_value` but preserves the original case of the value.
/// Use this when the value is case-sensitive (e.g. MIME boundary strings).
fn header_value_raw(headers: &str, name: &str) -> String {
    header_value_inner(headers, name, false)
}

fn header_value_inner(headers: &str, name: &str, lowercase_value: bool) -> String {
    let lower_name = name.to_lowercase();
    let mut current_value = String::new();
    let mut in_target = false;

    for line in headers.lines() {
        // Continuation line (folded header)
        if line.starts_with(' ') || line.starts_with('\t') {
            if in_target {
                current_value.push(' ');
                current_value.push_str(line.trim());
            }
            continue;
        }

        // New header line
        if let Some(colon) = line.find(':') {
            let this_name = line[..colon].trim().to_lowercase();
            in_target = this_name == lower_name;
            if in_target {
                let raw = line[colon + 1..].trim();
                current_value = if lowercase_value {
                    raw.to_lowercase()
                } else {
                    raw.to_string()
                };
            }
        }
    }

    current_value
}

/// Decode a body string according to its Content-Transfer-Encoding.
fn decode_body(body: &str, transfer_encoding: &str) -> String {
    if transfer_encoding.contains("base64") {
        decode_base64(body)
    } else if transfer_encoding.contains("quoted-printable") {
        decode_quoted_printable(body)
    } else {
        body.to_string()
    }
}

// ── Multipart extractor ───────────────────────────────────────────────────────

/// An inline image that was found in a multipart body.
struct CidPart {
    /// Content-ID with angle brackets stripped and lowercased for lookup.
    content_id_lower: String,
    /// Complete data URI ready to drop into an `src` attribute.
    data_uri: String,
}

/// Accumulated result from walking a multipart tree.
#[derive(Default)]
struct ExtractResult {
    html: Option<String>,
    text: Option<String>,
    cid_parts: Vec<CidPart>,
}

/// Recursively walk a multipart body, collecting the best HTML part, the best
/// plain-text part, and any inline images that carry a Content-ID header.
fn collect_multipart_parts(headers: &str, body: &str) -> ExtractResult {
    let mut result = ExtractResult::default();

    let boundary = match find_boundary(headers) {
        Some(b) => b,
        None => {
            eprintln!("[collect_multipart_parts] no boundary found, body_len={}", body.len());
            result.text = Some(body.to_string());
            return result;
        }
    };

    let delimiter = format!("--{}", boundary);
    eprintln!(
        "[collect_multipart_parts] boundary={:?} body_len={}",
        boundary, body.len()
    );

    let mut part_idx = 0usize;

    for raw_part in body.split(delimiter.as_str()) {
        // Strip leading '--' (end-of-multipart marker) and surrounding whitespace
        let part = raw_part.trim_start_matches('-').trim();
        if part.is_empty() { continue; }

        let (part_headers, part_body) = split_headers_body(part);
        if part_headers.is_empty() { continue; }

        let ct  = header_value(part_headers, "content-type");
        let cte = header_value(part_headers, "content-transfer-encoding");
        eprintln!(
            "[collect_multipart_parts] part[{}] ct={:?} cte={:?} body_len={}",
            part_idx,
            &ct[..ct.len().min(60)],
            cte,
            part_body.len()
        );
        part_idx += 1;

        if ct.contains("multipart/") {
            // Nested multipart: recurse and merge
            let nested = collect_multipart_parts(part_headers, part_body);
            if result.html.is_none() { result.html = nested.html; }
            if result.text.is_none() { result.text = nested.text; }
            result.cid_parts.extend(nested.cid_parts);

        } else if ct.contains("text/html") && result.html.is_none() {
            result.html = Some(decode_body(part_body, &cte));

        } else if ct.contains("text/plain") && result.text.is_none() {
            result.text = Some(decode_body(part_body, &cte));

        } else if ct.starts_with("image/") {
            // Inline image — only useful if it carries a Content-ID we can match
            // against cid: references in the HTML.
            let cid_raw = header_value_raw(part_headers, "content-id");
            if !cid_raw.trim().is_empty() {
                let content_id_lower = cid_raw.trim()
                    .trim_matches('<')
                    .trim_matches('>')
                    .to_lowercase();

                // Extract the base MIME type (drop any parameters like ; name=...)
                let mime_type = ct.split(';').next().unwrap_or("image/jpeg").trim();

                let b64 = get_image_base64(part_body, &cte);
                if !b64.is_empty() {
                    let data_uri = format!("data:{};base64,{}", mime_type, b64);
                    eprintln!(
                        "[collect_multipart_parts]   cid image: id={:?} mime={} b64_len={}",
                        content_id_lower, mime_type, b64.len()
                    );
                    result.cid_parts.push(CidPart { content_id_lower, data_uri });
                }
            }
        }
        // Other parts (non-image attachments, etc.) are silently ignored.
    }

    result
}

/// Extract the raw base64 payload suitable for a data URI.
///
/// - If the part is already base64-encoded we just strip whitespace.
/// - If it's quoted-printable (unusual for binary data) we decode to bytes
///   then re-encode.
/// - Otherwise we treat the raw text bytes as the payload.
fn get_image_base64(body: &str, transfer_encoding: &str) -> String {
    use base64::Engine;
    if transfer_encoding.contains("base64") {
        // Strip line-wrapping whitespace; the characters themselves are valid b64
        body.chars().filter(|c| !c.is_whitespace()).collect()
    } else if transfer_encoding.contains("quoted-printable") {
        let bytes = decode_qp_to_bytes(body);
        base64::engine::general_purpose::STANDARD.encode(&bytes)
    } else {
        // 7bit / 8bit / binary
        base64::engine::general_purpose::STANDARD.encode(body.as_bytes())
    }
}

/// Extract the boundary value from a Content-Type header block.
///
/// Boundary values are **case-sensitive** (RFC 2046 §5.1.1), so we use
/// `header_value_raw` to avoid lowercasing them.  The `boundary=` parameter
/// key itself is matched case-insensitively.
fn find_boundary(headers: &str) -> Option<String> {
    // Get the raw (original-case) Content-Type value so boundary casing is preserved.
    let ct_raw = header_value_raw(headers, "content-type");

    for param in ct_raw.split(';') {
        let param = param.trim();
        // Case-insensitive match for the parameter key
        if param.to_lowercase().starts_with("boundary=") {
            let val_part = &param["boundary=".len()..];
            let val = val_part.trim().trim_matches('"').trim_matches('\'');
            if !val.is_empty() {
                return Some(val.to_string());
            }
        }
    }
    None
}

// ── Transfer encoding decoders ────────────────────────────────────────────────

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

    match session.uid_store(&uid.to_string(), &query).await {
        Ok(stream) => { stream.for_each(|_| async {}).await; }
        Err(e)     => return Err(anyhow::anyhow!("UID STORE failed: {}", e)),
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
        .map_err(|e| anyhow::anyhow!("IMAP APPEND failed: {}", e))?;

    eprintln!("[upsert_to_drafts] APPEND ok for draft_id={}", draft_id);
    Ok(())
}
