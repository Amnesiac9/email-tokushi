//! Meeting details written in an email's text: a Zoom invitation pasted
//! into a message, Webex's or GoTo's invitation text, Google Calendar's
//! "copy meeting details".  Found by the join link; the time, its zone and
//! the topic are read from the text around it, for "Add to calendar".
//! A time someone only suggests ("How about 1pm today?") is `suggest`'s.

mod suggest;

pub use suggest::{names_a_time, suggest, suggest_in_reply, Suggestion};

use std::collections::HashMap;
use std::sync::OnceLock;

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use chrono_tz::Tz;

use super::ical::{html_to_plain, meeting_link, Zone};
use super::tz;
use crate::types::MessageBody;

/// How long a meeting is taken to last when the text doesn't say (Zoom's
/// invitations don't).
pub const DEFAULT_LENGTH_MINUTES: i64 = 60;

/// At most this much of an email is read.
const MAX_TEXT: usize = 60_000;
/// A time without a label ("Time:", "When:") counts only this close to the join link.
const NEAR_LINK: usize = 1_000;

/// A meeting described in an email's text.
#[derive(Debug, Clone, PartialEq)]
pub struct TextMeeting {
    /// "Zoom", "Microsoft Teams", ...
    pub service:   &'static str,
    pub join_url:  String,
    /// The topic, when the text names one (Zoom's "Topic:").
    pub title:     Option<String>,
    /// When the text gives a time.
    pub start:     Option<DateTime<Utc>>,
    /// From a range or a length in the text, else [`DEFAULT_LENGTH_MINUTES`] after the start.
    pub end:       Option<DateTime<Utc>>,
    /// The IANA zone the time was written in (`None`: this computer's, or
    /// only a UTC offset was given).
    pub time_zone: Option<String>,
}

/// The meeting an email's text describes: needs a join link (Zoom, Teams,
/// Meet, Webex, ...).  `sent`: when the email was sent, for dates written
/// without a year.
pub fn find(text: &str, sent: DateTime<Utc>) -> Option<TextMeeting> {
    let text = &text[..floor_char(text, MAX_TEXT)];
    let join_url = meeting_link(text)?;
    let link_at = text.find(&join_url).unwrap_or(0);
    let lower = text.to_ascii_lowercase();
    let toks = tokens(text);
    // The email's own text first, then what it quotes or forwards.
    let quoted = quote_start(&lower);
    let own = 0..quoted;
    let mut meeting = TextMeeting {
        service: service(&join_url),
        join_url,
        title: topic(text, &lower, own.clone()),
        start: None,
        end: None,
        time_zone: None,
    };
    let found = match labelled(&toks, sent, own.clone()).or_else(|| unlabelled(&toks, sent, link_at, own)) {
        Some(found) => found,
        None => {
            let rest = quoted..text.len();
            meeting.title = meeting.title.or_else(|| topic(text, &lower, rest.clone()));
            let Some(found) = labelled(&toks, sent, rest.clone()).or_else(|| unlabelled(&toks, sent, link_at, rest)) else {
                return Some(meeting);
            };
            found
        }
    };
    let start = found.date.and_time(found.start);
    let end = match found.end {
        Some(t) => {
            let end = found.date.and_time(t);
            if end <= start { end + Duration::days(1) } else { end }
        }
        None => start + found.length.unwrap_or(Duration::minutes(DEFAULT_LENGTH_MINUTES)),
    };
    // The zone after the time, else a "Time zone:" line (Google's).
    let written = found.zone_at.map(|at| zone_at(&text[at..])).filter(|z| *z != WrittenZone::default());
    let zone = written
        .or_else(|| {
            ["time zone:", "timezone:"]
                .iter()
                .find_map(|label| lower.find(label).map(|i| i + label.len()))
                .map(|at| zone_at(&text[at..]))
        })
        .and_then(|z| z.resolve(start));
    meeting.time_zone = match &zone {
        Some(ZoneHit::Named(tz)) => Some(tz.name().to_string()),
        _ => None,
    };
    let zone = zone.unwrap_or(ZoneHit::Local);
    meeting.start = Some(zone.to_utc(start));
    meeting.end = Some(zone.to_utc(end));
    Some(meeting)
}

/// Where quoted or forwarded mail starts in the (lower-case) text: "On …
/// wrote:", "-----Original Message-----", a "From: … Sent:" header, a line
/// starting with ">".  The text's length when there's none.
fn quote_start(lower: &str) -> usize {
    let mut at = lower.len();
    for marker in ["-----original message-----", "---------- forwarded message", "begin forwarded message"] {
        if let Some(i) = lower.find(marker) {
            at = at.min(i);
        }
    }
    if let Some(i) = lower.find("wrote:") {
        // From its "On" (Gmail, Apple Mail), else the start of its line.
        let from = floor_char(lower, i.saturating_sub(300));
        let window = &lower[from..i];
        let on = window
            .match_indices("on ")
            .filter(|(j, _)| *j == 0 || window[..*j].ends_with([' ', '\n']))
            .map(|(j, _)| from + j)
            .last();
        at = at.min(on.unwrap_or_else(|| lower[..i].rfind('\n').map_or(0, |n| n + 1)));
    }
    if lower.starts_with('>') {
        return 0;
    }
    if let Some(i) = lower.find("\n>") {
        at = at.min(i + 1);
    }
    // Outlook's header over a reply: "From: … Sent: …" (or "Date:").
    for (i, _) in lower.match_indices("from:") {
        if i >= at {
            break;
        }
        let near = &lower[i..i + floor_char(&lower[i..], 400)];
        if near.contains("sent:") || near.contains("date:") {
            at = i;
            break;
        }
    }
    at
}

/// Whether an email forwards another (marked so in its text), rather than answering it.
pub fn forwards(text: &str) -> bool {
    let lower = text[..floor_char(text, MAX_TEXT)].to_ascii_lowercase();
    let rest = &lower[quote_start(&lower)..];
    rest.starts_with("---------- forwarded message") || rest.starts_with("begin forwarded message")
}

/// The email a reply quotes, without its header, and when it was sent (from
/// the header, in this computer's zone).  `None` when the header gives no date.
pub fn quoted(text: &str, sent: DateTime<Utc>) -> Option<(String, DateTime<Utc>)> {
    let text = &text[..floor_char(text, MAX_TEXT)];
    let lower = text.to_ascii_lowercase();
    let at = quote_start(&lower);
    let (text, lower) = (&text[at..], &lower[at..]);
    let near = &lower[..floor_char(lower, 1_000)];
    let wrote = near.find("wrote:").map(|i| i + "wrote:".len());
    let subject = near.find("subject:").map(|i| near[i..].find('\n').map_or(near.len(), |n| i + n));
    let end = wrote.into_iter().chain(subject).min()?;
    let toks = tokens(&text[..end]);
    let (found, _) = (0..toks.len()).find_map(|i| when_at(&toks, i, sent))?;
    let written = ZoneHit::Local.to_utc(found.date.and_time(found.start));
    // One level of ">" goes; what's still quoted then is an older email.
    let body: Vec<&str> = text[end..]
        .lines()
        .map(|l| l.strip_prefix('>').map_or(l, |l| l.strip_prefix(' ').unwrap_or(l)))
        .collect();
    Some((body.join("\n").trim().to_string(), written.min(sent)))
}

/// Whether a reply's quoted part has the email that starts like this (its preview).
pub fn quotes(text: &str, preview: &str) -> bool {
    let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let own = &preview[..quote_start(&preview.to_ascii_lowercase())];
    let start: String = plain(own).chars().take(40).collect();
    let text = &text[..floor_char(text, MAX_TEXT)];
    start.chars().count() >= 6 && plain(&text[quote_start(&text.to_ascii_lowercase())..]).contains(&start)
}

/// An email's text, as meetings are looked for in it: the HTML as text,
/// with the address of each join link written after it ("Join the meeting"
/// links to Zoom) so it's found where it was.
pub fn body_text(body: &MessageBody) -> String {
    match (&body.html, &body.text) {
        (Some(html), _) if !html.trim().is_empty() => html_to_plain(&with_link_targets(html)),
        (_, Some(text)) => text.clone(),
        _ => String::new(),
    }
}

/// `<a href="https://zoom.us/j/1">Join</a>` → `<a …>Join</a> https://zoom.us/j/1`, for join links.
fn with_link_targets(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut at = 0;
    while let Some(open) = lower[at..].find("<a ").map(|i| at + i) {
        let Some(tag_end) = lower[open..].find('>').map(|i| open + i) else { break };
        let Some(close) = lower[tag_end..].find("</a>").map(|i| tag_end + i + "</a>".len()) else { break };
        out.push_str(&html[at..close]);
        let tag = &html[open..tag_end];
        let href = tag.to_ascii_lowercase().find("href=").and_then(|i| {
            let value = tag[i + "href=".len()..].trim_start();
            let quote = value.chars().next().filter(|c| *c == '"' || *c == '\'')?;
            value[1..].split(quote).next()
        });
        if let Some(url) = href.map(|h| h.replace("&amp;", "&")).and_then(|h| meeting_link(&h)) {
            out.push(' ');
            out.push_str(&url.replace('&', "&amp;").replace('<', "&lt;"));
        }
        at = close;
    }
    out.push_str(&html[at..]);
    out
}

/// The service a join link is for.
pub fn service(url: &str) -> &'static str {
    let host = url
        .trim_start_matches("https://")
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let is = |h: &str| host == h || host.ends_with(&format!(".{h}"));
    if is("zoom.us") {
        "Zoom"
    } else if is("teams.microsoft.com") || is("teams.live.com") {
        "Microsoft Teams"
    } else if is("meet.google.com") {
        "Google Meet"
    } else if is("webex.com") {
        "Webex"
    } else if host.starts_with("meet.zoho.") || host.starts_with("meeting.zoho.") {
        "Zoho Meeting"
    } else if is("whereby.com") {
        "Whereby"
    } else if is("meet.jit.si") {
        "Jitsi Meet"
    } else if host.contains("goto") {
        "GoTo Meeting"
    } else {
        "Online meeting"
    }
}

/// The largest char boundary at or below `max`.
fn floor_char(text: &str, max: usize) -> usize {
    if text.len() <= max {
        return text.len();
    }
    (0..=max).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0)
}

// ── Topic ────────────────────────────────────────────────────────────────────

/// Zoom's "Topic: …" in `within` (byte offsets), up to the next label or
/// the end of the line.
fn topic(text: &str, lower: &str, within: std::ops::Range<usize>) -> Option<String> {
    let start = within.start + lower[within.clone()].find("topic:")? + "topic:".len();
    let rest = &lower[start..];
    const ENDS: &[&str] = &["time:", "when:", "join ", "join\n", "meeting id", "https://", "\n"];
    let len = ENDS.iter().filter_map(|e| rest.find(e)).min().unwrap_or(rest.len());
    let title = text[start..start + floor_char(&text[start..start + len], 200)]
        .trim()
        .trim_end_matches(['.', ',', ';', '-'])
        .trim();
    (!title.is_empty()).then(|| title.to_string())
}

// ── Tokens ───────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    /// Letters, lower-case.
    Word(String),
    /// Digits: the value (`u32::MAX` when too long) and how many there were.
    Num(u32, usize),
    Sym(char),
    /// A line break.
    Break,
}

#[derive(Debug, Clone)]
struct Token {
    tok:   Tok,
    /// Byte offset in the text.
    start: usize,
}

fn tokens(text: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        if c == '\n' {
            out.push(Token { tok: Tok::Break, start });
        } else if c.is_whitespace() {
            continue;
        } else if c.is_ascii_digit() || c.is_alphabetic() {
            let digits = c.is_ascii_digit();
            let mut s = String::from(c);
            while let Some(&(_, d)) = chars.peek() {
                let same = if digits { d.is_ascii_digit() } else { d.is_alphabetic() };
                if !same {
                    break;
                }
                s.push(d);
                chars.next();
            }
            let tok = if digits {
                Tok::Num(if s.len() <= 9 { s.parse().unwrap_or(u32::MAX) } else { u32::MAX }, s.len())
            } else {
                Tok::Word(s.to_lowercase())
            };
            out.push(Token { tok, start });
        } else {
            out.push(Token { tok: Tok::Sym(c), start });
        }
    }
    out
}

struct Parser<'a> {
    t: &'a [Token],
    i: usize,
}

impl Parser<'_> {
    fn tok(&self, ahead: usize) -> Option<&Tok> {
        self.t.get(self.i + ahead).map(|t| &t.tok)
    }

    fn word(&self) -> Option<&str> {
        match self.tok(0) {
            Some(Tok::Word(w)) => Some(w),
            _ => None,
        }
    }

    /// A number of `digits` digits (any count in the range) in `range`.
    fn num(&self, digits: std::ops::RangeInclusive<usize>, range: std::ops::RangeInclusive<u32>) -> Option<u32> {
        match self.tok(0) {
            Some(Tok::Num(n, d)) if digits.contains(d) && range.contains(n) => Some(*n),
            _ => None,
        }
    }

    fn eat_sym(&mut self, set: &[char]) -> bool {
        if matches!(self.tok(0), Some(Tok::Sym(c)) if set.contains(c)) {
            self.i += 1;
            return true;
        }
        false
    }

    fn eat_word(&mut self, set: &[&str]) -> bool {
        if self.word().is_some_and(|w| set.contains(&w)) {
            self.i += 1;
            return true;
        }
        false
    }

    /// Run `f`; where it fails, nothing is consumed.
    fn attempt<T>(&mut self, f: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        let save = self.i;
        let found = f(self);
        if found.is_none() {
            self.i = save;
        }
        found
    }
}

// ── Dates and times ──────────────────────────────────────────────────────────

fn month(w: &str) -> Option<u32> {
    const MONTHS: [&str; 12] = [
        "january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november",
        "december",
    ];
    if w == "sept" {
        return Some(9);
    }
    MONTHS
        .iter()
        .position(|m| *m == w || (w.len() == 3 && m.starts_with(w)))
        .map(|i| i as u32 + 1)
}

/// Days from Monday (0) to Sunday (6).
fn weekday(w: &str) -> Option<u32> {
    const DAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
    match w {
        "tues" => Some(1),
        "weds" => Some(2),
        "thur" | "thurs" => Some(3),
        _ => DAYS.iter().position(|d| *d == w || (w.len() == 3 && d.starts_with(w))).map(|i| i as u32),
    }
}

fn is_weekday(w: &str) -> bool {
    weekday(w).is_some()
}

const ORDINALS: &[&str] = &["st", "nd", "rd", "th"];

/// A date as written: the year may be missing.
#[derive(Debug, Clone, Copy, PartialEq)]
struct DateParts {
    year:  Option<i32>,
    month: u32,
    day:   u32,
}

impl DateParts {
    /// Without a year: the first such date from a month before `sent`.
    fn on_or_near(self, sent: NaiveDate) -> Option<NaiveDate> {
        match self.year {
            Some(year) => NaiveDate::from_ymd_opt(year, self.month, self.day),
            None => [sent.year() - 1, sent.year(), sent.year() + 1]
                .into_iter()
                .filter_map(|y| NaiveDate::from_ymd_opt(y, self.month, self.day))
                .find(|date| *date >= sent - Duration::days(30)),
        }
    }
}

fn year(p: &mut Parser) -> Option<i32> {
    let y = p.num(4..=4, 1970..=2200)?;
    p.i += 1;
    Some(y as i32)
}

/// `[Weekday,] Month day[, year]`, `[Weekday,] day Month [year]`, or `yyyy-mm-dd`.
fn date(p: &mut Parser) -> Option<DateParts> {
    p.attempt(|p| {
        if p.word().is_some_and(is_weekday) {
            p.i += 1;
            p.eat_sym(&[',', '.']);
        }
        if let Some(month) = p.word().and_then(month) {
            p.i += 1;
            p.eat_sym(&['.']);
            let day = p.num(1..=2, 1..=31)?;
            p.i += 1;
            p.eat_word(ORDINALS);
            p.eat_sym(&[',']);
            let year = p.attempt(year);
            return Some(DateParts { year, month, day });
        }
        if let Some(day) = p.num(1..=2, 1..=31) {
            p.i += 1;
            p.eat_word(ORDINALS);
            p.eat_sym(&['.']);
            let month = p.word().and_then(month)?;
            p.i += 1;
            p.eat_sym(&['.']);
            p.eat_sym(&[',']);
            let year = p.attempt(year);
            return Some(DateParts { year, month, day });
        }
        let year = year(p)?;
        p.eat_sym(&['-']).then_some(())?;
        let month = p.num(1..=2, 1..=12)?;
        p.i += 1;
        p.eat_sym(&['-']).then_some(())?;
        let day = p.num(1..=2, 1..=31)?;
        p.i += 1;
        p.eat_word(&["t"]);
        Some(DateParts { year: Some(year), month, day })
    })
}

/// A clock time as written: `pm` is `None` without AM / PM.
#[derive(Debug, Clone, Copy, PartialEq)]
struct TimeParts {
    hour:   u32,
    minute: u32,
    pm:     Option<bool>,
}

impl TimeParts {
    fn with(self, pm: Option<bool>) -> Option<NaiveTime> {
        let hour = match pm {
            Some(pm) => self.hour % 12 + if pm { 12 } else { 0 },
            None => self.hour,
        };
        NaiveTime::from_hms_opt(hour, self.minute, 0)
    }
}

fn am_pm(p: &mut Parser) -> Option<bool> {
    p.attempt(|p| {
        let pm = match p.word()? {
            "am" => false,
            "pm" => true,
            w @ ("a" | "p") => {
                let pm = w == "p";
                p.i += 1;
                p.eat_sym(&['.']).then_some(())?;
                (p.word()? == "m").then_some(())?;
                p.i += 1;
                p.eat_sym(&['.']);
                return Some(pm);
            }
            _ => return None,
        };
        p.i += 1;
        Some(pm)
    })
}

/// `9:30`, `09:30 AM`, `9am`, `9.30 p.m.`, `21:30:00`.  A bare number isn't a time.
fn time(p: &mut Parser) -> Option<TimeParts> {
    p.attempt(|p| {
        let hour = p.num(1..=2, 0..=23)?;
        p.i += 1;
        let mut minute = None;
        if p.eat_sym(&[':', '.']) {
            minute = Some(p.num(2..=2, 0..=59)?);
            p.i += 1;
            if p.eat_sym(&[':']) {
                p.num(2..=2, 0..=59)?;
                p.i += 1;
            }
        }
        let pm = am_pm(p);
        if minute.is_none() && pm.is_none() {
            return None;
        }
        if pm.is_some() && !(1..=12).contains(&hour) {
            return None;
        }
        Some(TimeParts { hour, minute: minute.unwrap_or(0), pm })
    })
}

/// `– 10:30 AM`, `to 11am`.
fn range_end(p: &mut Parser) -> Option<TimeParts> {
    p.attempt(|p| {
        if !(p.eat_sym(&['-', '–', '—', '~']) || p.eat_word(&["to", "until", "till"])) {
            return None;
        }
        time(p)
    })
}

/// Start and end times, with AM / PM given once ("9:30 – 10:00am") applied to both.
fn clock(start: TimeParts, end: Option<TimeParts>) -> Option<(NaiveTime, Option<NaiveTime>)> {
    let Some(end) = end else { return Some((start.with(start.pm)?, None)) };
    match (start.pm, end.pm) {
        (None, Some(pm)) => {
            let e = end.with(Some(pm))?;
            let s = start.with(Some(pm)).filter(|s| *s <= e).or_else(|| start.with(Some(!pm)))?;
            Some((s, Some(e)))
        }
        (Some(pm), None) => {
            let s = start.with(Some(pm))?;
            let e = end.with(Some(pm)).filter(|e| *e > s).or_else(|| end.with(Some(!pm)))?;
            Some((s, Some(e)))
        }
        _ => Some((start.with(start.pm)?, Some(end.with(end.pm)?))),
    }
}

/// `| 1 hour 30 minutes |`, `45 min` (Webex writes the length after the time).
fn length(p: &mut Parser) -> Option<Duration> {
    p.attempt(|p| {
        while p.eat_sym(&['|', ',', '(', ')']) {}
        let mut minutes = 0i64;
        let n = p.num(1..=3, 0..=999)? as i64;
        p.i += 1;
        let unit = p.word()?.to_string();
        p.i += 1;
        match unit.as_str() {
            "hour" | "hours" | "hr" | "hrs" | "h" => {
                minutes += n * 60;
                if let Some(m) = p.num(1..=2, 0..=59) {
                    if matches!(p.tok(1), Some(Tok::Word(w)) if w.starts_with("min")) {
                        minutes += m as i64;
                        p.i += 2;
                    }
                }
            }
            "minute" | "minutes" | "min" | "mins" => minutes += n,
            _ => return None,
        }
        (minutes > 0).then(|| Duration::minutes(minutes))
    })
}

/// A date and time found in the text.
#[derive(Debug, Clone, PartialEq)]
struct Found {
    date:    NaiveDate,
    start:   NaiveTime,
    end:     Option<NaiveTime>,
    length:  Option<Duration>,
    /// Where the zone would be written (just after the time and length).
    zone_at: Option<usize>,
}

/// A date with a time at token `i`: `Dec 8, 2026 09:30 AM`, `Monday,
/// December 8 · 9:30 – 10:00am`, `8 Dec 2026, 09:30`, `2026-12-08 14:00`.
fn when_at(toks: &[Token], i: usize, sent: DateTime<Utc>) -> Option<(Found, usize)> {
    let mut p = Parser { t: toks, i };
    let d = date(&mut p)?;
    // Between the date and the time.
    for _ in 0..3 {
        if !(p.eat_sym(&[',', '·', '•', '|', '@', '-', '–', '—', '/']) || p.eat_word(&["at", "from", "starting"])) {
            break;
        }
    }
    let start = time(&mut p)?;
    let end = range_end(&mut p);
    let (start, end) = clock(start, end)?;
    let length = length(&mut p);
    while p.eat_sym(&['|', ',']) {}
    let date = d.on_or_near(sent.date_naive())?;
    let zone_at = toks.get(p.i).filter(|t| t.tok != Tok::Break).map(|t| t.start);
    Some((Found { date, start, end, length, zone_at }, p.i))
}

/// A time after a label in `within` (byte offsets): `Time:`, `When:`,
/// `Date and time:`, `Start time:`.
fn labelled(toks: &[Token], sent: DateTime<Utc>, within: std::ops::Range<usize>) -> Option<Found> {
    const LABELS: &[&str] = &["time", "when", "starts", "start", "begins"];
    toks.windows(2).enumerate().find_map(|(k, pair)| {
        let label = within.contains(&pair[0].start)
            && matches!(&pair[0].tok, Tok::Word(w) if LABELS.contains(&w.as_str()));
        (label && pair[1].tok == Tok::Sym(':')).then_some(())?;
        when_at(toks, k + 2, sent).map(|(found, _)| found)
    })
}

/// The first date with a time in `within` near the join link, not in a
/// quoted email's header ("Sent:", "On … wrote:") and not long before the
/// email was sent.
fn unlabelled(toks: &[Token], sent: DateTime<Utc>, link_at: usize, within: std::ops::Range<usize>) -> Option<Found> {
    let earliest = sent.date_naive() - Duration::days(1);
    (0..toks.len()).find_map(|k| {
        let starts = match &toks[k].tok {
            Tok::Word(w) => is_weekday(w) || month(w).is_some(),
            Tok::Num(..) => true,
            _ => false,
        };
        if !starts || !within.contains(&toks[k].start) || toks[k].start.abs_diff(link_at) > NEAR_LINK {
            return None;
        }
        // In a quoted email's header: "Sent: Monday, December 7, …".
        let header = toks[k.saturating_sub(5)..k].windows(2).any(|pair| {
            pair[1].tok == Tok::Sym(':')
                && matches!(&pair[0].tok, Tok::Word(w) if matches!(w.as_str(), "sent" | "date" | "received"))
        });
        if header {
            return None;
        }
        let (found, next) = when_at(toks, k, sent)?;
        let quoted = toks[next..]
            .iter()
            .take(40)
            .take_while(|t| t.start < within.end)
            .any(|t| t.tok == Tok::Word("wrote".into()));
        (!quoted && found.date >= earliest).then_some(found)
    })
}

// ── Time zones ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
enum ZoneHit {
    Named(Tz),
    /// Seconds east of UTC.
    Offset(i32),
    Local,
}

/// A zone as written after a time: a name, an offset, or both.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct WrittenZone {
    name:   Option<Tz>,
    /// Seconds east of UTC.
    offset: Option<i32>,
}

impl WrittenZone {
    /// The zone for a time at `local`: the name, unless an offset written
    /// with it disagrees ("(UTC+12:00) Coordinated Universal Time+12").
    fn resolve(self, local: NaiveDateTime) -> Option<ZoneHit> {
        match (self.name, self.offset) {
            (Some(tz), Some(secs)) if !offset_fits(tz, local, secs) => Some(ZoneHit::Offset(secs)),
            (Some(tz), _) => Some(ZoneHit::Named(tz)),
            (None, Some(secs)) => Some(ZoneHit::Offset(secs)),
            (None, None) => None,
        }
    }
}

/// Whether a zone is `secs` east of UTC at `local`, or in its standard time
/// that year (Windows writes "(UTC-08:00) Pacific Time" all year).
fn offset_fits(tz: Tz, local: NaiveDateTime, secs: i32) -> bool {
    use chrono::{Offset, TimeZone};
    let year = local.year();
    let winter = NaiveDate::from_ymd_opt(year, 1, 15).map(|d| d.and_time(NaiveTime::MIN));
    let summer = NaiveDate::from_ymd_opt(year, 7, 15).map(|d| d.and_time(NaiveTime::MIN));
    [Some(local), winter, summer]
        .into_iter()
        .flatten()
        .any(|t| tz.offset_from_utc_datetime(&t).fix().local_minus_utc() == secs)
}

impl ZoneHit {
    fn to_utc(&self, local: NaiveDateTime) -> DateTime<Utc> {
        match self {
            Self::Named(tz) => Zone::Iana(*tz).to_utc(local),
            Self::Offset(secs) => local.and_utc() - Duration::seconds(*secs as i64),
            Self::Local => Zone::Local.to_utc(local),
        }
    }

    fn to_local(&self, t: DateTime<Utc>) -> NaiveDateTime {
        match self {
            Self::Named(tz) => Zone::Iana(*tz).to_local(t),
            Self::Offset(secs) => t.naive_utc() + Duration::seconds(*secs as i64),
            Self::Local => Zone::Local.to_local(t),
        }
    }
}

/// Zone names and abbreviations people and meeting services write (lower-case).
const ZONE_NAMES: &[(&str, &str)] = &[
    ("pacific time", "America/Los_Angeles"),
    ("pacific standard time", "America/Los_Angeles"),
    ("pacific daylight time", "America/Los_Angeles"),
    ("pacific", "America/Los_Angeles"),
    ("pt", "America/Los_Angeles"),
    ("pst", "America/Los_Angeles"),
    ("pdt", "America/Los_Angeles"),
    ("mountain time", "America/Denver"),
    ("mountain standard time", "America/Denver"),
    ("mountain daylight time", "America/Denver"),
    ("mountain", "America/Denver"),
    ("mt", "America/Denver"),
    ("mst", "America/Denver"),
    ("mdt", "America/Denver"),
    ("arizona", "America/Phoenix"),
    ("central time", "America/Chicago"),
    ("central standard time", "America/Chicago"),
    ("central daylight time", "America/Chicago"),
    ("central", "America/Chicago"),
    ("ct", "America/Chicago"),
    ("cst", "America/Chicago"),
    ("cdt", "America/Chicago"),
    ("eastern time", "America/New_York"),
    ("eastern standard time", "America/New_York"),
    ("eastern daylight time", "America/New_York"),
    ("eastern", "America/New_York"),
    ("et", "America/New_York"),
    ("est", "America/New_York"),
    ("edt", "America/New_York"),
    ("atlantic time", "America/Halifax"),
    ("atlantic standard time", "America/Halifax"),
    ("atlantic daylight time", "America/Halifax"),
    ("ast", "America/Halifax"),
    ("adt", "America/Halifax"),
    ("newfoundland", "America/St_Johns"),
    ("nst", "America/St_Johns"),
    ("ndt", "America/St_Johns"),
    ("alaska", "America/Anchorage"),
    ("akst", "America/Anchorage"),
    ("akdt", "America/Anchorage"),
    ("hawaii", "Pacific/Honolulu"),
    ("hst", "Pacific/Honolulu"),
    ("indiana", "America/Indiana/Indianapolis"),
    ("saskatchewan", "America/Regina"),
    ("utc", "UTC"),
    ("gmt", "UTC"),
    ("coordinated universal time", "UTC"),
    ("universal time", "UTC"),
    ("greenwich mean time", "UTC"),
    ("british summer time", "Europe/London"),
    ("bst", "Europe/London"),
    ("uk time", "Europe/London"),
    ("irish standard time", "Europe/Dublin"),
    ("western european time", "Europe/Lisbon"),
    ("western european summer time", "Europe/Lisbon"),
    ("wet", "Europe/Lisbon"),
    ("central european time", "Europe/Berlin"),
    ("central european summer time", "Europe/Berlin"),
    ("central european standard time", "Europe/Berlin"),
    ("cet", "Europe/Berlin"),
    ("cest", "Europe/Berlin"),
    ("eastern european time", "Europe/Athens"),
    ("eastern european summer time", "Europe/Athens"),
    ("eet", "Europe/Athens"),
    ("eest", "Europe/Athens"),
    ("moscow time", "Europe/Moscow"),
    ("msk", "Europe/Moscow"),
    ("india standard time", "Asia/Kolkata"),
    ("indian standard time", "Asia/Kolkata"),
    ("ist", "Asia/Kolkata"),
    ("china standard time", "Asia/Shanghai"),
    ("beijing time", "Asia/Shanghai"),
    ("hong kong time", "Asia/Hong_Kong"),
    ("hkt", "Asia/Hong_Kong"),
    ("singapore time", "Asia/Singapore"),
    ("singapore standard time", "Asia/Singapore"),
    ("sgt", "Asia/Singapore"),
    ("japan standard time", "Asia/Tokyo"),
    ("japan time", "Asia/Tokyo"),
    ("jst", "Asia/Tokyo"),
    ("korea standard time", "Asia/Seoul"),
    ("korean standard time", "Asia/Seoul"),
    ("kst", "Asia/Seoul"),
    ("gulf standard time", "Asia/Dubai"),
    ("gst", "Asia/Dubai"),
    ("pakistan standard time", "Asia/Karachi"),
    ("pkt", "Asia/Karachi"),
    ("philippine standard time", "Asia/Manila"),
    ("philippine time", "Asia/Manila"),
    ("pht", "Asia/Manila"),
    ("western indonesia time", "Asia/Jakarta"),
    ("wib", "Asia/Jakarta"),
    ("israel standard time", "Asia/Jerusalem"),
    ("israel daylight time", "Asia/Jerusalem"),
    ("idt", "Asia/Jerusalem"),
    ("australian eastern standard time", "Australia/Sydney"),
    ("australian eastern daylight time", "Australia/Sydney"),
    ("australian eastern time", "Australia/Sydney"),
    ("aest", "Australia/Sydney"),
    ("aedt", "Australia/Sydney"),
    ("aet", "Australia/Sydney"),
    ("australian central standard time", "Australia/Adelaide"),
    ("australian central daylight time", "Australia/Adelaide"),
    ("australian central time", "Australia/Adelaide"),
    ("acst", "Australia/Adelaide"),
    ("acdt", "Australia/Adelaide"),
    ("australian western standard time", "Australia/Perth"),
    ("australian western time", "Australia/Perth"),
    ("awst", "Australia/Perth"),
    ("new zealand standard time", "Pacific/Auckland"),
    ("new zealand daylight time", "Pacific/Auckland"),
    ("new zealand time", "Pacific/Auckland"),
    ("nzst", "Pacific/Auckland"),
    ("nzdt", "Pacific/Auckland"),
    ("west coast time", "America/Los_Angeles"),
    ("east coast time", "America/New_York"),
    ("brasilia time", "America/Sao_Paulo"),
    ("brt", "America/Sao_Paulo"),
    ("south africa standard time", "Africa/Johannesburg"),
    ("sast", "Africa/Johannesburg"),
    ("east africa time", "Africa/Nairobi"),
    ("west africa time", "Africa/Lagos"),
];

/// Cities the zone database has under another name, or not at all.
const MORE_CITIES: &[(&str, &str)] = &[
    ("mumbai", "Asia/Kolkata"),
    ("new_delhi", "Asia/Kolkata"),
    ("delhi", "Asia/Kolkata"),
    ("bangalore", "Asia/Kolkata"),
    ("bengaluru", "Asia/Kolkata"),
    ("chennai", "Asia/Kolkata"),
    ("hyderabad", "Asia/Kolkata"),
    ("beijing", "Asia/Shanghai"),
    ("shenzhen", "Asia/Shanghai"),
    ("osaka", "Asia/Tokyo"),
    ("kyoto", "Asia/Tokyo"),
    ("abu_dhabi", "Asia/Dubai"),
    ("washington", "America/New_York"),
    ("boston", "America/New_York"),
    ("atlanta", "America/New_York"),
    ("miami", "America/New_York"),
    ("dallas", "America/Chicago"),
    ("houston", "America/Chicago"),
    ("san_francisco", "America/Los_Angeles"),
    ("seattle", "America/Los_Angeles"),
    ("montreal", "America/Toronto"),
    ("ottawa", "America/Toronto"),
    ("munich", "Europe/Berlin"),
    ("frankfurt", "Europe/Berlin"),
    ("hamburg", "Europe/Berlin"),
    ("milan", "Europe/Rome"),
    ("barcelona", "Europe/Madrid"),
    ("geneva", "Europe/Zurich"),
    ("edinburgh", "Europe/London"),
    ("st_petersburg", "Europe/Moscow"),
    ("cape_town", "Africa/Johannesburg"),
    ("rio_de_janeiro", "America/Sao_Paulo"),
    ("wellington", "Pacific/Auckland"),
    // The country (Pacific/Samoa is American Samoa, a day behind).
    ("samoa", "Pacific/Apia"),
];

/// City → zone, from the zone database's names (`Europe/London` → `london`).
fn cities() -> &'static HashMap<String, Tz> {
    static CITIES: OnceLock<HashMap<String, Tz>> = OnceLock::new();
    CITIES.get_or_init(|| {
        const AREAS: &[&str] = &["Africa", "America", "Asia", "Atlantic", "Australia", "Europe", "Indian", "Pacific"];
        // Old names that are ordinary words ("Australia/West", "Indian/Christmas").
        const WORDS: &[&str] = &["west", "east", "north", "south", "easter", "wake", "midway", "jersey", "christmas", "virgin"];
        let mut map = HashMap::new();
        for tz in chrono_tz::TZ_VARIANTS {
            let name = tz.name();
            let Some((area, _)) = name.split_once('/') else { continue };
            let city = name.rsplit('/').next().unwrap_or_default().to_ascii_lowercase();
            if AREAS.contains(&area) && city.len() >= 4 && !WORDS.contains(&city.as_str()) {
                map.entry(city).or_insert(tz);
            }
        }
        for (city, zone) in MORE_CITIES {
            if let Ok(tz) = zone.parse() {
                map.insert(city.to_string(), tz);
            }
        }
        map
    })
}

/// Whether `s` starts with `word` as a whole word (ASCII, case already lowered).
fn starts_with_word(s: &str, word: &str) -> bool {
    s.starts_with(word) && !s[word.len()..].chars().next().is_some_and(|c| c.is_alphanumeric())
}

/// `UTC-08:00`, `GMT+1`, `UTC +05:30`: seconds east of UTC, and the bytes read.
fn offset(s: &str) -> Option<(i32, usize)> {
    let head = s.get(..3)?.to_ascii_lowercase();
    if head != "utc" && head != "gmt" {
        return None;
    }
    let rest = &s[3..];
    let trimmed = rest.trim_start();
    let sign_char = trimmed.chars().next()?;
    let sign = match sign_char {
        '+' => 1,
        '-' | '−' | '–' => -1,
        _ => return None,
    };
    let body = &trimmed[sign_char.len_utf8()..];
    let digits = body.chars().take_while(|c| c.is_ascii_digit()).count();
    let (hours, mut minutes): (i32, i32) = match digits {
        1 | 2 => (body[..digits].parse().ok()?, 0),
        3 | 4 => (body[..digits - 2].parse().ok()?, body[digits - 2..digits].parse().ok()?),
        _ => return None,
    };
    let mut used = digits;
    if digits <= 2 {
        if let Some(m) = body[digits..].strip_prefix([':', '.']) {
            let mm = m.chars().take_while(|c| c.is_ascii_digit()).count();
            if mm == 2 {
                minutes = m[..2].parse().ok()?;
                used += 3;
            }
        }
    }
    if hours > 14 || minutes > 59 {
        return None;
    }
    Some((sign * (hours * 3600 + minutes * 60), 3 + (rest.len() - trimmed.len()) + sign_char.len_utf8() + used))
}

/// The zone written at the start of `s`, as meeting services and people
/// write it: `Pacific Time (US and Canada)`, `(UTC-08:00) Pacific Time (US
/// & Canada)`, `(PST)`, `America/Los_Angeles`, `W. Europe Standard Time`,
/// `London`, `Mumbai, Kolkata, New Delhi`, an offset, or ISO's `Z` / `+01:00`.
fn zone_at(s: &str) -> WrittenZone {
    let t = s.trim_start();
    // Straight after an ISO time: `Z`, `+01:00`.
    if let Some(rest) = t.strip_prefix(['Z', 'z']) {
        if !rest.starts_with(|c: char| c.is_alphanumeric()) {
            return WrittenZone { name: Some(Tz::UTC), offset: None };
        }
    }
    if t.starts_with(['+', '-', '−']) && t[1..].starts_with(|c: char| c.is_ascii_digit()) {
        if let Some((secs, _)) = offset(&format!("UTC{t}")) {
            return WrittenZone { name: None, offset: Some(secs) };
        }
    }
    let s = s.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '(' | '[' | '|' | ',' | '-' | '–'));
    let s = &s[..floor_char(s, 120)];
    let s = &s[..s.find('\n').unwrap_or(s.len())];
    let (offset, s) = match offset(s) {
        Some((secs, used)) => (Some(secs), s[used..].trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ')' | ']'))),
        None => (None, s),
    };
    WrittenZone { name: named(s), offset }
}

/// Region words that name a zone alone ("9 AM Pacific") but start other
/// zones' names too ("Central Europe Standard Time", "Pacific SA").
const REGIONS: &[&str] = &["pacific", "mountain", "central", "eastern"];
/// Words after a region word that make it another zone's name.
const NOT_AFTER_REGION: &[&str] = &[
    "america", "europe", "european", "africa", "african", "asia", "asian", "australia", "australian", "brazil",
    "brazilian", "indonesia", "pacific", "sa", "mexico",
];

fn named(s: &str) -> Option<Tz> {
    let lower = s.to_ascii_lowercase();
    // Longest names first ("pacific standard time" before "pacific").
    let mut names: Vec<&(&str, &str)> = ZONE_NAMES.iter().collect();
    names.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
    let fits = |name: &str| {
        if !starts_with_word(&lower, name) {
            return false;
        }
        let next = lower[name.len()..].split_whitespace().next().unwrap_or_default();
        !(REGIONS.contains(&name) && NOT_AFTER_REGION.contains(&next.trim_matches(|c: char| !c.is_alphanumeric())))
    };
    if let Some((_, zone)) = names.iter().find(|(name, _)| fits(name)) {
        return zone.parse().ok();
    }
    // Windows names and IANA names: the longest run of words that is one.
    let segment = &s[..s.find(['(', ',', '|', ')', '[']).unwrap_or(s.len())];
    let words: Vec<&str> = segment.split_whitespace().take(6).collect();
    for n in (1..=words.len()).rev() {
        if let Some(tz) = tz::zone(&words[..n].join(" ")) {
            return Some(tz);
        }
    }
    // Cities, in a list ("Amsterdam, Berlin, Rome").
    for item in s.split(',').take(5) {
        let words: Vec<String> = item
            .split_whitespace()
            .map(|w| w.trim_matches(|c: char| !c.is_alphabetic()).to_lowercase())
            .take_while(|w| !w.is_empty())
            .take(4)
            .collect();
        for n in (1..=words.len()).rev() {
            if let Some(tz) = cities().get(&words[..n].join("_")) {
                return Some(*tz);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().to_utc()
    }

    const SENT: &str = "2026-12-08T05:22:00Z";

    fn found(text: &str) -> TextMeeting {
        find(text, at(SENT)).expect("a meeting")
    }

    #[test]
    fn a_zoom_invitation_on_one_line() {
        let text = "John Moreau is inviting you to a scheduled Zoom meeting. Topic: John Moreau's Zoom Meeting \
                    Time: Dec 8, 2026 09:30 AM Pacific Time (US and Canada) Join Zoom Meeting \
                    https://us05web.zoom.us/j/81009647265?pwd=RWueMyAyZbb4UDDFHpXXswWe8a2oeq.1 Meeting chat link \
                    https://us05web.zoom.us/launch/jc/81009647265 Meeting ID: 810 0964 7265 Passcode: EP2z6Z";
        let m = found(text);
        assert_eq!(m.service, "Zoom");
        assert_eq!(m.join_url, "https://us05web.zoom.us/j/81009647265?pwd=RWueMyAyZbb4UDDFHpXXswWe8a2oeq.1");
        assert_eq!(m.title.as_deref(), Some("John Moreau's Zoom Meeting"));
        assert_eq!(m.start, Some(at("2026-12-08T17:30:00Z")));
        assert_eq!(m.end, Some(at("2026-12-08T18:30:00Z")));
        assert_eq!(m.time_zone.as_deref(), Some("America/Los_Angeles"));
    }

    #[test]
    fn a_recurring_zoom_invitation_on_lines() {
        let text = "Topic: Weekly sync\nTime: Jan 5, 2027 02:00 PM London\n        Every week on Tue, until Mar 2, 2027\n\
                    Join Zoom Meeting\nhttps://zoom.us/j/123456789\n";
        let m = found(text);
        assert_eq!(m.title.as_deref(), Some("Weekly sync"));
        assert_eq!(m.start, Some(at("2027-01-05T14:00:00Z")));
        assert_eq!(m.time_zone.as_deref(), Some("Europe/London"));
        // A city in a list.
        let m = found("Time: Jun 1, 2027 09:00 AM Mumbai, Kolkata, New Delhi\nhttps://zoom.us/j/1");
        assert_eq!((m.start, m.time_zone.as_deref()), (Some(at("2027-06-01T03:30:00Z")), Some("Asia/Kolkata")));
    }

    #[test]
    fn webex_with_a_length_and_an_offset() {
        let text = "Weekly review\nMonday, December 14, 2026 9:30 AM | 1 hour 30 minutes | (UTC-08:00) Pacific Time (US & Canada)\n\
                    Join meeting: https://acme.webex.com/acme/j.php?MTID=m123\n";
        let m = found(text);
        assert_eq!(m.service, "Webex");
        assert_eq!(m.start, Some(at("2026-12-14T17:30:00Z")));
        assert_eq!(m.end, Some(at("2026-12-14T19:00:00Z")));
        // Only an offset.
        let m = found("Monday, December 14, 2026 9:30 AM | 45 minutes | (UTC+05:30)\nhttps://acme.webex.com/acme/j.php?MTID=m1");
        assert_eq!((m.start, m.end, m.time_zone), (Some(at("2026-12-14T04:00:00Z")), Some(at("2026-12-14T04:45:00Z")), None));
    }

    #[test]
    fn google_meet_details_without_a_year() {
        let text = "Design review\nTuesday, January 5 · 9:30 – 10:00am\nTime zone: America/New_York\n\
                    Google Meet joining info\nVideo call link: https://meet.google.com/abc-defg-hij\n";
        let m = found(text);
        assert_eq!(m.service, "Google Meet");
        assert_eq!(m.start, Some(at("2027-01-05T14:30:00Z")), "the next 5 January");
        assert_eq!(m.end, Some(at("2027-01-05T15:00:00Z")));
        assert_eq!(m.time_zone.as_deref(), Some("America/New_York"));
    }

    #[test]
    fn goto_ranges_and_abbreviations() {
        let m = found("Planning\nMon, Dec 14, 2026 11:30 - 1:00 PM (EST)\n\nPlease join my meeting.\nhttps://meet.goto.com/123456789");
        assert_eq!(m.service, "GoTo Meeting");
        assert_eq!(m.start, Some(at("2026-12-14T16:30:00Z")));
        assert_eq!(m.end, Some(at("2026-12-14T18:00:00Z")));
        let m = found("When: 14 December 2026, 15:00–16:15 CET\nhttps://teams.microsoft.com/l/meetup-join/19%3ameeting");
        assert_eq!((m.service, m.start, m.end), ("Microsoft Teams", Some(at("2026-12-14T14:00:00Z")), Some(at("2026-12-14T15:15:00Z"))));
        let m = found("Starts: 2026-12-20 18:00 UTC https://zoom.us/j/99");
        assert_eq!((m.start, m.time_zone.as_deref()), (Some(at("2026-12-20T18:00:00Z")), Some("UTC")));
    }

    #[test]
    fn quoted_headers_and_links_alone() {
        let m = found("Here's the link: https://zoom.us/j/555\n\nOn Mon, Dec 7, 2026 at 9:22 PM John <j@x.example> wrote:\n> Can we talk?");
        assert_eq!((m.start, m.title), (None, None));
        let m = found("Sent: Monday, December 7, 2026 9:22 PM\nSubject: link\nhttps://zoom.us/j/555");
        assert_eq!(m.start, None);
        assert!(find("Lunch on Dec 9, 2026 at 12:30 PM?", at(SENT)).is_none(), "no join link: not a meeting");
        // A Windows zone name.
        let m = found("Time: Dec 9, 2026 10:00 AM W. Europe Standard Time https://zoom.us/j/1");
        assert_eq!(m.time_zone.as_deref(), Some("Europe/Berlin"));
    }

    #[test]
    fn join_links_behind_text() {
        let body = MessageBody {
            html: Some("<p>Topic: Review</p><p>Time: Dec 9, 2026 10:00 AM Eastern Time</p>\
                        <p><a href=\"https://zoom.us/j/42?pwd=a&amp;b=c\">Join the meeting</a></p>".into()),
            text: None,
        };
        let text = body_text(&body);
        assert!(text.contains("Join the meeting https://zoom.us/j/42?pwd=a&b=c"), "{text}");
        let m = found(&text);
        assert_eq!((m.title.as_deref(), m.start), (Some("Review"), Some(at("2026-12-09T15:00:00Z"))));
    }

    #[test]
    fn offsets() {
        assert_eq!(offset("UTC-08:00) Pacific"), Some((-8 * 3600, 9)));
        assert_eq!(offset("GMT+1 "), Some((3600, 5)));
        assert_eq!(offset("UTC +0530"), Some((5 * 3600 + 1800, 9)));
        assert_eq!(offset("UTC"), None);
        assert_eq!(zone_at(" (PST) Join").name, Some(chrono_tz::America::Los_Angeles));
        assert_eq!(zone_at("Join Zoom Meeting https://zoom.us/j/1"), WrittenZone::default());
    }

    #[test]
    fn offsets_win_over_names_that_disagree() {
        let zone = |text: &str| {
            let m = found(&format!("Time: Jun 10, 2027 10:00 AM {text}\nhttps://zoom.us/j/1"));
            (m.start.unwrap(), m.time_zone)
        };
        assert_eq!(zone("(UTC+01:00) West Central Africa"), (at("2027-06-10T09:00:00Z"), None));
        assert_eq!(zone("(UTC+13:00) Samoa"), (at("2027-06-09T21:00:00Z"), Some("Pacific/Apia".into())));
        assert_eq!(zone("(UTC+12:00) Coordinated Universal Time+12"), (at("2027-06-09T22:00:00Z"), None));
        assert_eq!(zone("(UTC-06:00) Central America"), (at("2027-06-10T16:00:00Z"), None));
        assert_eq!(zone("Central Europe Standard Time"), (at("2027-06-10T08:00:00Z"), Some("Europe/Budapest".into())));
        // Windows writes the standard offset all year.
        assert_eq!(zone("(UTC-08:00) Pacific Time (US & Canada)"), (at("2027-06-10T17:00:00Z"), Some("America/Los_Angeles".into())));
        assert_eq!(zone("West Coast time"), (at("2027-06-10T17:00:00Z"), Some("America/Los_Angeles".into())));
        // ISO's own zone.
        let m = found("Starts: 2026-12-08T14:00:00Z https://zoom.us/j/1");
        assert_eq!(m.start, Some(at("2026-12-08T14:00:00Z")));
        let m = found("Starts: 2026-12-08T14:00:00+01:00 https://zoom.us/j/1");
        assert_eq!(m.start, Some(at("2026-12-08T13:00:00Z")));
    }

    #[test]
    fn the_emails_own_text_before_what_it_quotes() {
        let reply = "How about Thursday, December 10, 2026 at 3:00 PM PST? https://zoom.us/j/1\n\n\
                     On Mon, Dec 7, 2026 at 9:22 PM Kim <kim@x.example> wrote:\n> Topic: Sync\n\
                     > Time: Dec 8, 2026 09:30 AM Pacific Time https://zoom.us/j/1";
        let m = found(reply);
        assert_eq!((m.start, m.title), (Some(at("2026-12-10T23:00:00Z")), None));
        // Forwarded: found in what it forwards.
        let fwd = "FYI\n---------- Forwarded message ---------\nFrom: Kim\nDate: Mon, Dec 7, 2026 at 9:22 PM\n\
                   Topic: Sync\nTime: Dec 8, 2026 09:30 AM Pacific Time\nhttps://zoom.us/j/1";
        let m = found(fwd);
        assert_eq!((m.start, m.title.as_deref()), (Some(at("2026-12-08T17:30:00Z")), Some("Sync")));
    }

    #[test]
    fn dates_without_a_year_around_new_year() {
        let m = find("When: Wednesday, December 30 · 10:00am UTC https://zoom.us/j/1", at("2027-01-03T12:00:00Z")).unwrap();
        assert_eq!(m.start, Some(at("2026-12-30T10:00:00Z")));
    }
}
