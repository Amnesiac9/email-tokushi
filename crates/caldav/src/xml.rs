//! Just enough XML for WebDAV: a small element tree with namespaces resolved.

use anyhow::{anyhow, Result};
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::ResolveResult;
use quick_xml::reader::NsReader;

pub const DAV: &str = "DAV:";
pub const CALDAV: &str = "urn:ietf:params:xml:ns:caldav";
pub const CS: &str = "http://calendarserver.org/ns/";
pub const APPLE: &str = "http://apple.com/ns/ical/";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Element {
    pub ns:       String,
    pub name:     String,
    pub attrs:    Vec<(String, String)>,
    pub children: Vec<Element>,
    pub text:     String,
}

impl Element {
    pub fn is(&self, ns: &str, name: &str) -> bool {
        self.ns == ns && self.name == name
    }

    pub fn child(&self, ns: &str, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.is(ns, name))
    }

    pub fn children_named<'a>(&'a self, ns: &'a str, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.children.iter().filter(move |c| c.is(ns, name))
    }

    /// The first descendant (or itself) with this name.
    pub fn find(&self, ns: &str, name: &str) -> Option<&Element> {
        if self.is(ns, name) {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(ns, name))
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    pub fn trimmed(&self) -> &str {
        self.text.trim()
    }

    /// The `<D:href>`s inside (e.g. `calendar-home-set`).
    pub fn hrefs(&self) -> Vec<String> {
        let mut out = Vec::new();
        collect_hrefs(self, &mut out);
        out
    }
}

fn collect_hrefs(e: &Element, out: &mut Vec<String>) {
    if e.is(DAV, "href") {
        let h = e.trimmed();
        if !h.is_empty() {
            out.push(h.to_string());
        }
        return;
    }
    for c in &e.children {
        collect_hrefs(c, out);
    }
}

fn element(resolved: &ResolveResult, e: &BytesStart) -> Element {
    let ns = match resolved {
        ResolveResult::Bound(ns) => String::from_utf8_lossy(ns.as_ref()).into_owned(),
        _ => String::new(),
    };
    let mut el = Element { ns, name: String::from_utf8_lossy(e.local_name().as_ref()).into_owned(), ..Default::default() };
    for a in e.attributes().flatten() {
        let key = String::from_utf8_lossy(a.key.local_name().as_ref()).into_owned();
        let value = a.unescape_value().map(|v| v.into_owned()).unwrap_or_default();
        el.attrs.push((key, value));
    }
    el
}

/// Parse a document into its root element.
pub fn parse(xml: &str) -> Result<Element> {
    let mut reader = NsReader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<Element> = Vec::new();
    let mut root: Option<Element> = None;
    let close = |stack: &mut Vec<Element>, done: Element, root: &mut Option<Element>| match stack.last_mut() {
        Some(parent) => parent.children.push(done),
        None => {
            root.get_or_insert(done);
        }
    };
    loop {
        let (resolved, event) = reader.read_resolved_event().map_err(|e| anyhow!("bad XML from the calendar server: {e}"))?;
        match event {
            Event::Start(e) => {
                let el = element(&resolved, &e);
                stack.push(el);
            }
            Event::Empty(e) => {
                let el = element(&resolved, &e);
                close(&mut stack, el, &mut root);
            }
            Event::End(_) => {
                if let Some(done) = stack.pop() {
                    close(&mut stack, done, &mut root);
                }
            }
            Event::Text(t) => {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&t.decode().unwrap_or_default());
                }
            }
            Event::CData(t) => {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&t.decode().unwrap_or_default());
                }
            }
            Event::GeneralRef(r) => {
                if let Some(top) = stack.last_mut() {
                    if let Ok(Some(c)) = r.resolve_char_ref() {
                        top.text.push(c);
                    } else {
                        match r.decode().unwrap_or_default().as_ref() {
                            "amp" => top.text.push('&'),
                            "lt" => top.text.push('<'),
                            "gt" => top.text.push('>'),
                            "quot" => top.text.push('"'),
                            "apos" => top.text.push('\''),
                            _ => {}
                        }
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    // Unclosed elements (a cut-off reply): close them.
    while let Some(done) = stack.pop() {
        close(&mut stack, done, &mut root);
    }
    root.ok_or_else(|| anyhow!("empty XML from the calendar server"))
}

/// Escape text for an XML body.
pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_namespaces_text_and_entities() {
        let doc = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:response>
    <d:href>/cal/a%40b/</d:href>
    <d:propstat><d:prop>
      <c:calendar-data>BEGIN:VCALENDAR&#13;
SUMMARY:Fish &amp; chips&#13;
END:VCALENDAR</c:calendar-data>
      <c:supported-calendar-component-set><c:comp name="VEVENT"/></c:supported-calendar-component-set>
      <x:color xmlns:x="http://apple.com/ns/ical/"><![CDATA[#ff0000]]></x:color>
    </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
  </d:response>
</d:multistatus>"#;
        let root = parse(doc).unwrap();
        assert!(root.is(DAV, "multistatus"));
        let data = root.find(CALDAV, "calendar-data").unwrap();
        assert!(data.text.contains("SUMMARY:Fish & chips\r\n"));
        assert_eq!(root.find(CALDAV, "comp").unwrap().attr("name"), Some("VEVENT"));
        assert_eq!(root.find(APPLE, "color").unwrap().trimmed(), "#ff0000");
        assert_eq!(root.hrefs(), ["/cal/a%40b/"]);
    }
}
