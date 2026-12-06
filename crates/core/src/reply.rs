//! Replies quote the message they answer, below the reply, the way Outlook
//! does (separator, From / Sent / Subject block, then the original), so the
//! recipient and the Sent copy keep the conversation's history.

use std::collections::HashMap;

use crate::preview::{html_to_text, plain_to_text};
use crate::provider::{InlineImage, OutgoingMessage};
use crate::types::{MessageBody, MessageSummary};

/// Add the quoted original (and its inline images and threading headers) to
/// a reply.  `images` maps lower-case `cid` → `data:` URI (the body cache).
pub fn quote_original(
    message: &mut OutgoingMessage,
    original: &MessageSummary,
    body: &MessageBody,
    images: &HashMap<String, String>,
) {
    let sent = sent_label(&original.date);
    if let Some(html) = &mut message.body_html {
        *html = append_html(html, &quote_html(original, body, &sent));
        for image in inline_images(html, images) {
            if !message.inline_images.iter().any(|i| i.content_id.eq_ignore_ascii_case(&image.content_id)) {
                message.inline_images.push(image);
            }
        }
    }
    message.body_text.push_str(&quote_text(original, body, &sent));
    if message.references.is_none() {
        message.references = references(original);
    }
}

/// The HTML `quote_original` adds below a reply (for showing it in the
/// compose pane, where it isn't editable).
pub fn quote_preview(original: &MessageSummary, body: &MessageBody) -> String {
    quote_html(original, body, &sent_label(&original.date))
}

/// A reply's own text, without the quote `quote_original` (or Outlook)
/// added under it: `None` when it has no such quote, or the quote isn't of
/// `original` (its From line doesn't name the sender).
pub fn without_quote(html: &str, original: &MessageSummary) -> Option<String> {
    // ASCII lower-casing keeps byte offsets.
    let lower = html.to_ascii_lowercase();
    let at = lower.find("<div id=\"appendonsend\"")?;
    let address = original.from_address.trim().to_ascii_lowercase();
    if address.is_empty() || !lower[at..].contains(&escape(&address)) {
        return None;
    }
    let mut reply = html[..at].to_string();
    // The wrapper tags the quote's end used to close.
    for tag in ["<!doctype", "<html", "</html", "<body", "</body"] {
        reply = strip_tags(&reply, tag);
    }
    Some(strip_element(&reply, "head").trim().to_string())
}

/// `References` for a reply: the thread's root (IMAP conversation ids are
/// the root Message-ID) and the message replied to.
pub fn references(original: &MessageSummary) -> Option<String> {
    let parent = original.internet_message_id.as_deref()?.trim();
    if parent.is_empty() {
        return None;
    }
    match original.conversation_id.as_deref().map(str::trim) {
        Some(root) if root.starts_with('<') && root != parent => Some(format!("{root} {parent}")),
        _ => Some(parent.to_string()),
    }
}

/// "Monday, November 23, 2026 1:04 PM" in local time (as Outlook writes it).
fn sent_label(date: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(date)
        .map(|d| d.with_timezone(&chrono::Local).format("%A, %B %-d, %Y %-I:%M %p").to_string())
        .unwrap_or_else(|_| date.to_string())
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn sender(m: &MessageSummary) -> String {
    match (m.from_name.trim(), m.from_address.trim()) {
        ("", addr) => addr.to_string(),
        (name, "") => name.to_string(),
        (name, addr) => format!("{name} <{addr}>"),
    }
}

/// The separator and header block use Outlook's own markup (`appendonsend`,
/// `divRplyFwdMsg`), which Outlook recognises as quoted history.
fn quote_html(original: &MessageSummary, body: &MessageBody, sent: &str) -> String {
    let content = match body.html.as_deref().filter(|h| !h.trim().is_empty()) {
        Some(html) => quotable_html(html),
        None => format!(
            "<div style=\"white-space:pre-wrap\">{}</div>",
            escape(body.text.as_deref().map(plain_to_text).unwrap_or_default().trim())
        ),
    };
    format!(
        "<div id=\"appendonsend\"></div>\
         <hr style=\"display:inline-block;width:98%\" tabindex=\"-1\">\
         <div id=\"divRplyFwdMsg\" dir=\"ltr\"><font face=\"Calibri, sans-serif\" style=\"font-size:11pt\" color=\"#000000\">\
         <b>From:</b> {from}<br><b>Sent:</b> {sent}<br>{recipients}<b>Subject:</b> {subject}</font><div>&nbsp;</div></div>\
         <div>{content}</div>",
        from = escape(&sender(original)),
        sent = escape(sent),
        recipients = recipient_lines(original, |label, list| format!("<b>{label}:</b> {}<br>", escape(list))),
        subject = escape(&original.subject),
    )
}

fn quote_text(original: &MessageSummary, body: &MessageBody, sent: &str) -> String {
    let text = match (body.text.as_deref(), body.html.as_deref()) {
        (Some(t), _) if !t.trim().is_empty() => plain_to_text(t),
        (_, Some(h)) => tidy_text(&html_to_text(h)),
        _ => String::new(),
    };
    format!(
        "\n\n________________________________\nFrom: {}\nSent: {sent}\n{}Subject: {}\n\n{}",
        sender(original),
        recipient_lines(original, |label, list| format!("{label}: {list}\n")),
        original.subject,
        text.trim()
    )
}

/// "To:" and "Cc:" lines (when known) in `line`'s format.
fn recipient_lines(original: &MessageSummary, line: impl Fn(&str, &str) -> String) -> String {
    [("To", &original.to_addresses), ("Cc", &original.cc_addresses)]
        .into_iter()
        .filter(|(_, list)| !list.trim().is_empty())
        .map(|(label, list)| line(label, list.trim()))
        .collect()
}

/// Collapse the whitespace runs HTML-to-text leaves behind, keeping at most
/// one blank line between paragraphs.
fn tidy_text(text: &str) -> String {
    let mut out = String::new();
    let mut blank = 0;
    for line in text.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            blank += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        out.push_str(&line);
        blank = 0;
    }
    out
}

/// Insert `quote` after the reply's content (inside `<body>` if it has one).
fn append_html(reply: &str, quote: &str) -> String {
    match reply.to_ascii_lowercase().rfind("</body") {
        Some(end) => format!("{}{quote}{}", &reply[..end], &reply[end..]),
        None => format!("{reply}{quote}"),
    }
}

/// The original's body content plus its stylesheets, ready to sit inside
/// another document (no `<html>`, `<head>` or `<body>` tags, no scripts).
fn quotable_html(html: &str) -> String {
    // ASCII lower-casing keeps byte offsets, so indices apply to `html`.
    let lower = html.to_ascii_lowercase();
    let open = find_tag(&lower, "body", 0);
    let (head_end, content_start) = match open {
        Some(start) => (start, lower[start..].find('>').map_or(html.len(), |gt| start + gt + 1)),
        None => (0, 0),
    };
    let content_end = match open {
        Some(_) => lower[content_start..].rfind("</body").map_or(html.len(), |e| content_start + e),
        None => html.len(),
    };

    let mut out = String::new();
    // Stylesheets from <head> keep the original's look.
    let mut at = 0;
    while let Some(start) = find_tag(&lower[..head_end], "style", at) {
        let Some(close) = lower[start..].find("</style>") else { break };
        out.push_str(&html[start..start + close + "</style>".len()]);
        at = start + close + "</style>".len();
    }
    let mut content = html[content_start..content_end].to_string();
    if open.is_none() {
        content = strip_element(&content, "head");
        for tag in ["<!doctype", "<html", "</html"] {
            content = strip_tags(&content, tag);
        }
    }
    out.push_str(&strip_element(&content, "script"));
    out
}

/// Position of the next `<name` start tag (not `<namefoo`) at or after `from`.
fn find_tag(lower: &str, name: &str, from: usize) -> Option<usize> {
    let pattern = format!("<{name}");
    let mut at = from;
    while let Some(i) = lower.get(at..)?.find(&pattern) {
        let pos = at + i;
        let after = lower[pos + pattern.len()..].chars().next();
        if after.is_none_or(|c| c == '>' || c == '/' || c.is_ascii_whitespace()) {
            return Some(pos);
        }
        at = pos + pattern.len();
    }
    None
}

/// Remove every `<name ...>...</name>` element.
fn strip_element(html: &str, name: &str) -> String {
    let close = format!("</{name}>");
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    loop {
        let lower = rest.to_ascii_lowercase();
        let Some(start) = find_tag(&lower, name, 0) else { break };
        out.push_str(&rest[..start]);
        rest = match lower[start..].find(&close) {
            Some(end) => &rest[start + end + close.len()..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

/// Remove tags starting with `prefix` (e.g. `<html`), keeping their content.
fn strip_tags(html: &str, prefix: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.to_ascii_lowercase().find(prefix) {
        out.push_str(&rest[..start]);
        rest = rest[start..].find('>').map_or("", |gt| &rest[start + gt + 1..]);
    }
    out.push_str(rest);
    out
}

/// `cid:` references in `html`, as written, without duplicates.
fn referenced_cids(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = lower[at..].find("cid:") {
        let start = at + i + 4;
        let end = html[start..]
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ')' | '>' | ']'))
            .map_or(html.len(), |e| start + e);
        let cid = html[start..end].trim_matches(['<', '>']).to_string();
        if !cid.is_empty() && seen.insert(cid.to_ascii_lowercase()) {
            out.push(cid);
        }
        at = end;
    }
    out
}

/// Cached images (`data:` URIs) for the `cid:` references in `html`.
fn inline_images(html: &str, images: &HashMap<String, String>) -> Vec<InlineImage> {
    referenced_cids(html)
        .into_iter()
        .filter_map(|cid| {
            let uri = images.get(&cid.to_ascii_lowercase())?;
            let (meta, data) = uri.strip_prefix("data:")?.split_once(',')?;
            let content_type = meta.strip_suffix(";base64")?;
            Some(InlineImage {
                content_id:   cid,
                content_type: if content_type.is_empty() { "application/octet-stream".into() } else { content_type.into() },
                base64:       data.to_string(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn original() -> MessageSummary {
        MessageSummary {
            id: 1,
            account_id: "a".into(),
            folder_id: "INBOX".into(),
            subject: "RE: Two projects".into(),
            from_name: "Jaime".into(),
            from_address: "jaime@example.com".into(),
            date: "2026-11-23T21:04:38+00:00".into(),
            is_read: true,
            is_flagged: false,
            is_pinned: false,
            is_completed: false,
            has_attachments: false,
            preview: String::new(),
            internet_message_id: Some("<b@x>".into()),
            tags: vec![],
            conversation_id: Some("<a@x>".into()),
            thread_count: 2,
            response: None,
            to_addresses: "Me <me@example.com>".into(),
            cc_addresses: String::new(),
        }
    }

    fn reply(html: Option<&str>) -> OutgoingMessage {
        OutgoingMessage {
            body_html: html.map(Into::into),
            body_text: "Sounds good".into(),
            in_reply_to: Some("<b@x>".into()),
            ..OutgoingMessage::default()
        }
    }

    #[test]
    fn quotes_html_original_below_the_reply() {
        let body = MessageBody {
            html: Some(
                "<html><head><meta charset=utf-8><style>p{margin:0}</style><script>x()</script></head>\
                 <body dir=ltr><p>Could we meet <b>Thursday</b>?</p><img src=\"cid:Image001.png@01AB\"></body></html>"
                    .into(),
            ),
            text: None,
        };
        let images = HashMap::from([("image001.png@01ab".to_string(), "data:image/png;base64,AAAA".to_string())]);
        let mut msg = reply(Some("<div><p>Sounds good</p></div>"));
        quote_original(&mut msg, &original(), &body, &images);

        let html = msg.body_html.unwrap();
        assert!(html.starts_with("<div><p>Sounds good</p></div><div id=\"appendonsend\">"), "{html}");
        assert!(html.contains("<b>From:</b> Jaime &lt;jaime@example.com&gt;"));
        assert!(html.contains("<b>To:</b> Me &lt;me@example.com&gt;<br><b>Subject:"), "{html}");
        assert!(html.contains("<b>Subject:</b> RE: Two projects"));
        assert!(html.contains("<style>p{margin:0}</style><p>Could we meet <b>Thursday</b>?</p>"));
        assert!(!html.contains("<body") && !html.contains("<head") && !html.contains("x()"));
        assert_eq!(
            msg.inline_images,
            vec![InlineImage {
                content_id:   "Image001.png@01AB".into(),
                content_type: "image/png".into(),
                base64:       "AAAA".into(),
            }]
        );
        assert!(msg.body_text.starts_with("Sounds good\n\n________________________________\nFrom: Jaime <jaime@example.com>\n"));
        assert!(msg.body_text.contains("\nTo: Me <me@example.com>\nSubject: RE: Two projects\n"), "{}", msg.body_text);
        assert!(msg.body_text.ends_with("Subject: RE: Two projects\n\nCould we meet Thursday ?"), "{}", msg.body_text);
        assert_eq!(msg.references.as_deref(), Some("<a@x> <b@x>"));
    }

    #[test]
    fn quotes_plain_text_original() {
        let body = MessageBody { html: None, text: Some("Line one\n<two>".into()) };
        let mut msg = reply(Some("<p>Sounds good</p>"));
        quote_original(&mut msg, &original(), &body, &HashMap::new());
        let html = msg.body_html.unwrap();
        assert!(html.ends_with("<div><div style=\"white-space:pre-wrap\">Line one\n&lt;two&gt;</div></div>"), "{html}");
        assert!(msg.inline_images.is_empty());

        let mut plain = reply(None);
        quote_original(&mut plain, &original(), &body, &HashMap::new());
        assert!(plain.body_html.is_none());
        assert!(plain.body_text.ends_with("\n\nLine one\n<two>"));
    }

    #[test]
    fn appends_inside_a_full_document() {
        assert_eq!(append_html("<html><body>Hi</body></html>", "<q>"), "<html><body>Hi<q></body></html>");
    }

    #[test]
    fn fragment_original_drops_document_tags() {
        assert_eq!(quotable_html("<!DOCTYPE html><html><head><title>t</title></head>Hi</html>"), "Hi");
        assert_eq!(quotable_html("<p>Hi</p>"), "<p>Hi</p>");
        assert_eq!(quotable_html("<bodyguard>x</bodyguard>"), "<bodyguard>x</bodyguard>");
    }

    #[test]
    fn references_root_then_parent() {
        let mut o = original();
        assert_eq!(references(&o).as_deref(), Some("<a@x> <b@x>"));
        o.conversation_id = Some("AAQkADU=".into()); // Graph conversation id
        assert_eq!(references(&o).as_deref(), Some("<b@x>"));
        o.internet_message_id = None;
        assert_eq!(references(&o), None);
    }

    #[test]
    fn a_saved_reply_loses_the_quote_of_its_original() {
        let body = MessageBody { html: Some("<p>Thanks!</p>".into()), text: None };
        let mut msg = reply(Some("<html><head><meta charset=utf-8></head><body><p>Sounds <b>good</b></p></body></html>"));
        quote_original(&mut msg, &original(), &body, &HashMap::new());
        let saved = msg.body_html.unwrap();
        assert_eq!(without_quote(&saved, &original()).as_deref(), Some("<p>Sounds <b>good</b></p>"));

        let mut other = original();
        other.from_address = "someone@else.example".into();
        assert_eq!(without_quote(&saved, &other), None, "it quotes another message");
        assert_eq!(without_quote("<p>No quote</p>", &original()), None);
    }
}
