//! Tags as IMAP keywords (custom flags).
//!
//! Keywords are atoms: no spaces, quotes, brackets, `%`, `*`, `\` or
//! non-ASCII.  Tag names are encoded reversibly: `[A-Za-z0-9.-]` as is,
//! space as `_`, every other byte (UTF-8) as `=XX`.  Keywords starting with
//! `$` (system conventions such as `$Forwarded`, `$Pinned`) and junk markers
//! aren't tags.

use async_imap::types::Flag;

/// Keywords other clients use for spam state, not user tags.
const NOT_TAGS: [&str; 5] = ["junk", "nonjunk", "notjunk", "phishing", "forwarded"];

pub fn tag_to_keyword(tag: &str) -> String {
    let mut out = String::with_capacity(tag.len());
    for b in tag.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' => out.push(b as char),
            b' ' => out.push('_'),
            _ => out.push_str(&format!("={b:02X}")),
        }
    }
    out
}

/// The tag a keyword stands for, or `None` for system / non-tag keywords.
pub fn keyword_to_tag(keyword: &str) -> Option<String> {
    if keyword.is_empty() || keyword.starts_with('$') || keyword.starts_with('\\') {
        return None;
    }
    if NOT_TAGS.iter().any(|k| keyword.eq_ignore_ascii_case(k)) {
        return None;
    }
    let bytes = keyword.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'_' => out.push(b' '),
            b'=' => {
                let hex = bytes
                    .get(i + 1..i + 3)
                    .and_then(|h| std::str::from_utf8(h).ok())
                    .and_then(|h| u8::from_str_radix(h, 16).ok());
                match hex {
                    Some(byte) => {
                        out.push(byte);
                        i += 2;
                    }
                    None => out.push(b'='),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8(out).ok().filter(|t| !t.trim().is_empty())
}

/// `(tag, keyword as the server spells it)` among a message's flags.
pub fn tag_keywords<'a>(flags: impl IntoIterator<Item = Flag<'a>>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for flag in flags {
        if let Flag::Custom(name) = flag {
            if let Some(tag) = keyword_to_tag(&name) {
                if !out.iter().any(|(t, _)| *t == tag) {
                    out.push((tag, name.into_owned()));
                }
            }
        }
    }
    out
}

/// Tags among a message's flags, in server order.
pub fn tags_from_flags<'a>(flags: impl IntoIterator<Item = Flag<'a>>) -> Vec<String> {
    tag_keywords(flags).into_iter().map(|(tag, _)| tag).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        for tag in ["Work", "To do", "Refund", "Café", "a_b", "50% off", "x=y", "naïve (2)"] {
            let kw = tag_to_keyword(tag);
            assert!(kw.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-=".contains(&b)), "{kw}");
            assert_eq!(keyword_to_tag(&kw).as_deref(), Some(tag), "{kw}");
        }
        assert_eq!(tag_to_keyword("To do"), "To_do");
    }

    #[test]
    fn system_keywords_are_not_tags() {
        for kw in ["$Forwarded", "$Pinned", "\\Seen", "Junk", "NonJunk", ""] {
            assert_eq!(keyword_to_tag(kw), None, "{kw}");
        }
        // Foreign keywords decode leniently.
        assert_eq!(keyword_to_tag("project_x").as_deref(), Some("project x"));
        assert_eq!(keyword_to_tag("a=").as_deref(), Some("a="));
    }
}
