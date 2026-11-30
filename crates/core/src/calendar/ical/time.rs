//! Dates, times, durations and time zones in iCalendar values.

use std::collections::HashMap;
use std::sync::Arc;

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, Offset, TimeZone, Utc, Weekday};
use chrono_tz::{OffsetComponents, OffsetName, Tz};

use super::{Component, Property};
use crate::calendar::tz;

const DATE: &str = "%Y%m%d";
const DATE_TIME: &str = "%Y%m%dT%H%M%S";

/// A DTSTART / DTEND / RECURRENCE-ID / EXDATE value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DateValue {
    Date(NaiveDate),
    /// No zone: the same wall-clock time wherever you are.
    Floating(NaiveDateTime),
    Utc(DateTime<Utc>),
    /// A wall-clock time in the `TZID` zone.
    Zoned(NaiveDateTime, String),
}

impl DateValue {
    /// The property's (first) value.
    pub fn parse(prop: &Property) -> Option<Self> {
        Self::parse_list(prop).into_iter().next()
    }

    /// Every value of a list property (EXDATE, RDATE).  Periods
    /// (`start/end`) give their start.
    pub fn parse_list(prop: &Property) -> Vec<Self> {
        let is_date = prop.param("VALUE").is_some_and(|v| v.eq_ignore_ascii_case("DATE"));
        let tzid = prop.param("TZID");
        prop.value
            .split(',')
            .filter_map(|v| parse_one(v.split('/').next().unwrap_or(v), tzid, is_date))
            .collect()
    }

    pub fn is_date(&self) -> bool {
        matches!(self, Self::Date(_))
    }

    /// The wall-clock time (a date: its midnight; UTC: in UTC).
    pub fn local(&self) -> NaiveDateTime {
        match self {
            Self::Date(d) => d.and_time(NaiveTime::MIN),
            Self::Floating(t) | Self::Zoned(t, _) => *t,
            Self::Utc(t) => t.naive_utc(),
        }
    }

    /// The same kind of value (date, UTC, zoned, floating) for another wall-clock time.
    pub fn with_local(&self, local: NaiveDateTime) -> Self {
        match self {
            Self::Date(_) => Self::Date(local.date()),
            Self::Floating(_) => Self::Floating(local),
            Self::Utc(_) => Self::Utc(local.and_utc()),
            Self::Zoned(_, z) => Self::Zoned(local, z.clone()),
        }
    }

    pub fn tzid(&self) -> Option<&str> {
        match self {
            Self::Zoned(_, z) => Some(z),
            _ => None,
        }
    }

    /// As text, without parameters (`20261201`, `20261201T090000Z`, ...).
    pub fn value_text(&self) -> String {
        match self {
            Self::Date(d) => d.format(DATE).to_string(),
            Self::Floating(t) | Self::Zoned(t, _) => t.format(DATE_TIME).to_string(),
            Self::Utc(t) => format!("{}Z", t.format(DATE_TIME)),
        }
    }

    pub fn to_property(&self, name: &str) -> Property {
        let prop = Property::new(name, self.value_text());
        match self {
            Self::Date(_) => prop.with_param("VALUE", "DATE"),
            Self::Zoned(_, z) => prop.with_param("TZID", z.clone()),
            _ => prop,
        }
    }
}

fn parse_one(v: &str, tzid: Option<&str>, is_date: bool) -> Option<DateValue> {
    let v = v.trim();
    if is_date || (v.len() == 8 && !v.contains('T')) {
        return NaiveDate::parse_from_str(&v[..v.len().min(8)], DATE).ok().map(DateValue::Date);
    }
    if let Some(utc) = v.strip_suffix(['Z', 'z']) {
        return NaiveDateTime::parse_from_str(utc, DATE_TIME).ok().map(|t| DateValue::Utc(t.and_utc()));
    }
    let local = NaiveDateTime::parse_from_str(v, DATE_TIME).ok()?;
    Some(match tzid {
        Some(z) if !z.trim().is_empty() => DateValue::Zoned(local, z.trim().to_string()),
        _ => DateValue::Floating(local),
    })
}

// ── Zones ────────────────────────────────────────────────────────────────────

/// A zone wall-clock times are in.
#[derive(Debug, Clone)]
pub enum Zone {
    Utc,
    /// Floating times: this computer's zone.
    Local,
    Iana(Tz),
    /// Defined only by the object's `VTIMEZONE` (a custom Outlook zone).
    Custom(Arc<CustomZone>),
}

impl Zone {
    /// A wall-clock time as an instant (the earlier one when the clocks go
    /// back; skipped times move forward).
    pub fn to_utc(&self, local: NaiveDateTime) -> DateTime<Utc> {
        match self {
            Self::Utc => local.and_utc(),
            Self::Local => resolve_local(&Local, local),
            Self::Iana(tz) => resolve_local(tz, local),
            Self::Custom(zone) => zone.to_utc(local),
        }
    }

    pub fn to_local(&self, t: DateTime<Utc>) -> NaiveDateTime {
        match self {
            Self::Utc => t.naive_utc(),
            Self::Local => t.with_timezone(&Local).naive_local(),
            Self::Iana(tz) => t.with_timezone(tz).naive_local(),
            Self::Custom(zone) => t.naive_utc() + Duration::seconds(zone.offset_at(t) as i64),
        }
    }

    /// The IANA name, when it has one.
    pub fn iana(&self) -> Option<String> {
        match self {
            Self::Iana(tz) => Some(tz.name().to_string()),
            Self::Utc => Some("UTC".into()),
            _ => None,
        }
    }
}

fn resolve_local<Z: TimeZone>(zone: &Z, local: NaiveDateTime) -> DateTime<Utc> {
    match zone.from_local_datetime(&local) {
        chrono::LocalResult::Single(t) | chrono::LocalResult::Ambiguous(t, _) => t.with_timezone(&Utc),
        chrono::LocalResult::None => zone
            .from_local_datetime(&(local + Duration::hours(1)))
            .earliest()
            .map_or_else(|| local.and_utc(), |t| t.with_timezone(&Utc)),
    }
}

/// The time zones an object's values refer to (its `VTIMEZONE`s, and IANA
/// or Windows names).
#[derive(Debug, Clone, Default)]
pub struct Zones {
    defined: HashMap<String, Zone>,
}

impl Zones {
    pub fn of(calendar: &Component) -> Self {
        let mut defined = HashMap::new();
        for vtz in calendar.children("VTIMEZONE") {
            let Some(id) = vtz.get("TZID").map(|p| p.value.trim().to_string()) else { continue };
            let zone = known_zone(&id)
                .or_else(|| vtz.get("X-LIC-LOCATION").and_then(|p| known_zone(p.value.trim())))
                .map(Zone::Iana)
                .or_else(|| CustomZone::from_vtimezone(vtz).map(|z| Zone::Custom(Arc::new(z))));
            if let Some(zone) = zone {
                defined.insert(id, zone);
            }
        }
        Self { defined }
    }

    /// The zone a `TZID` names (UTC when it can't be worked out).
    pub fn resolve(&self, tzid: &str) -> Zone {
        let tzid = tzid.trim();
        if let Some(zone) = self.defined.get(tzid) {
            return zone.clone();
        }
        match known_zone(tzid) {
            Some(tz) => Zone::Iana(tz),
            None => {
                tracing::debug!(tzid, "unknown time zone; using UTC");
                Zone::Utc
            }
        }
    }

    /// The zone a value's wall-clock time is in.
    pub fn zone_of(&self, value: &DateValue) -> Zone {
        match value {
            DateValue::Zoned(_, z) => self.resolve(z),
            DateValue::Floating(_) => Zone::Local,
            DateValue::Utc(_) | DateValue::Date(_) => Zone::Utc,
        }
    }

    /// The instant a value names.  Dates float: midnight UTC.
    pub fn instant(&self, value: &DateValue) -> DateTime<Utc> {
        match value {
            DateValue::Date(d) => d.and_time(NaiveTime::MIN).and_utc(),
            DateValue::Utc(t) => *t,
            DateValue::Floating(t) => Zone::Local.to_utc(*t),
            DateValue::Zoned(t, z) => self.resolve(z).to_utc(*t),
        }
    }
}

/// An IANA zone for a name: IANA, Windows, or a path ending in one
/// (`/mozilla.org/20050126_1/America/New_York`).
fn known_zone(name: &str) -> Option<Tz> {
    if let Some(tz) = tz::zone(name) {
        return Some(tz);
    }
    let parts: Vec<&str> = name.split('/').filter(|p| !p.is_empty()).collect();
    (2..=3)
        .rev()
        .filter(|n| parts.len() > *n)
        .find_map(|n| parts[parts.len() - n..].join("/").parse::<Tz>().ok())
}

/// A zone defined by a `VTIMEZONE`'s observances (standard / daylight onsets).
#[derive(Debug, Clone)]
pub struct CustomZone {
    observances: Vec<Observance>,
}

#[derive(Debug, Clone)]
struct Observance {
    /// First onset, wall-clock time before it (in `offset_from`).
    start:       NaiveDateTime,
    offset_from: i32,
    offset_to:   i32,
    rule:        Option<YearlyRule>,
    rdates:      Vec<NaiveDateTime>,
}

#[derive(Debug, Clone)]
struct YearlyRule {
    month: u32,
    day:   DaySpec,
    /// Last onset (UTC).
    until: Option<NaiveDateTime>,
}

#[derive(Debug, Clone)]
enum DaySpec {
    /// The nth (1–5, or -1 for the last) weekday of the month.
    Nth(i32, Weekday),
    /// The first weekday on or after a date (`BYMONTHDAY=8,...,14;BYDAY=SU`).
    OnOrAfter(u32, Weekday),
    Date(u32),
}

impl CustomZone {
    fn from_vtimezone(vtz: &Component) -> Option<Self> {
        let observances: Vec<Observance> = vtz
            .components
            .iter()
            .filter(|c| c.name == "STANDARD" || c.name == "DAYLIGHT")
            .filter_map(|c| {
                let start = c.get("DTSTART").and_then(DateValue::parse)?.local();
                let offset_to = parse_offset(&c.get("TZOFFSETTO")?.value)?;
                let offset_from = c.get("TZOFFSETFROM").and_then(|p| parse_offset(&p.value)).unwrap_or(offset_to);
                let rule = c.get("RRULE").and_then(|p| YearlyRule::parse(&p.value));
                let rdates = c.all("RDATE").flat_map(DateValue::parse_list).map(|v| v.local()).collect();
                Some(Observance { start, offset_from, offset_to, rule, rdates })
            })
            .collect();
        (!observances.is_empty()).then_some(Self { observances })
    }

    /// Seconds east of UTC at `t`.
    fn offset_at(&self, t: DateTime<Utc>) -> i32 {
        let t = t.naive_utc();
        let mut best: Option<(NaiveDateTime, i32)> = None;
        for o in &self.observances {
            if let Some(onset) = o.last_onset(t) {
                if best.is_none_or(|(b, _)| onset > b) {
                    best = Some((onset, o.offset_to));
                }
            }
        }
        match best {
            Some((_, offset)) => offset,
            // Before every onset: what the earliest one changes from.
            None => self.observances.iter().min_by_key(|o| o.start).map_or(0, |o| o.offset_from),
        }
    }

    fn to_utc(&self, local: NaiveDateTime) -> DateTime<Utc> {
        let guess = local.and_utc();
        let first = self.offset_at(guess);
        let second = self.offset_at(guess - Duration::seconds(first as i64));
        (local - Duration::seconds(second as i64)).and_utc()
    }
}

impl Observance {
    /// The latest onset at or before `t` (UTC), as UTC.
    fn last_onset(&self, t: NaiveDateTime) -> Option<NaiveDateTime> {
        let utc = |local: NaiveDateTime| local - Duration::seconds(self.offset_from as i64);
        let mut best = None;
        let mut consider = |onset: NaiveDateTime| {
            let at = utc(onset);
            if at <= t && best.is_none_or(|b| at > b) {
                best = Some(at);
            }
        };
        consider(self.start);
        for &d in &self.rdates {
            consider(d);
        }
        if let Some(rule) = &self.rule {
            for year in [t.year() - 1, t.year()] {
                if year < self.start.year() {
                    continue;
                }
                if let Some(onset) = rule.onset(year, self.start.time()) {
                    if onset >= self.start && rule.until.is_none_or(|u| utc(onset) <= u) {
                        consider(onset);
                    }
                }
            }
        }
        best
    }
}

impl YearlyRule {
    fn parse(rule: &str) -> Option<Self> {
        let parts: HashMap<String, String> = rule
            .split(';')
            .filter_map(|p| p.split_once('='))
            .map(|(k, v)| (k.trim().to_ascii_uppercase(), v.trim().to_ascii_uppercase()))
            .collect();
        if parts.get("FREQ").map(String::as_str) != Some("YEARLY") {
            return None;
        }
        let month = parts.get("BYMONTH")?.parse().ok()?;
        let until = parts
            .get("UNTIL")
            .and_then(|u| parse_one(u, None, false))
            .map(|v| v.local());
        let monthdays: Vec<u32> = parts
            .get("BYMONTHDAY")
            .map(|d| d.split(',').filter_map(|x| x.parse().ok()).collect())
            .unwrap_or_default();
        let day = match parts.get("BYDAY") {
            Some(byday) => {
                let (n, weekday) = parse_byday(byday.split(',').next()?)?;
                match (n, monthdays.iter().min()) {
                    (Some(n), _) => DaySpec::Nth(n, weekday),
                    (None, Some(&from)) => DaySpec::OnOrAfter(from, weekday),
                    (None, None) => DaySpec::Nth(1, weekday),
                }
            }
            None => DaySpec::Date(*monthdays.first()?),
        };
        Some(Self { month, day, until })
    }

    fn onset(&self, year: i32, time: NaiveTime) -> Option<NaiveDateTime> {
        let date = match self.day {
            DaySpec::Date(d) => NaiveDate::from_ymd_opt(year, self.month, d)?,
            DaySpec::OnOrAfter(from, weekday) => {
                let first = NaiveDate::from_ymd_opt(year, self.month, from)?;
                let ahead = (weekday.num_days_from_monday() + 7 - first.weekday().num_days_from_monday()) % 7;
                first + Duration::days(ahead as i64)
            }
            DaySpec::Nth(n, weekday) => nth_weekday(year, self.month, n, weekday)?,
        };
        Some(date.and_time(time))
    }
}

/// `2SU` → (Some(2), Sunday); `SU` → (None, Sunday).
pub(crate) fn parse_byday(s: &str) -> Option<(Option<i32>, Weekday)> {
    let s = s.trim();
    if s.len() < 2 {
        return None;
    }
    let (n, day) = s.split_at(s.len() - 2);
    let weekday = match day.to_ascii_uppercase().as_str() {
        "MO" => Weekday::Mon,
        "TU" => Weekday::Tue,
        "WE" => Weekday::Wed,
        "TH" => Weekday::Thu,
        "FR" => Weekday::Fri,
        "SA" => Weekday::Sat,
        "SU" => Weekday::Sun,
        _ => return None,
    };
    let n = match n.trim_start_matches('+') {
        "" => None,
        n => Some(n.parse().ok()?),
    };
    Some((n, weekday))
}

/// The nth weekday of a month (n = -1: the last).
pub(crate) fn nth_weekday(year: i32, month: u32, n: i32, weekday: Weekday) -> Option<NaiveDate> {
    if n > 0 {
        let first = NaiveDate::from_ymd_opt(year, month, 1)?;
        let ahead = (weekday.num_days_from_monday() + 7 - first.weekday().num_days_from_monday()) % 7;
        let date = first + Duration::days(ahead as i64 + 7 * (n as i64 - 1));
        (date.month() == month).then_some(date)
    } else {
        let next_month = if month == 12 { NaiveDate::from_ymd_opt(year + 1, 1, 1)? } else { NaiveDate::from_ymd_opt(year, month + 1, 1)? };
        let last = next_month - Duration::days(1);
        let back = (last.weekday().num_days_from_monday() + 7 - weekday.num_days_from_monday()) % 7;
        let date = last - Duration::days(back as i64 + 7 * (-n as i64 - 1));
        (date.month() == month).then_some(date)
    }
}

/// `+0100`, `-0530`, `+013045` → seconds east of UTC.
fn parse_offset(s: &str) -> Option<i32> {
    let s = s.trim();
    let (sign, digits) = match s.as_bytes().first()? {
        b'-' => (-1, &s[1..]),
        b'+' => (1, &s[1..]),
        _ => (1, s),
    };
    if digits.len() < 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let h: i32 = digits[0..2].parse().ok()?;
    let m: i32 = digits[2..4].parse().ok()?;
    let sec: i32 = if digits.len() >= 6 { digits[4..6].parse().ok()? } else { 0 };
    Some(sign * (h * 3600 + m * 60 + sec))
}

fn format_offset(seconds: i32) -> String {
    let sign = if seconds < 0 { '-' } else { '+' };
    let s = seconds.abs();
    if s % 60 != 0 {
        format!("{sign}{:02}{:02}{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{sign}{:02}{:02}", s / 3600, (s % 3600) / 60)
    }
}

/// A `VTIMEZONE` for an IANA zone, with yearly rules from its changes in
/// `year` (or a single fixed offset).
pub fn vtimezone(tz: Tz, year: i32) -> Component {
    let mut vtz = Component::new("VTIMEZONE");
    vtz.push(Property::new("TZID", tz.name()));
    let transitions = transitions(tz, year);
    if transitions.is_empty() {
        let at = NaiveDate::from_ymd_opt(year, 1, 1).unwrap_or_default().and_time(NaiveTime::MIN).and_utc();
        let offset = tz.offset_from_utc_datetime(&at.naive_utc());
        let seconds = offset.fix().local_minus_utc();
        let mut std = Component::new("STANDARD");
        std.push(Property::new("DTSTART", "19700101T000000"));
        std.push(Property::new("TZOFFSETFROM", format_offset(seconds)));
        std.push(Property::new("TZOFFSETTO", format_offset(seconds)));
        if let Some(name) = offset.abbreviation() {
            std.push(Property::new("TZNAME", name));
        }
        vtz.components.push(std);
        return vtz;
    }
    for (at, from, to) in transitions {
        let after = tz.offset_from_utc_datetime(&at.naive_utc());
        let daylight = after.dst_offset().num_seconds() != 0;
        let local = at.naive_utc() + Duration::seconds(from as i64);
        let date = local.date();
        let days_in_month = days_in_month(date.year(), date.month());
        let n = if date.day() + 7 > days_in_month { -1 } else { ((date.day() - 1) / 7 + 1) as i32 };
        let weekday = date.weekday();
        let first = nth_weekday(1970, date.month(), n, weekday).unwrap_or(date);
        let mut obs = Component::new(if daylight { "DAYLIGHT" } else { "STANDARD" });
        obs.push(Property::new("DTSTART", first.and_time(local.time()).format(DATE_TIME).to_string()));
        obs.push(Property::new("TZOFFSETFROM", format_offset(from)));
        obs.push(Property::new("TZOFFSETTO", format_offset(to)));
        obs.push(Property::new(
            "RRULE",
            format!("FREQ=YEARLY;BYMONTH={};BYDAY={}{}", date.month(), n, weekday_code(weekday)),
        ));
        if let Some(name) = after.abbreviation() {
            obs.push(Property::new("TZNAME", name));
        }
        vtz.components.push(obs);
    }
    vtz
}

/// The zone's offset changes in a year: (instant, offset before, offset after).
fn transitions(tz: Tz, year: i32) -> Vec<(DateTime<Utc>, i32, i32)> {
    let offset = |t: DateTime<Utc>| tz.offset_from_utc_datetime(&t.naive_utc()).fix().local_minus_utc();
    let Some(start) = NaiveDate::from_ymd_opt(year, 1, 1) else { return Vec::new() };
    let mut out = Vec::new();
    let mut day = start.and_time(NaiveTime::MIN).and_utc();
    let mut current = offset(day);
    while day.year() == year {
        let next = day + Duration::days(1);
        let next_offset = offset(next);
        if next_offset != current {
            // Find it to the quarter hour.
            let mut t = day;
            while t < next {
                let step = t + Duration::minutes(15);
                if offset(step) != current {
                    out.push((step, current, offset(step)));
                    break;
                }
                t = step;
            }
            current = next_offset;
        }
        day = next;
    }
    out
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let next = if month == 12 { NaiveDate::from_ymd_opt(year + 1, 1, 1) } else { NaiveDate::from_ymd_opt(year, month + 1, 1) };
    next.map_or(31, |n| (n - Duration::days(1)).day())
}

pub(crate) fn weekday_code(day: Weekday) -> &'static str {
    match day {
        Weekday::Mon => "MO",
        Weekday::Tue => "TU",
        Weekday::Wed => "WE",
        Weekday::Thu => "TH",
        Weekday::Fri => "FR",
        Weekday::Sat => "SA",
        Weekday::Sun => "SU",
    }
}

// ── Durations ────────────────────────────────────────────────────────────────

/// `-PT15M`, `P1D`, `P1W`, `PT1H30M` → a duration.
pub fn parse_duration(s: &str) -> Option<Duration> {
    let s = s.trim().to_ascii_uppercase();
    let (sign, rest) = match s.as_bytes().first()? {
        b'-' => (-1, &s[1..]),
        b'+' => (1, &s[1..]),
        _ => (1, &s[..]),
    };
    let rest = rest.strip_prefix('P')?;
    let mut total = 0i64;
    let mut number = String::new();
    let mut in_time = false;
    for c in rest.chars() {
        match c {
            'T' => in_time = true,
            '0'..='9' => number.push(c),
            unit => {
                let n: i64 = number.parse().ok()?;
                number.clear();
                total += n * match (unit, in_time) {
                    ('W', false) => 7 * 86_400,
                    ('D', false) => 86_400,
                    ('H', true) => 3_600,
                    ('M', true) => 60,
                    ('S', true) => 1,
                    _ => return None,
                };
            }
        }
    }
    number.is_empty().then(|| Duration::seconds(sign * total))
}

pub fn format_duration(d: Duration) -> String {
    let mut s = d.num_seconds();
    let sign = if s < 0 { "-" } else { "" };
    s = s.abs();
    if s == 0 {
        return "PT0S".into();
    }
    let (days, rem) = (s / 86_400, s % 86_400);
    let mut out = format!("{sign}P");
    if days > 0 {
        out.push_str(&format!("{days}D"));
    }
    if rem > 0 {
        out.push('T');
        let (h, m, sec) = (rem / 3600, (rem % 3600) / 60, rem % 60);
        if h > 0 {
            out.push_str(&format!("{h}H"));
        }
        if m > 0 {
            out.push_str(&format!("{m}M"));
        }
        if sec > 0 {
            out.push_str(&format!("{sec}S"));
        }
    }
    out
}

/// `DTSTAMP`-style UTC text for now.
pub fn utc_stamp(t: DateTime<Utc>) -> String {
    format!("{}Z", t.format(DATE_TIME))
}
