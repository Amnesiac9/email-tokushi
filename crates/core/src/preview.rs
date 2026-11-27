//! Plain-text previews (the grey snippet under a message's subject).

use crate::types::MessageBody;

/// Characters kept for a list preview.
pub const PREVIEW_CHARS: usize = 200;

/// Preview from a fully downloaded body: the plain-text part if it has
/// content, otherwise the HTML part as text.
pub fn from_body(body: &MessageBody) -> String {
    let text = body.text.as_deref().map(snippet).unwrap_or_default();
    if !text.is_empty() {
        return text;
    }
    body.html.as_deref().map(|h| snippet(&html_to_text(h))).unwrap_or_default()
}

/// Collapse whitespace, drop invisible characters, and truncate.
pub fn snippet(text: &str) -> String {
    let cleaned: String = text.chars().filter(|c| !is_invisible(*c)).collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(PREVIEW_CHARS).collect()
}

/// Zero-width and other spacer characters marketing emails use to pad the
/// inbox preview ("preheader" padding).
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}' | '\u{034F}' | '\u{00AD}' | '\u{180E}')
}

/// Elements whose content is never visible text.  Skipped up to the
/// matching close tag, or to the end if it's missing (truncated input).
const HIDDEN_ELEMENTS: [&str; 5] = ["head", "style", "script", "title", "xml"];

/// Rough HTML → text for previews.  Tolerates truncated input.
pub fn html_to_text(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len().min(4096));
    let mut i = 0;
    while i < html.len() {
        let rest = &lower[i..];
        if rest.starts_with("<!--") {
            i = rest.find("-->").map_or(html.len(), |end| i + end + 3);
        } else if let Some(name) = hidden_element_at(rest) {
            let close = format!("</{name}");
            i = match rest.find(&close) {
                Some(end) => rest[end..].find('>').map_or(html.len(), |gt| i + end + gt + 1),
                None => html.len(),
            };
        } else if rest.starts_with('<') {
            i = rest.find('>').map_or(html.len(), |end| i + end + 1);
            out.push(' ');
        } else if rest.starts_with('&') {
            let (decoded, len) = decode_entity(&html[i..]);
            out.push_str(&decoded);
            i += len;
        } else {
            let c = html[i..].chars().next().expect("i is on a char boundary");
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

fn hidden_element_at(rest: &str) -> Option<&'static str> {
    HIDDEN_ELEMENTS.into_iter().find(|name| {
        rest.strip_prefix('<')
            .and_then(|r| r.strip_prefix(name))
            // `<head>` / `<head lang=..>` but not `<header>`.
            .is_some_and(|after| after.starts_with(['>', ' ', '\t', '\r', '\n', '/']))
    })
}

/// Decode one entity at the start of `s`; returns (text, bytes consumed).
/// Unknown entities are kept as a literal `&`.
fn decode_entity(s: &str) -> (String, usize) {
    // Byte search: never slices inside a multi-byte character.
    let Some(end) = s.bytes().take(12).position(|b| b == b';') else { return ("&".into(), 1) };
    let name = &s[1..end];
    let decoded = if let Some(num) = name.strip_prefix('#') {
        let code = match num.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => num.parse().ok(),
        };
        code.and_then(char::from_u32).map(|c| c.to_string())
    } else {
        let s = match name {
            "nbsp" | "ensp" | "emsp" | "thinsp" => " ",
            "amp" => "&",
            "lt" => "<",
            "gt" => ">",
            "quot" => "\"",
            "apos" => "'",
            "zwnj" | "zwj" | "shy" => "",
            "lsquo" | "rsquo" => "'",
            "ldquo" | "rdquo" => "\"",
            "ndash" => "–",
            "mdash" => "—",
            "hellip" => "…",
            "bull" | "middot" => "·",
            "copy" => "©",
            "reg" => "®",
            "trade" => "™",
            _ => return ("&".into(), 1),
        };
        Some(s.to_string())
    };
    match decoded {
        Some(d) => (d, end + 1),
        None => ("&".into(), 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_head_styles_and_comments() {
        let html = "<html><head><title>Chewy.com – Order</title><style>body, table td { font-family: x }</style></head>\
                    <body><!--[if mso]><table><![endif]--><p>We&rsquo;re getting your&nbsp;order&nbsp;ready</p></body>";
        assert_eq!(snippet(&html_to_text(html)), "We're getting your order ready");
    }

    #[test]
    fn truncated_style_yields_nothing_rather_than_css() {
        assert_eq!(snippet(&html_to_text("<html><head><style>body { color: red; } .a { mar")), "");
    }

    #[test]
    fn header_element_is_not_head() {
        assert_eq!(snippet(&html_to_text("<header>Hello</header>")), "Hello");
    }

    #[test]
    fn numeric_entities_and_preheader_padding() {
        let html = "<div>Sale&#33; &#x1F600; &zwnj;&nbsp;&#8203;&#847;</div>";
        assert_eq!(snippet(&html_to_text(html)), "Sale! 😀");
        assert_eq!(snippet(&html_to_text("a & b &bogus; c")), "a & b &bogus; c");
    }

    #[test]
    fn prefers_plain_text() {
        let body = MessageBody { html: Some("<p>html</p>".into()), text: Some("  plain\n text ".into()) };
        assert_eq!(from_body(&body), "plain text");
        let body = MessageBody { html: Some("<p>html</p>".into()), text: Some("  ".into()) };
        assert_eq!(from_body(&body), "html");
    }
}
