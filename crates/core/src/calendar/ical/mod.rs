//! iCalendar (RFC 5545): objects parsed into components and properties,
//! changed, and written back.  Properties keep their values as written, so
//! whatever Tokushi doesn't understand (other clients' `X-` properties,
//! attachments, ...) survives an edit unchanged.

mod event;
mod file;
mod itip;
mod recur;
#[cfg(test)]
mod tests;
mod time;

pub use event::*;
pub use file::*;
pub use itip::*;
pub use recur::*;
pub use time::*;

/// A content line: `NAME;PARAM=value:value`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Property {
    /// Upper-case.
    pub name:   String,
    /// Names upper-case; values without their quotes.
    pub params: Vec<(String, String)>,
    /// As written (TEXT values escaped; see [`Property::text`]).
    pub value:  String,
}

impl Property {
    pub fn new(name: &str, value: impl Into<String>) -> Self {
        Self { name: name.to_ascii_uppercase(), params: Vec::new(), value: value.into() }
    }

    /// A TEXT property (the value is escaped).
    pub fn text_value(name: &str, text: &str) -> Self {
        Self::new(name, escape(text))
    }

    pub fn with_param(mut self, name: &str, value: impl Into<String>) -> Self {
        self.set_param(name, value);
        self
    }

    pub fn param(&self, name: &str) -> Option<&str> {
        self.params.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    pub fn set_param(&mut self, name: &str, value: impl Into<String>) {
        let value = value.into();
        match self.params.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
            Some(p) => p.1 = value,
            None => self.params.push((name.to_ascii_uppercase(), value)),
        }
    }

    pub fn remove_param(&mut self, name: &str) {
        self.params.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
    }

    /// The value as text (unescaped).
    pub fn text(&self) -> String {
        unescape(&self.value)
    }

    /// A list value (`CATEGORIES:a,b\,c`) as texts.
    pub fn texts(&self) -> Vec<String> {
        split_unescaped(&self.value, ',').into_iter().map(|s| unescape(&s)).collect()
    }

    /// A `mailto:` value as the address (ORGANIZER, ATTENDEE).
    pub fn address(&self) -> String {
        let v = self.value.trim();
        let v = if v.len() >= 7 && v[..7].eq_ignore_ascii_case("mailto:") { &v[7..] } else { v };
        v.trim().to_string()
    }

    fn write(&self, out: &mut String) {
        let mut line = self.name.clone();
        for (name, value) in &self.params {
            line.push(';');
            line.push_str(name);
            line.push('=');
            line.push_str(&param_value(value));
        }
        line.push(':');
        line.push_str(&self.value);
        fold(&line, out);
    }
}

/// A `BEGIN:NAME` … `END:NAME` block.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Component {
    /// Upper-case (`VCALENDAR`, `VEVENT`, `VALARM`, ...).
    pub name:       String,
    pub properties: Vec<Property>,
    pub components: Vec<Component>,
}

impl Component {
    pub fn new(name: &str) -> Self {
        Self { name: name.to_ascii_uppercase(), ..Default::default() }
    }

    /// The first component in `text` (normally the `VCALENDAR`).  Lenient:
    /// unknown lines are skipped and unclosed components closed.
    pub fn parse(text: &str) -> Option<Component> {
        let mut stack: Vec<Component> = Vec::new();
        for line in unfold(text) {
            let Some(prop) = parse_line(&line) else { continue };
            match prop.name.as_str() {
                "BEGIN" => stack.push(Component::new(prop.value.trim())),
                "END" => {
                    let name = prop.value.trim().to_ascii_uppercase();
                    if !stack.iter().any(|c| c.name == name) {
                        continue; // closes nothing that's open
                    }
                    // Close up to the matching component.
                    while let Some(done) = stack.pop() {
                        let matched = done.name == name;
                        match stack.last_mut() {
                            Some(parent) => parent.components.push(done),
                            None => return Some(done),
                        }
                        if matched {
                            break;
                        }
                    }
                }
                _ => {
                    if let Some(current) = stack.last_mut() {
                        current.properties.push(prop);
                    }
                }
            }
        }
        // Unterminated: close what's open.
        while let Some(done) = stack.pop() {
            match stack.last_mut() {
                Some(parent) => parent.components.push(done),
                None => return Some(done),
            }
        }
        None
    }

    /// As iCalendar text (CRLF line ends, long lines folded).
    pub fn to_ics(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) {
        fold(&format!("BEGIN:{}", self.name), out);
        for p in &self.properties {
            p.write(out);
        }
        for c in &self.components {
            c.write(out);
        }
        fold(&format!("END:{}", self.name), out);
    }

    pub fn get(&self, name: &str) -> Option<&Property> {
        self.properties.iter().find(|p| p.name.eq_ignore_ascii_case(name))
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Property> {
        self.properties.iter_mut().find(|p| p.name.eq_ignore_ascii_case(name))
    }

    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Property> + 'a {
        self.properties.iter().filter(move |p| p.name.eq_ignore_ascii_case(name))
    }

    /// A TEXT property's value, unescaped.
    pub fn text(&self, name: &str) -> Option<String> {
        self.get(name).map(Property::text)
    }

    /// Replace every `prop.name` property with `prop` (in the first one's place).
    pub fn set(&mut self, prop: Property) {
        match self.properties.iter().position(|p| p.name == prop.name) {
            Some(i) => {
                self.properties[i] = prop;
                let name = self.properties[i].name.clone();
                let mut seen = false;
                self.properties.retain(|p| {
                    if p.name != name {
                        return true;
                    }
                    let keep = !seen;
                    seen = true;
                    keep
                });
            }
            None => self.properties.push(prop),
        }
    }

    /// Set a TEXT property; an empty text removes it.
    pub fn set_text(&mut self, name: &str, text: &str) {
        if text.is_empty() {
            self.remove(name);
        } else {
            self.set(Property::text_value(name, text));
        }
    }

    pub fn push(&mut self, prop: Property) {
        self.properties.push(prop);
    }

    pub fn remove(&mut self, name: &str) {
        self.properties.retain(|p| !p.name.eq_ignore_ascii_case(name));
    }

    pub fn children<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Component> + 'a {
        self.components.iter().filter(move |c| c.name.eq_ignore_ascii_case(name))
    }

    pub fn children_mut<'a>(&'a mut self, name: &'a str) -> impl Iterator<Item = &'a mut Component> + 'a {
        self.components.iter_mut().filter(move |c| c.name.eq_ignore_ascii_case(name))
    }
}

// ── Text ─────────────────────────────────────────────────────────────────────

/// Escape a TEXT value (`\`, `;`, `,`, newlines).
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.replace("\r\n", "\n").chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

pub fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(c) => out.push(c),
            None => out.push('\\'),
        }
    }
    out
}

/// Split on `sep` where it isn't escaped (the parts stay escaped).
fn split_unescaped(value: &str, sep: char) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut escaped = false;
    for c in value.chars() {
        if escaped {
            parts.last_mut().unwrap().push('\\');
            parts.last_mut().unwrap().push(c);
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == sep {
            parts.push(String::new());
        } else {
            parts.last_mut().unwrap().push(c);
        }
    }
    parts.into_iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()
}

/// A parameter value, quoted when it has to be (RFC 6868 isn't needed:
/// quotes become apostrophes, newlines spaces).
fn param_value(value: &str) -> String {
    if value.starts_with('"') {
        return value.to_string(); // a list of quoted values, as read
    }
    let clean: String = value.chars().map(|c| match c {
        '"' => '\'',
        '\r' | '\n' => ' ',
        c => c,
    }).collect();
    if clean.contains([':', ';', ',']) {
        format!("\"{clean}\"")
    } else {
        clean
    }
}

// ── Lines ────────────────────────────────────────────────────────────────────

/// Join folded lines (a line starting with a space or tab continues the last).
fn unfold(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(rest) = raw.strip_prefix([' ', '\t']) {
            if let Some(last) = lines.last_mut() {
                last.push_str(rest);
                continue;
            }
        }
        if !raw.trim().is_empty() {
            lines.push(raw.to_string());
        }
    }
    lines
}

fn parse_line(line: &str) -> Option<Property> {
    // The name runs to the first `;` or `:`.
    let name_end = line.find([';', ':'])?;
    let name = line[..name_end].trim().to_ascii_uppercase();
    if name.is_empty() {
        return None;
    }
    let mut params = Vec::new();
    let bytes = line.as_bytes();
    let mut i = name_end;
    while i < line.len() && bytes[i] == b';' {
        i += 1;
        let eq = line[i..].find(['=', ':', ';']).map(|n| n + i)?;
        let pname = line[i..eq].trim().to_ascii_uppercase();
        if bytes[eq] != b'=' {
            // A parameter without a value: skip it.
            i = eq;
            continue;
        }
        i = eq + 1;
        // The value: quoted strings may hold `:` `;` `,`.
        let start = i;
        let mut quoted = false;
        while i < line.len() {
            match bytes[i] {
                b'"' => quoted = !quoted,
                b';' | b':' if !quoted => break,
                _ => {}
            }
            i += 1;
        }
        let raw = &line[start..i];
        let value = match raw.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
            Some(inner) if !inner.contains('"') => inner.to_string(),
            _ => raw.to_string(),
        };
        params.push((pname, value));
    }
    if i >= line.len() || bytes[i] != b':' {
        return None;
    }
    Some(Property { name, params, value: line[i + 1..].to_string() })
}

/// Write `line` folded at 75 octets (not inside a character), CRLF-ended.
fn fold(line: &str, out: &mut String) {
    let mut width = 0;
    for c in line.chars() {
        let len = c.len_utf8();
        if width + len > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += len;
    }
    out.push_str("\r\n");
}

/// The product id Tokushi writes.
pub const PRODID: &str = "-//Tokushi//Tokushi Mail//EN";

/// An empty `VCALENDAR` (VERSION, PRODID).
pub fn new_calendar() -> Component {
    let mut cal = Component::new("VCALENDAR");
    cal.push(Property::new("VERSION", "2.0"));
    cal.push(Property::new("PRODID", PRODID));
    cal
}
