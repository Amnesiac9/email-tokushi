//! Images pasted or kept in the editor (signatures especially) are `data:`
//! URIs.  Many mail clients don't show those (Gmail strips them, Outlook
//! desktop ignores them), so outgoing mail carries them the standard way:
//! as inline MIME parts the HTML references through `cid:`.

use crate::provider::{InlineImage, OutgoingMessage};

/// Point `cid:` references at the images they name (`images`: lower-case
/// Content-ID → `data:` URI), so a received draft's inline images show and
/// edit like pasted ones.  Unknown ids are left as they are.
pub fn embed_cid_images(html: &str, images: &std::collections::HashMap<String, String>) -> String {
    if images.is_empty() {
        return html.to_string();
    }
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut last = 0;
    let mut from = 0;
    while let Some(at) = lower[from..].find("cid:").map(|i| from + i) {
        let start = at + 4;
        let end = html[start..]
            .find(|c: char| c == '"' || c == '\'' || c == ')' || c == '>' || c.is_whitespace())
            .map_or(html.len(), |i| start + i);
        let id = lower[start..end].trim_start_matches('<').trim_end_matches('>');
        if let Some(uri) = images.get(id) {
            out.push_str(&html[last..at]);
            out.push_str(uri);
            last = end;
        }
        from = end.max(start);
    }
    out.push_str(&html[last..]);
    out
}

/// Move `<img src="data:image/...;base64,...">` images into
/// `message.inline_images`, pointing the HTML at them with `cid:`.  Ids
/// come from the image data, so the same image saved twice (draft
/// autosaves) or shown twice is one attachment.
pub fn extract_data_images(message: &mut OutgoingMessage) {
    let Some(html) = message.body_html.as_deref() else { return };
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some((start, end, content_type, data)) = next_data_src(rest) {
        let data: String = data.chars().filter(|c| !c.is_whitespace()).collect();
        let content_id = format!("img-{:016x}@tokushi", fnv1a(data.as_bytes()));
        out.push_str(&rest[..start]);
        out.push_str("cid:");
        out.push_str(&content_id);
        if !message.inline_images.iter().any(|i| i.content_id.eq_ignore_ascii_case(&content_id)) {
            message.inline_images.push(InlineImage {
                content_id,
                content_type: content_type.to_string(),
                base64: data,
            });
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    message.body_html = Some(out);
}

/// The next `src` attribute value that is a base64 image `data:` URI:
/// `(start, end, content type, base64 data)`, offsets of the value in `html`.
fn next_data_src(html: &str) -> Option<(usize, usize, &str, &str)> {
    let lower = html.to_ascii_lowercase();
    let mut at = 0;
    loop {
        let attr = at + lower.get(at..)?.find("src=")?;
        let quote = html[attr + 4..].chars().next()?;
        at = attr + 4;
        // `src`, not `data-src` / `srcset`-like attributes.
        let own_attr = html[..attr].chars().next_back().is_some_and(char::is_whitespace);
        if !own_attr || (quote != '"' && quote != '\'') {
            continue;
        }
        let start = attr + 5;
        let Some(len) = html[start..].find(quote) else { return None };
        let end = start + len;
        let value = &html[start..end];
        let Some((meta, data)) = value.strip_prefix("data:").and_then(|v| v.split_once(',')) else { continue };
        let Some(content_type) = meta.strip_suffix(";base64") else { continue };
        if content_type.to_ascii_lowercase().starts_with("image/") && !data.trim().is_empty() {
            return Some((start, end, content_type, data));
        }
        at = end;
    }
}

/// 64-bit FNV-1a: a stable id for identical image data (not a security hash).
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cid_references_become_their_images() {
        let images = std::collections::HashMap::from([("logo@x".to_string(), "data:image/png;base64,AAA".to_string())]);
        let html = r#"<img src="cid:Logo@x"><img src='cid:other@x'><div style="background:url(cid:logo@x)">"#;
        assert_eq!(
            embed_cid_images(html, &images),
            r#"<img src="data:image/png;base64,AAA"><img src='cid:other@x'><div style="background:url(data:image/png;base64,AAA)">"#
        );
    }

    fn html(body: &str) -> OutgoingMessage {
        OutgoingMessage { body_html: Some(body.into()), ..OutgoingMessage::default() }
    }

    #[test]
    fn data_images_become_inline_parts() {
        let mut m = html(
            "<p>Best,</p><img width=\"78\" src=\"data:image/png;base64,iVBO\r\nRw0=\"><img src='data:image/png;base64,iVBORw0='>\
             <img src=\"https://example.com/a.png\"><img src=\"cid:image001.png@01AB\">",
        );
        m.inline_images.push(InlineImage {
            content_id:   "image001.png@01AB".into(),
            content_type: "image/png".into(),
            base64:       "AAAA".into(),
        });
        extract_data_images(&mut m);
        let html = m.body_html.unwrap();
        let id = format!("img-{:016x}@tokushi", fnv1a(b"iVBORw0="));
        assert!(html.starts_with(&format!("<p>Best,</p><img width=\"78\" src=\"cid:{id}\"><img src='cid:{id}'>")), "{html}");
        assert!(html.contains("src=\"https://example.com/a.png\"") && html.contains("src=\"cid:image001.png@01AB\""));
        assert!(!html.contains("data:"));
        // Line-wrapped and unwrapped copies are one part; the quoted
        // original's image is kept.
        assert_eq!(m.inline_images.len(), 2);
        assert_eq!(m.inline_images[1].content_id, id);
        assert_eq!(m.inline_images[1].base64, "iVBORw0=");
        assert_eq!(m.inline_images[1].content_type, "image/png");
    }

    #[test]
    fn same_image_twice_is_one_part() {
        let mut m = html("<img src=\"data:image/gif;base64,R0lG\"><img src=\"data:image/gif;base64,R0lG\">");
        extract_data_images(&mut m);
        assert_eq!(m.inline_images.len(), 1);
        assert_eq!(m.body_html.unwrap().matches("cid:img-").count(), 2);
    }

    #[test]
    fn leaves_non_image_and_plain_messages_alone() {
        let mut m = html(
            "<a href=\"data:text/plain;base64,aGk=\">x</a><img src=data:image/png;base64,AA>\
             <img data-src=\"data:image/png;base64,AA\">",
        );
        extract_data_images(&mut m);
        assert!(m.inline_images.is_empty());
        let mut plain = OutgoingMessage::default();
        extract_data_images(&mut plain);
        assert!(plain.body_html.is_none());
    }
}
