//! Search boxes read as Outlook reads them: words (all required, matched at
//! the start of words), "exact phrases", `*` wildcards, `-word` / `NOT` to
//! leave out, `OR` between terms, and properties:
//!
//! | Property | Matches |
//! |---|---|
//! | `from:` | sender; a whole address matches only that address |
//! | `to:`, `cc:` | recipients (`bcc:` reads as `to:`) |
//! | `participants:` (`with:`) | sender or recipients |
//! | `subject:`, `body:` | subject; text of the message |
//! | `attachment:` (`filename:`) | names of attached files |
//! | `has:attachment`, `hasattachments:yes` | mail with files |
//! | `is:unread` / `read` / `flagged` / `pinned`, `isread:no`, `isflagged:yes` | state |
//! | `category:` (`tag:`) | tags |
//! | `received:` (`date:`, `sent:`), `before:`, `after:` | a day, month or year, `A..B`, `>=date`, `today`, `yesterday`, `this week`, `last month`, ... |
//!
//! [`ParsedSearch::sql`] turns a search into a filter on `messages`;
//! [`ParsedSearch::kql`] into Graph's `$search`.

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, TimeZone, Utc};

/// A value to match: a word, a "quoted phrase", or a pattern with `*` / `?`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    pub text:   String,
    pub phrase: bool,
}

impl Pattern {
    fn new(text: &str, phrase: bool) -> Self {
        Self { text: text.trim().to_string(), phrase }
    }

    /// Has a wildcard other than one `*` at the end (which FTS can do).
    fn inner_wildcard(&self) -> bool {
        !self.phrase && self.text.trim_end_matches('*').contains(['*', '?'])
    }

    fn has_wildcard(&self) -> bool {
        !self.phrase && self.text.contains(['*', '?'])
    }

    /// The text without wildcards.
    fn bare(&self) -> String {
        if self.phrase { self.text.clone() } else { self.text.replace(['*', '?'], "") }
    }

    /// A whole email address (`name@domain.tld`), matched exactly.
    fn exact_address(&self) -> Option<String> {
        if self.has_wildcard() {
            return None;
        }
        let t = self.text.trim_matches(|c| c == '<' || c == '>');
        let (local, domain) = t.split_once('@')?;
        let ok = !local.is_empty() && domain.contains('.') && !domain.ends_with('.') && !t.contains(char::is_whitespace);
        ok.then(|| t.to_lowercase())
    }

    /// FTS5 phrase: `"words"*` (prefix), or `"exact phrase"`; `None` when a
    /// wildcard needs LIKE instead.
    fn fts(&self) -> Option<String> {
        if self.inner_wildcard() {
            return None;
        }
        let text = self.text.trim_end_matches('*');
        if !text.chars().any(char::is_alphanumeric) {
            return None;
        }
        let quoted = format!("\"{}\"", text.replace('"', "\"\""));
        Some(if self.phrase { quoted } else { format!("{quoted}*") })
    }

    /// LIKE pattern (`\` escapes): `*` → `%`, `?` → `_`; `contains` wraps it
    /// in `%`, else it must match the whole value.
    fn like(&self, contains: bool) -> String {
        let mut out = String::new();
        for c in self.text.chars() {
            match c {
                '\\' | '%' | '_' => {
                    out.push('\\');
                    out.push(c);
                }
                '*' if !self.phrase => out.push('%'),
                '?' if !self.phrase => out.push('_'),
                c => out.push(c),
            }
        }
        if contains { format!("%{out}%") } else { out }
    }
}

/// Where a property looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    From,
    To,
    Cc,
    Participants,
    Subject,
    Body,
    Attachment,
    Tag,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TermKind {
    /// Anywhere: subject, sender, preview, text.
    Text(Pattern),
    Field(Field, Pattern),
    HasAttachment(bool),
    Read(bool),
    Flagged(bool),
    Pinned(bool),
    /// Received in `[from, to)` (UTC).
    Received { from: Option<DateTime<Utc>>, to: Option<DateTime<Utc>> },
    /// A close match for a property search (see [`ParsedSearch::relaxed`]).
    Near(Field, Pattern, Option<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Term {
    pub negate: bool,
    pub kind:   TermKind,
}

/// A search box's text, parsed.  Clauses are all required; the terms of a
/// clause are alternatives (`a OR b`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedSearch {
    pub clauses:  Vec<Vec<Term>>,
    /// Parts that couldn't be read (an unknown date), for the user.
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Term { negate: bool, key: Option<String>, value: String, quoted: bool },
    Or,
    Not,
}

/// Split into terms: `key:value`, `key:"a b"`, `"a b"`, `-term`, OR, NOT.
fn tokenize(input: &str) -> Vec<Token> {
    let chars: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    let quoted_at = |i: usize| matches!(chars.get(i), Some('"' | '“' | '”'));
    let read_quoted = |i: &mut usize| -> String {
        *i += 1;
        let start = *i;
        while *i < chars.len() && !quoted_at(*i) {
            *i += 1;
        }
        let s: String = chars[start..*i].iter().collect();
        *i += 1; // closing quote
        s
    };
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() || c == '(' || c == ')' {
            i += 1;
            continue;
        }
        let mut negate = false;
        if c == '-' && chars.get(i + 1).is_some_and(|n| !n.is_whitespace()) {
            negate = true;
            i += 1;
        }
        if quoted_at(i) {
            let value = read_quoted(&mut i);
            tokens.push(Token::Term { negate, key: None, value, quoted: true });
            continue;
        }
        let start = i;
        while i < chars.len() && !chars[i].is_whitespace() && !quoted_at(i) && chars[i] != ')' {
            if chars[i] == ':' {
                break;
            }
            i += 1;
        }
        let word: String = chars[start..i].iter().collect();
        if chars.get(i) == Some(&':') && !word.is_empty() && word.chars().all(|c| c.is_ascii_alphabetic()) {
            // key:value, key:"value", or key: value (a space after the colon)
            i += 1;
            let key = word.to_lowercase();
            while i < chars.len() && chars[i] == ' ' && key_takes_value(&key) {
                i += 1;
            }
            if quoted_at(i) {
                let value = read_quoted(&mut i);
                tokens.push(Token::Term { negate, key: Some(key), value, quoted: true });
            } else {
                let vstart = i;
                while i < chars.len() && !chars[i].is_whitespace() && chars[i] != ')' {
                    i += 1;
                }
                let value: String = chars[vstart..i].iter().collect();
                tokens.push(Token::Term { negate, key: Some(key), value, quoted: false });
            }
            continue;
        }
        // Not a property (e.g. "https://..."): the rest of the word is text.
        while i < chars.len() && !chars[i].is_whitespace() && !quoted_at(i) && chars[i] != ')' {
            i += 1;
        }
        let word: String = chars[start..i].iter().collect();
        match word.as_str() {
            "OR" | "|" | "||" if !negate => tokens.push(Token::Or),
            "NOT" if !negate => tokens.push(Token::Not),
            "AND" | "&&" if !negate => {}
            _ => {
                // received>=2026-01-01 and the like
                let lower = word.to_lowercase();
                let compare = ["received", "sent", "date"].iter().find_map(|k| {
                    lower.strip_prefix(k).filter(|rest| rest.starts_with(['<', '>', '='])).map(|rest| (k, rest))
                });
                match compare {
                    Some((key, rest)) => tokens.push(Token::Term { negate, key: Some(key.to_string()), value: rest.to_string(), quoted: false }),
                    None => tokens.push(Token::Term { negate, key: None, value: word, quoted: false }),
                }
            }
        }
    }
    tokens
}

const KEYS: &[&str] = &[
    "from", "to", "cc", "bcc", "participants", "with", "people", "subject", "title", "body", "content", "attachment",
    "attachments", "filename", "file", "has", "hasattachment", "hasattachments", "is", "isread", "isflagged",
    "category", "categories", "tag", "label", "received", "sent", "date", "before", "after",
];

fn key_takes_value(key: &str) -> bool {
    KEYS.contains(&key)
}

fn yes_no(value: &str) -> Option<bool> {
    match value.to_lowercase().as_str() {
        "yes" | "true" | "1" | "y" => Some(true),
        "no" | "false" | "0" | "n" => Some(false),
        _ => None,
    }
}

impl ParsedSearch {
    /// Parse `text`; dates are read in the computer's time zone.
    pub fn parse(text: &str) -> Self {
        Self::parse_at(text, Local::now())
    }

    pub fn parse_at<Tz: TimeZone>(text: &str, now: DateTime<Tz>) -> Self {
        let mut out = ParsedSearch::default();
        let mut pending_not = false;
        let mut pending_or = false;
        for token in tokenize(text) {
            match token {
                Token::Or => pending_or = !out.clauses.is_empty(),
                Token::Not => pending_not = !pending_not,
                Token::Term { negate, key, value, quoted } => {
                    let Some(kind) = out.term_kind(key.as_deref(), &value, quoted, &now) else {
                        pending_not = false;
                        pending_or = false;
                        continue;
                    };
                    let term = Term { negate: negate != pending_not, kind };
                    match out.clauses.last_mut() {
                        Some(clause) if pending_or => clause.push(term),
                        _ => out.clauses.push(vec![term]),
                    }
                    pending_not = false;
                    pending_or = false;
                }
            }
        }
        out
    }

    fn term_kind<Tz: TimeZone>(&mut self, key: Option<&str>, value: &str, quoted: bool, now: &DateTime<Tz>) -> Option<TermKind> {
        let pattern = || Pattern::new(value, quoted);
        let Some(key) = key else {
            // A lone "-" or "*" finds nothing in particular.
            return value.chars().any(char::is_alphanumeric).then(|| TermKind::Text(pattern()));
        };
        if value.trim().is_empty() {
            return None;
        }
        let field = |f| Some(TermKind::Field(f, pattern()));
        match key {
            "from" => field(Field::From),
            "to" | "bcc" => field(Field::To),
            "cc" => field(Field::Cc),
            "participants" | "with" | "people" => field(Field::Participants),
            "subject" | "title" => field(Field::Subject),
            "body" | "content" => field(Field::Body),
            "attachment" | "attachments" | "filename" | "file" => match yes_no(value) {
                Some(b) => Some(TermKind::HasAttachment(b)),
                None => field(Field::Attachment),
            },
            "category" | "categories" | "tag" | "label" => field(Field::Tag),
            "hasattachment" | "hasattachments" => Some(TermKind::HasAttachment(yes_no(value).unwrap_or(true))),
            "has" => match value.to_lowercase().trim_end_matches('s') {
                "attachment" | "file" => Some(TermKind::HasAttachment(true)),
                "flag" => Some(TermKind::Flagged(true)),
                _ => self.unknown(key, value),
            },
            "is" => match value.to_lowercase().as_str() {
                "unread" => Some(TermKind::Read(false)),
                "read" => Some(TermKind::Read(true)),
                "flagged" | "starred" => Some(TermKind::Flagged(true)),
                "pinned" => Some(TermKind::Pinned(true)),
                _ => self.unknown(key, value),
            },
            "isread" => yes_no(value).map(TermKind::Read),
            "isflagged" => yes_no(value).map(TermKind::Flagged),
            "received" | "sent" | "date" | "before" | "after" => {
                let range = date_range(key, value, now);
                if range.is_none() {
                    self.warnings.push(format!("Couldn't read the date “{value}”"));
                }
                range.map(|(from, to)| TermKind::Received { from, to })
            }
            _ => Some(TermKind::Text(Pattern::new(&format!("{key}:{value}"), quoted))),
        }
    }

    fn unknown(&mut self, key: &str, value: &str) -> Option<TermKind> {
        self.warnings.push(format!("“{key}:{value}” isn't something Tokushi can search for"));
        None
    }

    pub fn is_empty(&self) -> bool {
        self.clauses.is_empty()
    }

    /// Words to mark in the list: what positive terms look for.
    pub fn highlights(&self) -> Vec<String> {
        let mut words: Vec<String> = Vec::new();
        for term in self.clauses.iter().flatten().filter(|t| !t.negate) {
            let p = match &term.kind {
                TermKind::Text(p) | TermKind::Field(_, p) => p,
                _ => continue,
            };
            let pieces: Vec<String> = if p.phrase {
                vec![p.text.clone()]
            } else {
                p.text.split(['*', '?']).map(str::to_string).collect()
            };
            for piece in pieces {
                let piece = piece.trim().to_string();
                if piece.chars().count() >= 2 && !words.iter().any(|w| w.eq_ignore_ascii_case(&piece)) {
                    words.push(piece);
                }
            }
        }
        words
    }

    /// The words that name what's looked for, without properties that
    /// aren't text (for people and events): "from:jo budget" → jo, budget.
    pub fn plain_words(&self) -> Vec<String> {
        self.clauses
            .iter()
            .flatten()
            .filter(|t| !t.negate)
            .filter_map(|t| match &t.kind {
                TermKind::Text(p) | TermKind::Field(_, p) => Some(p.bare()),
                _ => None,
            })
            .filter(|w| !w.trim().is_empty())
            .collect()
    }

    /// Whether any property search can be loosened into close matches.
    pub fn has_property_terms(&self) -> bool {
        self.clauses.iter().flatten().any(|t| !t.negate && matches!(t.kind, TermKind::Field(f, _) if f != Field::Tag))
    }

    /// The same search with property terms loosened (`from:addr` → mail
    /// from, to or mentioning that person; `subject:x` → x anywhere), for
    /// close matches.  `name_of` gives the name an address is known by.
    pub fn relaxed(&self, name_of: impl Fn(&str) -> Option<String>) -> ParsedSearch {
        let clauses = self
            .clauses
            .iter()
            .map(|clause| {
                clause
                    .iter()
                    .map(|t| match &t.kind {
                        TermKind::Field(f, p) if !t.negate && *f != Field::Tag => {
                            let name = p.exact_address().and_then(|a| name_of(&a));
                            Term { negate: false, kind: TermKind::Near(*f, p.clone(), name) }
                        }
                        _ => t.clone(),
                    })
                    .collect()
            })
            .collect();
        ParsedSearch { clauses, warnings: Vec::new() }
    }

    /// Graph `$search` (KQL) asking for at least what this search finds
    /// (states, dates and exclusions are left to the local search).
    pub fn kql(&self) -> Option<String> {
        let clean = |s: &str| {
            let s = s.replace(['"', '\\', '(', ')'], " ");
            // Only a trailing * works there.
            let trailing = s.ends_with('*');
            let mut s = s.replace(['*', '?'], " ").trim().to_string();
            if trailing && !s.is_empty() && !s.contains(' ') {
                s.push('*');
            }
            s
        };
        let mut parts = Vec::new();
        for clause in &self.clauses {
            let [term] = clause.as_slice() else { continue };
            if term.negate {
                continue;
            }
            let part = match &term.kind {
                TermKind::Text(p) => clean(&p.text),
                TermKind::Field(f, p) => {
                    let key = match f {
                        Field::From => "from",
                        Field::To => "to",
                        Field::Cc => "cc",
                        Field::Participants => "participants",
                        Field::Subject => "subject",
                        Field::Body => "body",
                        Field::Attachment => "attachment",
                        Field::Tag => "category",
                    };
                    let v = clean(&p.text);
                    if v.is_empty() || v.contains(' ') { v } else { format!("{key}:{v}") }
                }
                TermKind::HasAttachment(true) => "hasAttachments:true".into(),
                _ => continue,
            };
            if !part.is_empty() {
                parts.push(part);
            }
        }
        (!parts.is_empty()).then(|| parts.join(" "))
    }

    /// The filter as SQL on `messages` (columns unqualified), with its
    /// values in order.  `attachments`: words also match file names (the
    /// Attachments tab).
    pub fn sql(&self, attachments: bool) -> SqlFilter {
        let mut f = SqlFilter::default();
        let mut parts = Vec::new();
        for clause in &self.clauses {
            let alts: Vec<String> = clause.iter().map(|t| t.sql(&mut f, attachments)).collect();
            parts.push(if alts.len() == 1 { alts.into_iter().next().unwrap_or_default() } else { format!("({})", alts.join(" OR ")) });
        }
        f.sql = if parts.is_empty() { "1".into() } else { parts.join(" AND ") };
        f
    }

    /// Addresses the search names exactly (`from:a@b.com`), lower-case.
    pub fn exact_addresses(&self) -> Vec<String> {
        self.clauses
            .iter()
            .flatten()
            .filter(|t| !t.negate)
            .filter_map(|t| match &t.kind {
                TermKind::Field(Field::From | Field::To | Field::Cc | Field::Participants, p) => p.exact_address(),
                _ => None,
            })
            .collect()
    }

    /// Terms that look in recipients (for showing what matched).
    pub fn recipient_patterns(&self) -> Vec<(Field, Pattern)> {
        self.clauses
            .iter()
            .flatten()
            .filter(|t| !t.negate)
            .filter_map(|t| match &t.kind {
                TermKind::Field(f @ (Field::To | Field::Cc | Field::Participants), p) => Some((*f, p.clone())),
                _ => None,
            })
            .collect()
    }

    /// Whether the search looks at attachment names.
    pub fn names_attachments(&self) -> bool {
        self.clauses.iter().flatten().any(|t| matches!(t.kind, TermKind::Field(Field::Attachment, _)))
    }
}

/// A WHERE fragment and the values for its `?`s.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SqlFilter {
    pub sql:   String,
    pub binds: Vec<SqlValue>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SqlValue {
    Text(String),
    Int(i64),
}

impl SqlFilter {
    fn text(&mut self, v: impl Into<String>) -> &'static str {
        self.binds.push(SqlValue::Text(v.into()));
        "?"
    }

    fn int(&mut self, v: i64) -> &'static str {
        self.binds.push(SqlValue::Int(v));
        "?"
    }
}

const TEXT_COLUMNS: [&str; 5] = ["subject", "from_name", "from_address", "preview", "body_text"];

/// `col LIKE ?` for each column, OR'ed.
fn like_any(f: &mut SqlFilter, columns: &[&str], pattern: &str) -> String {
    let parts: Vec<String> = columns.iter().map(|c| format!("COALESCE({c}, '') LIKE {} ESCAPE '\\'", f.text(pattern))).collect();
    format!("({})", parts.join(" OR "))
}

fn fts_in(f: &mut SqlFilter, expr: String) -> String {
    format!("id IN (SELECT rowid FROM messages_fts WHERE messages_fts MATCH {})", f.text(expr))
}

/// The address in a recipient list (`Name <a@b>, c@d`): as `<addr>`, or a
/// bare entry.
fn recipient_has(f: &mut SqlFilter, column: &str, address: &str) -> String {
    let list = format!("lower(', ' || COALESCE({column}, '') || ',')");
    format!(
        "(instr({list}, {}) > 0 OR instr({list}, {}) > 0)",
        f.text(format!("<{address}>")),
        f.text(format!(", {address},")),
    )
}

fn recipient_columns(field: Field) -> &'static [&'static str] {
    match field {
        Field::To => &["to_addresses"],
        Field::Cc => &["cc_addresses"],
        _ => &["to_addresses", "cc_addresses"],
    }
}

fn attachment_name_like(f: &mut SqlFilter, pattern: &str) -> String {
    format!(
        "(has_attachments = 1 AND EXISTS (SELECT 1 FROM json_each(CASE WHEN json_valid(attachments) THEN attachments ELSE '[]' END)
           WHERE COALESCE(json_extract(value, '$.name'), '') LIKE {} ESCAPE '\\'))",
        f.text(pattern)
    )
}

impl Term {
    fn sql(&self, f: &mut SqlFilter, attachments: bool) -> String {
        let s = self.positive_sql(f, attachments);
        if self.negate { format!("NOT ({s})") } else { s }
    }

    fn positive_sql(&self, f: &mut SqlFilter, attachments: bool) -> String {
        match &self.kind {
            TermKind::Text(p) => {
                let text = text_sql(f, p);
                if attachments { format!("({text} OR {})", attachment_name_like(f, &p.like(true))) } else { text }
            }
            TermKind::Field(field, p) => field_sql(f, *field, p),
            TermKind::HasAttachment(b) => format!("has_attachments = {}", f.int(*b as i64)),
            TermKind::Read(b) => format!("is_read = {}", f.int(*b as i64)),
            TermKind::Flagged(b) => format!("is_flagged = {}", f.int(*b as i64)),
            TermKind::Pinned(b) => format!("is_pinned = {}", f.int(*b as i64)),
            TermKind::Received { from, to } => {
                let mut parts = Vec::new();
                if let Some(from) = from {
                    parts.push(format!("datetime(date_received) >= datetime({})", f.text(from.to_rfc3339())));
                }
                if let Some(to) = to {
                    parts.push(format!("datetime(date_received) < datetime({})", f.text(to.to_rfc3339())));
                }
                if parts.is_empty() { "1".into() } else { format!("({})", parts.join(" AND ")) }
            }
            TermKind::Near(field, p, name) => near_sql(f, *field, p, name.as_deref()),
        }
    }
}

/// Anywhere in the message's text.
fn text_sql(f: &mut SqlFilter, p: &Pattern) -> String {
    match p.fts() {
        Some(expr) => fts_in(f, expr),
        None => like_any(f, &TEXT_COLUMNS, &p.like(true)),
    }
}

fn field_sql(f: &mut SqlFilter, field: Field, p: &Pattern) -> String {
    match field {
        Field::From => {
            if let Some(address) = p.exact_address() {
                format!("lower(from_address) = {}", f.text(address))
            } else if p.has_wildcard() {
                let pat = p.like(false);
                format!(
                    "(from_address LIKE {a} ESCAPE '\\' OR from_name LIKE {b} ESCAPE '\\' OR from_name LIKE {c} ESCAPE '\\')",
                    a = f.text(pat.clone()),
                    b = f.text(pat.clone()),
                    c = f.text(format!("% {pat}")),
                )
            } else if p.text.contains('@') {
                // The start of an address ("john@marsb").
                format!("from_address LIKE {} ESCAPE '\\'", f.text(format!("{}%", p.like(false))))
            } else {
                match p.fts() {
                    Some(expr) => fts_in(f, format!("{{from_name from_address}} : {expr}")),
                    None => like_any(f, &["from_name", "from_address"], &p.like(true)),
                }
            }
        }
        Field::To | Field::Cc | Field::Participants => {
            let mut parts = Vec::new();
            if field == Field::Participants {
                parts.push(field_sql(f, Field::From, p));
            }
            for column in recipient_columns(field) {
                parts.push(match p.exact_address() {
                    Some(address) => recipient_has(f, column, &address),
                    None => format!("COALESCE({column}, '') LIKE {} ESCAPE '\\'", f.text(p.like(true))),
                });
            }
            format!("({})", parts.join(" OR "))
        }
        Field::Subject => match p.fts() {
            Some(expr) => fts_in(f, format!("subject : {expr}")),
            None => like_any(f, &["subject"], &p.like(true)),
        },
        Field::Body => match p.fts() {
            Some(expr) => fts_in(f, format!("{{preview body_text}} : {expr}")),
            None => like_any(f, &["preview", "body_text"], &p.like(true)),
        },
        Field::Attachment => attachment_name_like(f, &p.like(true)),
        Field::Tag => format!(
            "id IN (SELECT message_id FROM message_tags WHERE tag LIKE {} ESCAPE '\\')",
            f.text(p.like(false))
        ),
    }
}

/// Close to a property search: the person anywhere (sender, recipients,
/// mentioned, or a sender with the same name), or the words anywhere.
fn near_sql(f: &mut SqlFilter, field: Field, p: &Pattern, name: Option<&str>) -> String {
    let mut parts = vec![text_sql(f, p)];
    match field {
        Field::From | Field::To | Field::Cc | Field::Participants => {
            parts.push(field_sql(f, Field::Participants, p));
            if let Some(name) = name.filter(|n| !n.trim().is_empty()) {
                parts.push(format!("lower(from_name) = lower({})", f.text(name)));
                let phrase = Pattern::new(name, true);
                parts.push(text_sql(f, &phrase));
            }
            if let Some(address) = p.exact_address() {
                // The address's own words ("john.smith" of john.smith@…).
                let local = address.split('@').next().unwrap_or_default().replace(['.', '_', '-', '+'], " ");
                if local.trim().chars().count() >= 3 {
                    parts.push(text_sql(f, &Pattern::new(&local, true)));
                }
            }
        }
        Field::Attachment => parts.push(attachment_name_like(f, &p.like(true))),
        _ => {}
    }
    format!("({})", parts.join(" OR "))
}

// ── Dates ──────────────────────────────────────────────────────────────────

/// `[from, to)` in UTC; either end may be open.
type Range = (Option<DateTime<Utc>>, Option<DateTime<Utc>>);

/// The range a date property's value names, in `now`'s time zone.
fn date_range<Tz: TimeZone>(key: &str, value: &str, now: &DateTime<Tz>) -> Option<Range> {
    let tz = now.timezone();
    let today = now.date_naive();
    let start = |d: NaiveDate| -> Option<DateTime<Utc>> {
        tz.from_local_datetime(&d.and_hms_opt(0, 0, 0)?).earliest().map(|t| t.with_timezone(&Utc))
    };
    let v = value.trim().to_lowercase();
    let (op, rest) = ["<=", ">=", "<", ">", "="]
        .iter()
        .find_map(|op| v.strip_prefix(op).map(|r| (*op, r.trim())))
        .unwrap_or(("", v.as_str()));
    let (lo, hi) = if let Some((a, b)) = rest.split_once("..") {
        let (a, b) = (day_span(a, today)?, day_span(b, today)?);
        (a.0, b.1)
    } else {
        day_span(rest, today)?
    };
    let (from, to) = match (key, op) {
        ("before", _) | (_, "<") => (None, Some(lo)),
        ("after", _) | (_, ">") => (Some(hi), None),
        (_, "<=") => (None, Some(hi)),
        (_, ">=") => (Some(lo), None),
        _ => (Some(lo), Some(hi)),
    };
    let from = match from {
        Some(d) => Some(start(d)?),
        None => None,
    };
    let to = match to {
        Some(d) => Some(start(d)?),
        None => None,
    };
    Some((from, to))
}

/// The days a value names, `[first, past last)`: a date, a month
/// (2026-03), a year, or words (today, this week, last month, ...).
fn day_span(value: &str, today: NaiveDate) -> Option<(NaiveDate, NaiveDate)> {
    let words: String = value.chars().filter(|c| c.is_alphanumeric()).collect();
    let week_start = today - Duration::days(today.weekday().num_days_from_monday() as i64);
    let month_start = today.with_day(1)?;
    let next_month = |d: NaiveDate| if d.month() == 12 { NaiveDate::from_ymd_opt(d.year() + 1, 1, 1) } else { NaiveDate::from_ymd_opt(d.year(), d.month() + 1, 1) };
    let prev_month = |d: NaiveDate| if d.month() == 1 { NaiveDate::from_ymd_opt(d.year() - 1, 12, 1) } else { NaiveDate::from_ymd_opt(d.year(), d.month() - 1, 1) };
    let day = Duration::days(1);
    match words.as_str() {
        "today" => return Some((today, today + day)),
        "yesterday" => return Some((today - day, today)),
        "thisweek" => return Some((week_start, week_start + Duration::days(7))),
        "lastweek" => return Some((week_start - Duration::days(7), week_start)),
        "thismonth" => return Some((month_start, next_month(month_start)?)),
        "lastmonth" => return Some((prev_month(month_start)?, month_start)),
        "thisyear" => return Some((NaiveDate::from_ymd_opt(today.year(), 1, 1)?, NaiveDate::from_ymd_opt(today.year() + 1, 1, 1)?)),
        "lastyear" => return Some((NaiveDate::from_ymd_opt(today.year() - 1, 1, 1)?, NaiveDate::from_ymd_opt(today.year(), 1, 1)?)),
        _ => {}
    }
    let v = value.trim();
    for fmt in ["%Y-%m-%d", "%Y/%m/%d", "%m/%d/%Y", "%m/%d/%y", "%Y.%m.%d", "%d.%m.%Y"] {
        if let Ok(d) = NaiveDate::parse_from_str(v, fmt) {
            return Some((d, d + day));
        }
    }
    let parts: Vec<&str> = v.split(['-', '/']).collect();
    if let [y, m] = parts.as_slice() {
        if let (Ok(y), Ok(m)) = (y.parse::<i32>(), m.parse::<u32>()) {
            let first = NaiveDate::from_ymd_opt(y, m, 1)?;
            return Some((first, next_month(first)?));
        }
    }
    if v.len() == 4 {
        if let Ok(y) = v.parse::<i32>() {
            return Some((NaiveDate::from_ymd_opt(y, 1, 1)?, NaiveDate::from_ymd_opt(y + 1, 1, 1)?));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn now() -> DateTime<FixedOffset> {
        FixedOffset::east_opt(0).unwrap().with_ymd_and_hms(2026, 12, 3, 15, 0, 0).unwrap()
    }

    fn parse(text: &str) -> ParsedSearch {
        ParsedSearch::parse_at(text, now())
    }

    fn kinds(text: &str) -> Vec<Vec<(bool, TermKind)>> {
        parse(text).clauses.into_iter().map(|c| c.into_iter().map(|t| (t.negate, t.kind)).collect()).collect()
    }

    fn word(t: &str) -> TermKind {
        TermKind::Text(Pattern::new(t, false))
    }

    #[test]
    fn words_phrases_and_properties() {
        assert_eq!(kinds("budget  q1"), vec![vec![(false, word("budget"))], vec![(false, word("q1"))]]);
        assert_eq!(kinds("\"q1 budget\""), vec![vec![(false, TermKind::Text(Pattern::new("q1 budget", true)))]]);
        assert_eq!(
            kinds("FROM:John@Example.com subject:\"the plan\""),
            vec![
                vec![(false, TermKind::Field(Field::From, Pattern::new("John@Example.com", false)))],
                vec![(false, TermKind::Field(Field::Subject, Pattern::new("the plan", true)))],
            ]
        );
        assert_eq!(kinds("from: jo"), vec![vec![(false, TermKind::Field(Field::From, Pattern::new("jo", false)))]]);
        assert_eq!(kinds("https://x.example/a"), vec![vec![(false, word("https://x.example/a"))]], "a link is text");
        assert_eq!(kinds("has:attachment is:unread"), vec![vec![(false, TermKind::HasAttachment(true))], vec![(false, TermKind::Read(false))]]);
        assert_eq!(kinds("isflagged:yes"), vec![vec![(false, TermKind::Flagged(true))]]);
    }

    #[test]
    fn not_and_or() {
        assert_eq!(kinds("-spam"), vec![vec![(true, word("spam"))]]);
        assert_eq!(kinds("NOT spam"), vec![vec![(true, word("spam"))]]);
        assert_eq!(kinds("a OR b c"), vec![vec![(false, word("a")), (false, word("b"))], vec![(false, word("c"))]]);
        assert_eq!(kinds("OR a"), vec![vec![(false, word("a"))]], "a leading OR is ignored");
        assert_eq!(kinds("a OR"), vec![vec![(false, word("a"))]]);
        assert_eq!(kinds("x - y *"), vec![vec![(false, word("x"))], vec![(false, word("y"))]]);
    }

    #[test]
    fn addresses() {
        assert_eq!(Pattern::new("John@Example.com", false).exact_address().as_deref(), Some("john@example.com"));
        assert_eq!(Pattern::new("john@marsb", false).exact_address(), None, "partial");
        assert_eq!(Pattern::new("*@example.com", false).exact_address(), None, "wildcard");
        assert_eq!(parse("from:a@b.co to:c@d.co subject:x").exact_addresses(), ["a@b.co", "c@d.co"]);
    }

    #[test]
    fn fts_and_like() {
        assert_eq!(Pattern::new("budg", false).fts().as_deref(), Some("\"budg\"*"));
        assert_eq!(Pattern::new("budg*", false).fts().as_deref(), Some("\"budg\"*"));
        assert_eq!(Pattern::new("q1 \"plan\"", true).fts().as_deref(), Some("\"q1 \"\"plan\"\"\""));
        assert_eq!(Pattern::new("b*t", false).fts(), None);
        assert_eq!(Pattern::new("b*t_%", false).like(true), "%b%t\\_\\%%");
        assert_eq!(Pattern::new("*@acme.com", false).like(false), "%@acme.com");
        assert_eq!(Pattern::new("---", false).fts(), None, "no words: LIKE");
    }

    #[test]
    fn dates() {
        let range = |text: &str| match &parse(text).clauses[0][0].kind {
            TermKind::Received { from, to } => (from.map(|d| d.to_rfc3339()), to.map(|d| d.to_rfc3339())),
            k => panic!("{k:?}"),
        };
        let day = |s: &str| Some(format!("{s}T00:00:00+00:00"));
        assert_eq!(range("received:2026-11-05"), (day("2026-11-05"), day("2026-11-06")));
        assert_eq!(range("received:today"), (day("2026-12-03"), day("2026-12-04")));
        assert_eq!(range("received:\"this week\""), (day("2026-11-30"), day("2026-12-07")));
        assert_eq!(range("received:lastmonth"), (day("2026-11-01"), day("2026-12-01")));
        assert_eq!(range("received:2026-01..2026-02"), (day("2026-01-01"), day("2026-03-01")));
        assert_eq!(range("received>=2026-11-05"), (day("2026-11-05"), None));
        assert_eq!(range("before:2026-11-05"), (None, day("2026-11-05")));
        assert_eq!(range("after:2026-11-05"), (day("2026-11-06"), None));
        assert_eq!(range("received:2025"), (day("2025-01-01"), day("2026-01-01")));
        let bad = parse("received:someday budget");
        assert_eq!(bad.clauses.len(), 1);
        assert_eq!(bad.warnings.len(), 1);
    }

    #[test]
    fn kql_for_graph() {
        assert_eq!(parse("from:a@b.co budget -spam is:unread").kql().as_deref(), Some("from:a@b.co budget"));
        assert_eq!(parse("subject:\"q1 plan\" inv*").kql().as_deref(), Some("q1 plan inv*"));
        assert_eq!(parse("is:unread").kql(), None);
    }

    #[test]
    fn highlights_skip_wildcards_and_exclusions() {
        assert_eq!(parse("budg* -spam \"q1 plan\" from:jo*hn").highlights(), ["budg", "q1 plan", "jo", "hn"]);
    }
}
