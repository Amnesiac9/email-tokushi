//! A time someone suggests for a meeting, in ordinary words: "How about 1pm
//! today?", "Are you free Thursday at 2:30?", "Let's talk tomorrow, 10-11am".
//! English only.  It takes a time, and words around it that propose or
//! arrange something; a deadline ("by 5pm today") or a refusal isn't one.

use super::*;

/// How long a suggested meeting is taken to last when the text doesn't say.
const LENGTH_MINUTES: i64 = 30;
/// A longer range is when someone is free, not how long the meeting is.
const LONGEST_MINUTES: i64 = 4 * 60;
/// Lines at least this long may be one sentence wrapped (plain text).
const WRAPPED: usize = 55;

/// When someone suggests to meet.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub start:     DateTime<Utc>,
    pub end:       DateTime<Utc>,
    /// The IANA zone the time was written in (`None`: as in [`TextMeeting`]).
    pub time_zone: Option<String>,
}

/// The first time an email's own text (not what it quotes) suggests, after
/// `sent`.  Days ("tomorrow", "Friday") count from when it was sent, in the
/// zone written with the time, else this computer's.
pub fn suggest(text: &str, sent: DateTime<Utc>) -> Option<Suggestion> {
    suggest_in(text, sent, &ZoneHit::Local, None)
}

/// The time a reply is about, given the one proposed in the email it
/// answers: one the reply names itself (on the day already proposed, when it
/// names none), else the one proposed, if the reply agrees to it (`true`).
pub fn suggest_in_reply(text: &str, sent: DateTime<Utc>, proposed: &Suggestion) -> Option<(Suggestion, bool)> {
    reply_in(text, sent, proposed, &ZoneHit::Local)
}

fn reply_in(text: &str, sent: DateTime<Utc>, proposed: &Suggestion, here: &ZoneHit) -> Option<(Suggestion, bool)> {
    // A reply speaks in the zone the time was proposed in.
    let zone = proposed.time_zone.as_deref().and_then(|n| n.parse().ok()).map_or(here.clone(), ZoneHit::Named);
    if let Some(own) = suggest_in(text, sent, &zone, Some(proposed)) {
        return Some((own, false));
    }
    agrees(text, sent, proposed, &zone).then(|| (proposed.clone(), true))
}

/// Whether a reply may only make sense with the email it answers: it names
/// a time, or says yes to something.
pub fn leans_on_previous(text: &str) -> bool {
    let text = own_text(text);
    let toks = tokens(text);
    let all = sentences(text, &toks);
    all.iter().any(|s| !times(s).is_empty()) || all.iter().enumerate().any(|(k, s)| says_yes(s, k)) || text.contains(THUMBS)
}

/// What the email itself says, without what it quotes.
fn own_text(text: &str) -> &str {
    let text = &text[..floor_char(text, MAX_TEXT)];
    &text[..quote_start(&text.to_ascii_lowercase())]
}

/// `about`: the time proposed in the email this one answers.
fn suggest_in(text: &str, sent: DateTime<Utc>, here: &ZoneHit, about: Option<&Suggestion>) -> Option<Suggestion> {
    let text = own_text(text);
    let lower = text.to_ascii_lowercase();
    // Newsletters and offers name times too.
    if ["unsubscribe", "view in browser", "view this email in", "view it in your browser"].iter().any(|w| lower.contains(w)) {
        return None;
    }
    let toks = tokens(text);
    let all = sentences(text, &toks);
    all.iter().enumerate().find_map(|(k, s)| {
        let before = k.checked_sub(1).map(|b| all[b].as_slice());
        times(s).iter().find_map(|t| proposal(text, s, before, t, sent, here, about))
    })
}

// ── Sentences ────────────────────────────────────────────────────────────────

/// The text's sentences, without line breaks.
fn sentences(text: &str, toks: &[Token]) -> Vec<Vec<Token>> {
    let mut all = Vec::new();
    let mut sentence: Vec<Token> = Vec::new();
    let mut line = 0;
    for (i, t) in toks.iter().enumerate() {
        let ends = match &t.tok {
            Tok::Break => {
                let wrapped = t.start - line >= WRAPPED && toks.get(i + 1).is_some_and(|n| n.tok != Tok::Break);
                line = t.start + 1;
                !wrapped
            }
            Tok::Sym('?' | '!' | '…') => true,
            Tok::Sym('.') => {
                let spaced = text[t.start + 1..].chars().next().is_none_or(char::is_whitespace);
                // "3 p.m. tomorrow", "Dec. 28", "Fri. at 3".
                let short = matches!(sentence.last().map(|t| &t.tok), Some(Tok::Word(w))
                    if w == "m" || (w.len() <= 5 && w != "may" && w != "march" && w != "april" && w != "june" && w != "july"
                        && (month(w).is_some() || is_weekday(w))));
                spaced && !short
            }
            _ => false,
        };
        if t.tok != Tok::Break {
            sentence.push(t.clone());
        }
        if ends && !sentence.is_empty() {
            all.push(std::mem::take(&mut sentence));
        }
    }
    if !sentence.is_empty() {
        all.push(sentence);
    }
    all
}

fn word_at(s: &[Token], i: usize) -> &str {
    match s.get(i).map(|t| &t.tok) {
        Some(Tok::Word(w)) => w,
        _ => "",
    }
}

fn sym_at(s: &[Token], i: usize) -> Option<char> {
    match s.get(i).map(|t| &t.tok) {
        Some(Tok::Sym(c)) => Some(*c),
        _ => None,
    }
}

/// Its words, spaced (" how s 3 pm "), to look for phrases in.
fn words(s: &[Token]) -> String {
    let mut out = String::from(" ");
    for t in s {
        match &t.tok {
            Tok::Word(w) => out.push_str(w),
            Tok::Num(n, _) => out.push_str(&n.to_string()),
            _ => continue,
        }
        out.push(' ');
    }
    out
}

fn has(words: &str, phrases: &[&str]) -> bool {
    phrases.iter().any(|p| words.contains(&format!(" {p} ")))
}

// ── Days ─────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq)]
enum Day {
    Date(DateParts),
    /// Days after the one the email was sent.
    After(i64),
    /// From Monday (0); `next`: in the week after.
    Weekday { day: u32, next: bool },
    /// "the 28th".
    OfMonth(u32),
    /// Gone by ("yesterday", "last Friday"), or written so that it can't be told (4/5).
    Unclear,
}

impl Day {
    fn date(self, sent: NaiveDate) -> Option<NaiveDate> {
        match self {
            Self::Date(d) => d.on_or_near(sent),
            Self::After(days) => Some(sent + Duration::days(days)),
            Self::Weekday { day, next } => {
                let today = sent.weekday().num_days_from_monday();
                let ahead = if next { 7 + day - today } else { (day + 6 - today) % 7 + 1 };
                Some(sent + Duration::days(ahead as i64))
            }
            Self::OfMonth(n) => (0..62).map(|d| sent + Duration::days(d)).find(|d| d.day() == n),
            Self::Unclear => None,
        }
    }
}

/// A day named in a sentence, at tokens `from..to`.
#[derive(Debug, Clone, Copy)]
struct DayRef {
    from: usize,
    to:   usize,
    day:  Day,
}

fn day_at(s: &[Token], i: usize) -> Option<DayRef> {
    let found = |to: usize, day: Day| Some(DayRef { from: i, to, day });
    let mut p = Parser { t: s, i };
    if let Some(d) = date(&mut p) {
        return found(p.i, Day::Date(d));
    }
    // 12/28, 28/12/2026: only where the order is plain.
    if let (Some(Tok::Num(a, 1..=2)), Some('/'), Some(Tok::Num(b, 1..=2))) = (p.tok(0), sym_at(s, i + 1), p.tok(2)) {
        let (month, day) = match (*a, *b) {
            (a, b) if a > 12 => (b, a),
            (a, b) if b > 12 || a == b => (a, b),
            _ => (0, 0),
        };
        let year = match (sym_at(s, i + 3), p.tok(4)) {
            (Some('/'), Some(Tok::Num(y, 4))) => Some(*y as i32),
            (Some('/'), Some(Tok::Num(y, 2))) => Some(2000 + *y as i32),
            _ => None,
        };
        let to = i + if year.is_some() { 5 } else { 3 };
        let known = (1..=12).contains(&month) && (1..=31).contains(&day);
        return found(to, if known { Day::Date(DateParts { year, month, day }) } else { Day::Unclear });
    }
    let nth = |i: usize| match s.get(i).map(|t| &t.tok) {
        Some(Tok::Num(n @ 1..=31, 1..=2)) if ORDINALS.contains(&word_at(s, i + 1)) => Some(*n),
        _ => None,
    };
    match word_at(s, i) {
        "today" | "tonight" => found(i + 1, Day::After(0)),
        "this" if matches!(word_at(s, i + 1), "morning" | "afternoon" | "evening") => found(i + 2, Day::After(0)),
        "tomorrow" | "tomorow" | "tommorow" | "tommorrow" | "tmrw" | "tmr" => found(i + 1, Day::After(1)),
        "day" if word_at(s, i + 1) == "after" && word_at(s, i + 2) == "tomorrow" => found(i + 3, Day::After(2)),
        "yesterday" => found(i + 1, Day::Unclear),
        "the" => nth(i + 1).and_then(|n| found(i + 3, Day::OfMonth(n))),
        w => {
            let day = weekday(w)?;
            let before = i.checked_sub(1).map_or("", |b| word_at(s, b));
            if matches!(before, "last" | "past" | "every" | "each") {
                return found(i + 1, Day::Unclear);
            }
            // "Friday the 28th", "Friday 28th", "Friday next week".
            let the = i + 1 + usize::from(word_at(s, i + 1) == "the");
            if let Some(n) = nth(the) {
                return found(the + 2, Day::OfMonth(n));
            }
            let next_week = word_at(s, i + 1) == "next" && word_at(s, i + 2) == "week";
            found(i + if next_week { 3 } else { 1 }, Day::Weekday { day, next: next_week || before == "next" })
        }
    }
}

fn days(s: &[Token]) -> Vec<DayRef> {
    let mut all = Vec::new();
    let mut i = 0;
    while i < s.len() {
        match day_at(s, i) {
            Some(d) => {
                i = d.to;
                all.push(d);
            }
            None => i += 1,
        }
    }
    all
}

// ── Times ────────────────────────────────────────────────────────────────────

/// A time in a sentence, at tokens `from..to`.
#[derive(Debug, Clone, Copy)]
struct TimeRef {
    from:  usize,
    to:    usize,
    start: TimeParts,
    end:   Option<TimeParts>,
    /// Written as on a 24-hour clock ("09:30").
    whole: bool,
}

/// The times in a sentence that could be when something starts: not "by
/// 5pm", "after 3", "until noon".  A bare hour counts after a word such as
/// "at" ("at 3"), or in a range that ends in AM / PM ("1-2pm").
fn times(s: &[Token]) -> Vec<TimeRef> {
    let mut all = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let Some(t) = time_at(s, i) else {
            i += 1;
            continue;
        };
        let before = |n: usize| i.checked_sub(n).map_or("", |b| word_at(s, b));
        // "by 5pm", "by at least 5pm".
        const LIMITS: &[&str] = &["by", "before", "after", "until", "till", "til", "since", "than", "past"];
        let limit = LIMITS.contains(&before(1)) || (matches!(before(1), "about" | "around" | "say") && LIMITS.contains(&before(2)));
        if !limit {
            all.push(t);
        }
        i = t.to;
    }
    all
}

fn time_at(s: &[Token], i: usize) -> Option<TimeRef> {
    // Part of a price, a date, a version, ...
    if i > 0 && matches!(sym_at(s, i - 1), Some('$' | '€' | '£' | '#' | '/' | ':' | '.' | '+')) {
        return None;
    }
    let before = i.checked_sub(1).map_or("", |b| word_at(s, b));
    let lead = matches!(before, "at" | "from" | "around" | "about" | "say" | "between" | "maybe") || (i > 0 && sym_at(s, i - 1) == Some('@'));
    if matches!(word_at(s, i), "noon" | "midday") {
        let noon = TimeParts { hour: 12, minute: 0, pm: Some(true) };
        return Some(TimeRef { from: i, to: i + 1, start: noon, end: None, whole: false });
    }
    let whole = matches!(s.get(i).map(|t| &t.tok), Some(Tok::Num(0..=9, 2)));
    let mut p = Parser { t: s, i };
    if let Some(start) = time(&mut p) {
        // "2.10" is a time only after "at".
        if start.pm.is_none() && sym_at(s, i + 1) == Some('.') && !lead {
            return None;
        }
        let end = second(&mut p).map(|(end, range)| (end, range && before != "between"));
        return Some(TimeRef { from: i, to: p.i, start, end: end.filter(|e| e.1).map(|e| e.0), whole });
    }
    let hour = p.num(1..=2, 1..=12)?;
    p.i += 1;
    let start = TimeParts { hour, minute: 0, pm: None };
    if let Some((end, range)) = second(&mut p) {
        if lead || end.pm.is_some() {
            // "10 or 11am": either is in the morning.
            let start = if range { start } else { TimeParts { pm: end.pm, ..start } };
            return Some(TimeRef { from: i, to: p.i, start, end: (range && before != "between").then_some(end), whole });
        }
        return None;
    }
    if word_at(s, p.i) == "o" && word_at(s, p.i + 2) == "clock" {
        p.i += 3;
    } else if !lead || !ends_hour(s, p.i) {
        return None;
    }
    Some(TimeRef { from: i, to: p.i, start, end: None, whole })
}

/// What follows a time as its end ("- 3pm", "to 3"; `true`), or as another
/// choice ("or 3pm"; `false`).
fn second(p: &mut Parser) -> Option<(TimeParts, bool)> {
    p.attempt(|p| {
        let range = p.eat_sym(&['-', '–', '—', '~']) || p.eat_word(&["to", "until", "till", "and"]);
        if !range && !p.eat_word(&["or"]) {
            return None;
        }
        if let Some(t) = time(p) {
            return Some((t, range));
        }
        let hour = p.num(1..=2, 1..=12)?;
        p.i += 1;
        ends_hour(p.t, p.i).then_some((TimeParts { hour, minute: 0, pm: None }, range))
    })
}

/// Whether a bare number before token `i` can be an hour ("at 3 on Friday",
/// not "at 3 places").
fn ends_hour(s: &[Token], i: usize) -> bool {
    const AFTER: &[&str] = &[
        "today", "tonight", "tomorrow", "tomorow", "tommorow", "tommorrow", "tmrw", "tmr", "on", "this", "next", "in", "work", "works", "suit",
        "suits", "for", "if", "ok", "okay", "good", "instead", "your", "my", "our", "sharp", "or", "and", "then", "to", "with", "the", "so", "but",
    ];
    match s.get(i).map(|t| &t.tok) {
        None | Some(Tok::Break) => true,
        Some(Tok::Sym(c)) => !matches!(c, '%' | '/' | '$' | '€' | '£' | ':' | '-' | '–' | '+' | '\'' | '’' | '&' | '#'),
        Some(Tok::Num(..)) => false,
        Some(Tok::Word(w)) => AFTER.contains(&w.as_str()) || is_weekday(w) || ZONE_NAMES.iter().any(|(name, _)| name == w),
    }
}

/// AM or PM where it isn't written: the part of the day named, else the
/// working day ("at 3" is in the afternoon, "at 10" in the morning).
/// `None`: a 24-hour time.
fn half(t: TimeParts, whole: bool, named: Option<bool>) -> Option<bool> {
    match (t.pm, t.hour) {
        (Some(pm), _) => Some(pm),
        (None, 0 | 13..) => None,
        (None, _) if whole => None,
        (None, 12) => Some(true),
        (None, hour) => Some(named.unwrap_or(hour < 7)),
    }
}

/// "for an hour", "a 15 minute chat"; not "in an hour".
fn length_in(s: &[Token]) -> Option<Duration> {
    const APART: &[&str] = &["in", "within", "every", "last", "another", "than"];
    let is_hour = |w: &str| matches!(w, "hour" | "hours" | "hr" | "hrs");
    (0..s.len()).find_map(|i| {
        let before = i.checked_sub(1).map_or("", |b| word_at(s, b));
        if APART.contains(&before) || word_at(s, i.wrapping_sub(2)) == "in" {
            return None;
        }
        let dash = usize::from(sym_at(s, i + 1) == Some('-'));
        let minutes = match (&s[i].tok, word_at(s, i + 1 + dash)) {
            (Tok::Num(n, _), unit) if is_hour(unit) => n.checked_mul(60)?,
            (Tok::Num(n, _), "minute" | "minutes" | "min" | "mins") => *n,
            (Tok::Word(w), "hour") if w == "half" => 30,
            (Tok::Word(w), "an") if w == "half" && word_at(s, i + 2) == "hour" => 30,
            (Tok::Word(w), unit) if (w == "an" || w == "one") && is_hour(unit) => 60,
            _ => return None,
        } as i64;
        (5..=2 * LONGEST_MINUTES).contains(&minutes).then(|| Duration::minutes(minutes))
    })
}

// ── Suggestions ──────────────────────────────────────────────────────────────

fn proposal(
    text: &str, s: &[Token], before: Option<&[Token]>, t: &TimeRef, sent: DateTime<Utc>, here: &ZoneHit, about: Option<&Suggestion>,
) -> Option<Suggestion> {
    let near = days(s);
    let gap = |d: &DayRef| if d.from >= t.to { d.from - t.to } else { t.from.saturating_sub(d.to) };
    let day = near.iter().min_by_key(|d| gap(d));
    if !arranges(s, t, day.is_some()) {
        // "Are you free tomorrow? 1pm?"
        let short = s.len() <= t.to - t.from + 3;
        let follows = short && before.is_some_and(|b| proposes(&words(b)));
        if !follows && !(about.is_some() && (short || counters(s, t))) {
            return None;
        }
    }
    // "I have a 2pm": another meeting.
    let lead = words(&s[..t.from]);
    if refused(s, t) || [" i have a ", " i have my ", " i ve got a ", " my "].iter().any(|w| lead.ends_with(w)) {
        return None;
    }
    // Without a day: the one named just before ("Are you free Friday? How
    // about 1pm?"), else the one proposed (if it's still to come), else today.
    let named = day.copied().or_else(|| days(before?).last().copied());
    let zone = written_zone(text, s, t, day).unwrap_or_default();
    let guess = zone.resolve(sent.naive_utc()).unwrap_or(here.clone());
    let today = guess.to_local(sent).date();
    let date = match named {
        Some(d) => d.day.date(today)?,
        None => about.map(|a| guess.to_local(a.start).date()).filter(|d| *d > today).unwrap_or(today),
    };

    let all = words(s);
    let part = if has(&all, &["morning"]) {
        Some(false)
    } else if has(&all, &["afternoon", "evening", "tonight"]) {
        Some(true)
    } else {
        None
    };
    // An end's AM / PM goes for both ("1-2pm").
    let from_end = t.end.is_some_and(|e| e.pm.is_some());
    let pm = if from_end { t.start.pm } else { half(t.start, t.whole, part) };
    let (from, to) = clock(TimeParts { pm, ..t.start }, t.end)?;
    let start = date.and_time(from);
    let zone = zone.resolve(start).unwrap_or(guess);
    let length = to
        .map(|to| to - from)
        .filter(|l| *l > Duration::zero() && *l <= Duration::minutes(LONGEST_MINUTES))
        .or_else(|| length_in(s))
        .unwrap_or(Duration::minutes(LENGTH_MINUTES));
    let time_zone = match &zone {
        ZoneHit::Named(tz) => Some(tz.name().to_string()),
        _ => None,
    };
    let start = zone.to_utc(start);
    (start > sent && start < sent + Duration::days(366)).then(|| Suggestion { start, end: start + length, time_zone })
}

/// The zone written straight after the time, or after the day that follows it ("1pm today ET").
fn written_zone(text: &str, s: &[Token], t: &TimeRef, day: Option<&DayRef>) -> Option<WrittenZone> {
    let at = |i: usize| {
        let word = matches!(s.get(i)?.tok, Tok::Word(_) | Tok::Sym('('));
        word.then(|| zone_at(&text[s[i].start..])).filter(|z| *z != WrittenZone::default())
    };
    at(t.to).or_else(|| day.filter(|d| d.from == t.to).and_then(|d| at(d.to)))
}

/// Words that propose or agree on a time, wherever it is in the sentence.
fn proposes(words: &str) -> bool {
    const PHRASES: &[&str] = &[
        "how about", "what about", "how s", "how is", "how does", "let s", "shall we", "why don t we", "meet", "catch up", "get together",
        "hop on", "jump on", "see you", "talk to you", "speak to you", "propose", "suggest", "schedule", "pencil", "you re free",
        "you are free", "you free", "you available", "you around", "you re available", "you are available", "i m free", "i am free",
        "i m available", "i am available", "we re free", "we are free", "we re available", "we are available", "work for", "works for",
        "good for you", "suit you", "suits you",
    ];
    has(words, PHRASES)
}

/// Whether the sentence is about meeting at `t`.
fn arranges(s: &[Token], t: &TimeRef, day: bool) -> bool {
    let all = words(s);
    if proposes(&all) {
        return true;
    }
    let after = words(&s[t.to..]);
    // "Does 3pm tomorrow work?", "1pm today works", "Is 3 ok?"
    if has(&after, &["work", "works", "suit", "suits"]) {
        return true;
    }
    let asks = s.last().is_some_and(|t| t.tok == Tok::Sym('?'));
    if asks && has(&after, &["ok", "okay", "good", "fine", "alright", "possible", "convenient"]) {
        return true;
    }
    // "Quick call tomorrow at 3?", "Lunch on Friday at noon".
    const OCCASIONS: &[&str] = &[
        "meeting", "call", "chat", "sync", "talk", "discuss", "connect", "coffee", "lunch", "dinner", "breakfast", "drinks", "interview",
        "appointment", "demo", "standup", "catchup",
    ];
    (day || asks) && has(&all, OCCASIONS) && !has(&all, &["call us", "call now", "i have", "i ve got"])
}

/// Whether the part of the sentence with the time turns it down ("1pm
/// today won't work, how about 3pm?": only 1pm).
fn refused(s: &[Token], t: &TimeRef) -> bool {
    let splits = |t: &Token| match &t.tok {
        Tok::Sym(c) => matches!(c, ',' | ';' | '—' | '–'),
        Tok::Word(w) => w == "but",
        _ => false,
    };
    let from = s[..t.from].iter().rposition(splits).map_or(0, |i| i + 1);
    let to = s[t.to..].iter().position(splits).map_or(s.len(), |i| t.to + i);
    let mut clause = words(&s[from..to]);
    for fine in [" why don t ", " don t you ", " aren t you ", " can t wait ", " not sure ", " if not "] {
        clause = clause.replace(fine, " ");
    }
    clause.contains("n t ")
        || has(&clause, &[
            "not", "cannot", "cant", "dont", "wont", "doesnt", "didnt", "isnt", "unable", "never", "cancelled", "canceled", "unavailable",
            "busy", "instead of", "no longer", "moved from", "was", "were",
        ])
}

// ── Replies ──────────────────────────────────────────────────────────────────

const THUMBS: [char; 3] = ['👍', '👌', '✅'];

/// Whether a sentence in a reply names `t` as the time to meet, where on its
/// own it wouldn't be clear ("Could we do 4pm?", "Sure, 3pm is good").
fn counters(s: &[Token], t: &TimeRef) -> bool {
    let all = words(s);
    if has(&all, &["i have", "i ve got", "i ve", "my"]) {
        return false;
    }
    has(&all, &[
        "can we do", "could we do", "can you do", "could you do", "can do", "could do", "make it", "move it", "push it", "instead", "rather",
        "prefer", "better",
    ]) || has(&words(&s[t.to..]), &["good", "great", "fine", "perfect", "ok", "okay", "best", "ideal"])
        || says_yes(s, 0)
}

/// Whether a reply's own text agrees to the time proposed.
fn agrees(text: &str, sent: DateTime<Utc>, proposed: &Suggestion, zone: &ZoneHit) -> bool {
    let text = own_text(text);
    let toks = tokens(text);
    let all = sentences(text, &toks);
    if all.iter().any(|s| turns_down(s)) {
        return false;
    }
    let (today, date) = (zone.to_local(sent).date(), zone.to_local(proposed.start).date());
    // "Sure, see you Friday" is only about a time on Friday.
    let same_day = |d: &DayRef| match d.day {
        Day::Weekday { day, next: false } => day == date.weekday().num_days_from_monday(),
        day => day.date(today).is_none_or(|d| d == date),
    };
    text.contains(THUMBS) || all.iter().enumerate().any(|(k, s)| says_yes(s, k) && days(s).iter().all(same_day))
}

/// Whether the reply's `k`th sentence says yes ("That works for me",
/// "Sure, see you then").
fn says_yes(s: &[Token], k: usize) -> bool {
    const YES: &[&str] = &[
        "works for", "work for me", "work for us", "that works", "this works", "time works", "works great", "works well", "works perfectly",
        "works fine", "that ll work", "that will work", "that would work", "that s fine", "that is fine", "that s good", "that s great",
        "that s perfect", "that is perfect", "that would be great", "that would be perfect", "good for me", "good for us", "good with me",
        "great for me", "perfect for me", "fine for me", "fine with me", "fine by me", "ok for me", "ok with me", "okay for me",
        "okay with me", "suits me", "suits us", "sounds good", "sounds great", "sounds perfect", "sounds fine", "sounds lovely",
        "sounds like a plan", "looks good", "i m free", "i am free", "we re free", "we are free", "i m available", "i am available",
        "we re available", "we are available", "i can make it", "i can make that", "we can make it", "i can do that", "i ll be there",
        "we ll be there", "i will be there", "count me in", "i m in", "it s a date", "let s do it", "let s do that", "see you then",
        "see you there", "see you at", "see you today", "see you tomorrow", "see you on", "talk then", "talk to you then", "speak then",
        "speak to you then", "chat then", "looking forward to it", "send an invite", "send the invite", "send me an invite",
    ];
    // Yes by itself, or at the start of what's said.
    const OPENERS: &[&str] = &["sure", "yes", "yep", "yeah", "yup", "absolutely", "definitely", "certainly", "agreed", "confirmed", "sgtm"];
    // Only by themselves ("Great, thanks", not "Great work on the deck").
    const PRAISE: &[&str] = &["ok", "okay", "perfect", "great", "cool", "awesome", "lovely", "wonderful", "excellent", "deal", "works", "fine"];
    const FILLERS: &[&str] = &["thanks", "thank", "you", "so", "much", "then", "good", "with", "me", "by", "for", "of", "course", "will", "do", "no", "problem"];
    let mut all = words(s);
    for fine in [" not a problem ", " no problem ", " can t wait ", " don t worry ", " why don t ", " shouldn t be a problem ", " won t be late "] {
        all = all.replace(fine, " sure ");
    }
    if all.contains("n t ") || has(&all, &["not", "cannot", "cant", "never"]) {
        return false;
    }
    if has(&all, YES) {
        return true;
    }
    // "Hi Kim, sure": each part between commas.
    k < 3
        && s.split(|t| matches!(t.tok, Tok::Sym(',' | ';' | '-' | '–' | '—'))).any(|part| {
            let part = words(part);
            let mut said = part.split_whitespace();
            let Some(first) = said.next() else { return false };
            OPENERS.contains(&first)
                || part.starts_with(" of course ")
                || part.starts_with(" will do ")
                || part.starts_with(" no problem ")
                || (PRAISE.contains(&first) && said.all(|w| FILLERS.contains(&w) || PRAISE.contains(&w) || OPENERS.contains(&w)))
        })
}

/// Whether a sentence in a reply turns the time down, or puts off answering.
fn turns_down(s: &[Token]) -> bool {
    let all = words(s).replace(" talk later ", " ").replace(" see you later ", " ");
    let no = all.starts_with(" no ") && !["problem", "worries", "issue", "issues", "objection", "objections"].contains(&word_at(s, 1));
    // "Sure, any time after 4".
    let after = (1..s.len()).any(|i| word_at(s, i - 1) == "after" && time_at(s, i).is_some());
    no || after
        || ["n t work", "n t make", "n t do ", "n t free", "n t available", "n t be able"].iter().any(|w| all.contains(w))
        || has(&all, &[
            "not work", "not free", "not available", "not able", "cannot make", "cannot do", "cant make", "cant do", "unavailable", "busy",
            "unfortunately", "instead", "rather", "prefer", "reschedule", "postpone", "cancel", "rain check", "another time", "another day",
            "different time", "different day", "other time", "other day", "earlier", "later", "too early", "too late", "the second",
            "the latter", "what time", "which time", "which day", "let me check", "let me see", "i ll check", "i will check", "i need to check",
            "get back to you", "check my calendar", "not sure", "unless", "depends", "maybe", "out of office", "out of the office",
        ])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Wednesday, 9:00 in Los Angeles.
    const SENT: &str = "2026-12-23T17:00:00Z";
    const HERE: ZoneHit = ZoneHit::Named(chrono_tz::America::Los_Angeles);

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().to_utc()
    }

    /// "12-23 13:00-13:30", in Los Angeles.
    fn when(text: &str) -> Option<String> {
        let s = suggest_in(text, at(SENT), &HERE, None)?;
        let (start, end) = (HERE.to_local(s.start), HERE.to_local(s.end));
        Some(format!("{}-{}", start.format("%m-%d %H:%M"), end.format("%H:%M")))
    }

    #[track_caller]
    fn is(text: &str, expected: &str) {
        assert_eq!(when(text).as_deref(), Some(expected), "{text}");
    }

    #[track_caller]
    fn none(text: &str) {
        assert_eq!(when(text), None, "{text}");
    }

    #[test]
    fn a_time_and_a_day() {
        is("How about 1pm today", "12-23 13:00-13:30");
        is("Hi Sam,\n\nHow about 1pm today?\n\nThanks,\nKim", "12-23 13:00-13:30");
        is("how about today at 1?", "12-23 13:00-13:30");
        is("Are you free tomorrow at 2:30?", "12-24 14:30-15:00");
        is("Can we meet Thursday at 10 to go over the plan?", "12-24 10:00-10:30");
        is("Let's do 10am on Friday.", "12-25 10:00-10:30");
        is("Let’s catch up on Monday around 4 p.m. if that suits", "12-28 16:00-16:30");
        is("Does 3 p.m. tomorrow work for you?", "12-24 15:00-15:30");
        is("Is 11am tomorrow ok?", "12-24 11:00-11:30");
        is("Lunch on Friday at noon?", "12-25 12:00-12:30");
        is("3 o'clock tomorrow works for me", "12-24 15:00-15:30");
        is("Dinner tonight at 7?", "12-23 19:00-19:30");
        is("How about 9 tomorrow morning?", "12-24 09:00-09:30");
        is("See you tomorrow at 14:00", "12-24 14:00-14:30");
        is("How about 09:30 tomorrow?", "12-24 09:30-10:00");
    }

    #[test]
    fn days_counted_from_when_it_was_sent() {
        is("How about Wednesday at 3pm?", "12-30 15:00-15:30");
        is("How about next Friday at 3pm?", "01-01 15:00-15:30");
        is("How about next Monday at 3pm?", "12-28 15:00-15:30");
        is("Could we meet Tuesday next week at 3pm?", "12-29 15:00-15:30");
        is("How about the day after tomorrow at 3pm?", "12-25 15:00-15:30");
        is("How about Jan. 5 at 3pm?", "01-05 15:00-15:30");
        is("Shall we say Monday the 4th at 3pm?", "01-04 15:00-15:30");
        is("Does 12/28 at 3pm work?", "12-28 15:00-15:30");
        none("Does 1/5 at 3pm work?");
        none("We met last Friday at 3pm");
    }

    #[test]
    fn no_day_is_the_one_before_or_today() {
        is("How about 1pm?", "12-23 13:00-13:30");
        none("How about 8am?");
        is("Are you free tomorrow? How about 1pm?", "12-24 13:00-13:30");
        is("Are you free on Friday? 1pm?", "12-25 13:00-13:30");
    }

    #[test]
    fn ranges_and_lengths() {
        is("How about 1-2pm tomorrow?", "12-24 13:00-14:00");
        is("Let's talk tomorrow, 11:30am to 1pm", "12-24 11:30-13:00");
        is("How about tomorrow from 10 to 11?", "12-24 10:00-11:00");
        is("Can we chat tomorrow at 3 for an hour?", "12-24 15:00-16:00");
        is("Do you have time for a quick 15-minute call tomorrow at 3pm?", "12-24 15:00-15:15");
        // When someone is free, or a choice: the first time.
        is("I'm free tomorrow 9am-5pm", "12-24 09:00-09:30");
        is("Are you free between 1 and 3pm tomorrow?", "12-24 13:00-13:30");
        is("How about 10 or 11am tomorrow?", "12-24 10:00-10:30");
    }

    #[test]
    fn zones() {
        is("How about 1pm ET today?", "12-23 10:00-10:30");
        is("How about 1pm today ET?", "12-23 10:00-10:30");
        let s = suggest_in("How about 1pm (EST) tomorrow?", at(SENT), &HERE, None).unwrap();
        assert_eq!((s.start, s.time_zone.as_deref()), (at("2026-12-24T18:00:00Z"), Some("America/New_York")));
        // Already tomorrow there.
        let s = suggest_in("How about 10am JST tomorrow?", at(SENT), &HERE, None).unwrap();
        assert_eq!(s.start, at("2026-12-25T01:00:00Z"));
    }

    #[test]
    fn refusals_and_other_times() {
        is("1pm today won't work, how about 3pm?", "12-23 15:00-15:30");
        is("Tomorrow doesn't work for me. How about Friday at 2pm?", "12-25 14:00-14:30");
        is("Why don't we meet at 3 tomorrow?", "12-24 15:00-15:30");
        none("I can't meet at 1pm today");
        none("I'm not free at 1pm today.");
        none("Can you send the report by 5pm today?");
        none("Let's finish this before 5pm today");
        none("The store closes at 5pm today");
        none("Your package arrives today at 3pm");
        none("I sent the file at 3pm yesterday");
        none("Let's meet at 3 places tomorrow");
        none("How about we order 12 tomorrow?");
        none("How about $3 today?");
        none("Let's ship version 2.10 today");
        none("Let's meet tomorrow");
        none("Meet the team today at 3pm!\nUnsubscribe");
    }

    #[test]
    fn only_the_emails_own_text() {
        none("Sounds good!\n\nOn Wed, Dec 23, 2026 at 8:00 AM Kim <kim@x.example> wrote:\n> How about 1pm today?");
        is("How about 3pm instead?\n\nOn Wed, Dec 23, 2026 at 8:00 AM Kim <kim@x.example> wrote:\n> How about 1pm today?", "12-23 15:00-15:30");
        // Wrapped plain text.
        is("Thanks for sending the drafts over so quickly. I read them, how\nabout 1pm tomorrow?", "12-24 13:00-13:30");
        // No panics on other scripts.
        none("明日の午後1時はどうですか？ é…’");
    }

    /// A reply sent an hour after "How about 3pm tomorrow?" (or `previous`).
    fn reply_to(previous: &str, text: &str) -> Option<(String, bool)> {
        let (s, agreed) = reply_in(text, at("2026-12-23T18:00:00Z"), &suggest_in(previous, at(SENT), &HERE, None)?, &HERE)?;
        Some((HERE.to_local(s.start).format("%m-%d %H:%M").to_string(), agreed))
    }

    #[test]
    fn a_reply_that_agrees() {
        for text in [
            "That works for me", "that works for me!", "Works for me.", "Sure", "Sure!", "Yes", "Yep, see you then", "Hi Kim, sure", "Hi Kim,\n\nSounds good!\n\nSam",
            "Ok", "Ok, thanks", "Great, thank you!", "Perfect", "See you tomorrow!", "Yes, Thursday is good", "No problem", "👍",
            "Sorry for the slow reply. I'm free then.", "Can't wait, see you then!", "That works for me. I can't open the attachment though.",
            "Sounds good!\n\nOn Wed, Dec 23, 2026 at 9:00 AM Kim <kim@x.example> wrote:\n> How about 3pm tomorrow?",
        ] {
            assert_eq!(reply_to("How about 3pm tomorrow?", text), Some(("12-24 15:00".into(), true)), "{text}");
            assert!(leans_on_previous(text), "{text}");
        }
    }

    #[test]
    fn a_reply_that_does_not() {
        for text in [
            "No", "That doesn't work for me", "I can't make it, sorry", "Sorry, I'm busy", "Let me check and get back to you", "Sure, but could we do it later?",
            "Sure, any time after 4pm", "Sure, Friday", "Yes, but another day please", "Great work on the deck", "Thanks!", "Who is this?", "Sure, what time?",
            "Unfortunately not. Yes to the rest.", "Thanks, received.",
        ] {
            assert_eq!(reply_to("How about 3pm tomorrow?", text), None, "{text}");
        }
        // Yes to something else.
        assert_eq!(reply_to("Could you send me the deck?", "Sure"), None);
    }

    #[test]
    fn a_replys_own_time_comes_first() {
        for (text, expected) in [
            ("How about 4pm instead?", "12-24 16:00"),
            ("Could we do 4pm?", "12-24 16:00"),
            ("4pm?", "12-24 16:00"),
            ("Sure, 4pm is better", "12-24 16:00"),
            ("I can't do 3pm, how about 4:30?", "12-24 16:30"),
            ("That doesn't work for me. Can we do Friday at 2?", "12-25 14:00"),
            ("That works, or how about 10am on Monday?", "12-28 10:00"),
            ("Yes, 3pm is good", "12-24 15:00"),
            ("How about 2pm today?", "12-23 14:00"),
        ] {
            assert_eq!(reply_to("How about 3pm tomorrow?", text), Some((expected.into(), false)), "{text}");
        }
        // A meeting they have is no proposal.
        assert_eq!(reply_to("How about 3pm tomorrow?", "Works for me, I have a 2pm so I may be late"), Some(("12-24 15:00".into(), true)));
        // In the zone of the time proposed.
        assert_eq!(reply_to("How about 3pm ET tomorrow?", "4pm instead?"), Some(("12-24 13:00".into(), false)));
        // The day proposed has gone by: today.
        let proposed = suggest_in("How about 3pm tomorrow?", at(SENT), &HERE, None).unwrap();
        let late = reply_in("How about 4pm instead?", at("2026-12-28T18:00:00Z"), &proposed, &HERE).unwrap();
        assert_eq!(late.0.start, at("2026-12-29T00:00:00Z"));
    }
}
