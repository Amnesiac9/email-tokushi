//! `RRULE`s as Tokushi's [`Recurrence`] (the patterns its editor offers) and back.

use std::collections::HashMap;

use chrono::{Datelike, NaiveDate, NaiveTime, Weekday};

use super::time::{parse_byday, weekday_code, DateValue, Zones};
use crate::calendar::{DayOfWeek, Frequency, Recurrence, WeekOfMonth};

pub fn day_of_week(day: Weekday) -> DayOfWeek {
    match day {
        Weekday::Mon => DayOfWeek::Monday,
        Weekday::Tue => DayOfWeek::Tuesday,
        Weekday::Wed => DayOfWeek::Wednesday,
        Weekday::Thu => DayOfWeek::Thursday,
        Weekday::Fri => DayOfWeek::Friday,
        Weekday::Sat => DayOfWeek::Saturday,
        Weekday::Sun => DayOfWeek::Sunday,
    }
}

pub fn weekday(day: DayOfWeek) -> Weekday {
    match day {
        DayOfWeek::Monday => Weekday::Mon,
        DayOfWeek::Tuesday => Weekday::Tue,
        DayOfWeek::Wednesday => Weekday::Wed,
        DayOfWeek::Thursday => Weekday::Thu,
        DayOfWeek::Friday => Weekday::Fri,
        DayOfWeek::Saturday => Weekday::Sat,
        DayOfWeek::Sunday => Weekday::Sun,
    }
}

fn rule_parts(rule: &str) -> HashMap<String, String> {
    rule.split(';')
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.trim().to_ascii_uppercase(), v.trim().to_ascii_uppercase()))
        .collect()
}

/// A series' `RRULE` as a [`Recurrence`]; `None` when it's a pattern the
/// editor can't show (hourly, several month days, ...).  `start` is the
/// series' `DTSTART`.
pub fn recurrence_from_rrule(rule: &str, start: &DateValue, zones: &Zones) -> Option<Recurrence> {
    let parts = rule_parts(rule);
    const KNOWN: &[&str] = &["FREQ", "INTERVAL", "COUNT", "UNTIL", "BYDAY", "BYMONTHDAY", "BYMONTH", "BYSETPOS", "WKST"];
    if parts.keys().any(|k| !KNOWN.contains(&k.as_str())) {
        return None;
    }
    let first = start.local().date();
    let interval = parts.get("INTERVAL").map_or(Some(1), |i| i.parse().ok())?.max(1);
    let count = match parts.get("COUNT") {
        Some(c) => Some(c.parse().ok()?),
        None => None,
    };
    let until = match parts.get("UNTIL") {
        Some(u) => {
            let value = DateValue::parse(&super::Property::new("UNTIL", u.clone()))?;
            let date = match &value {
                DateValue::Utc(t) => zones.zone_of(start).to_local(*t).date(),
                other => other.local().date(),
            };
            Some(date.format("%Y-%m-%d").to_string())
        }
        None => None,
    };
    let byday: Vec<(Option<i32>, Weekday)> = match parts.get("BYDAY") {
        Some(d) => d.split(',').map(parse_byday).collect::<Option<_>>()?,
        None => Vec::new(),
    };
    let monthdays: Vec<i32> = match parts.get("BYMONTHDAY") {
        Some(d) => d.split(',').map(|x| x.parse().ok()).collect::<Option<_>>()?,
        None => Vec::new(),
    };
    let setpos: Option<i32> = match parts.get("BYSETPOS") {
        Some(p) if !p.contains(',') => Some(p.parse().ok()?),
        Some(_) => return None,
        None => None,
    };
    let month: Option<u32> = match parts.get("BYMONTH") {
        Some(m) if !m.contains(',') => Some(m.parse().ok()?),
        Some(_) => return None,
        None => None,
    };

    let base = Recurrence {
        frequency: Frequency::Daily,
        interval,
        days_of_week: Vec::new(),
        day_of_month: None,
        week_of_month: None,
        month: None,
        until,
        count,
    };
    let plain_days = || -> Option<Vec<DayOfWeek>> {
        byday.iter().map(|(n, d)| n.is_none().then(|| day_of_week(*d))).collect()
    };
    // Monthly / yearly: a date, or the nth weekday.
    let in_month = |rec: Recurrence| -> Option<Recurrence> {
        match (byday.as_slice(), monthdays.as_slice()) {
            ([], []) => Some(Recurrence { day_of_month: Some(first.day()), ..rec }),
            ([], [d]) if *d > 0 => Some(Recurrence { day_of_month: Some(*d as u32), ..rec }),
            ([(n, day)], []) => {
                let week = match n.or(setpos)? {
                    1 => WeekOfMonth::First,
                    2 => WeekOfMonth::Second,
                    3 => WeekOfMonth::Third,
                    4 => WeekOfMonth::Fourth,
                    -1 => WeekOfMonth::Last,
                    _ => return None,
                };
                Some(Recurrence { week_of_month: Some(week), days_of_week: vec![day_of_week(*day)], ..rec })
            }
            _ => None,
        }
    };
    match parts.get("FREQ")?.as_str() {
        "DAILY" if byday.is_empty() && monthdays.is_empty() && month.is_none() => Some(base),
        // Every weekday: the editor's weekly pattern.
        "DAILY" if monthdays.is_empty() && month.is_none() && interval == 1 => {
            Some(Recurrence { frequency: Frequency::Weekly, days_of_week: plain_days()?, ..base })
        }
        "WEEKLY" if monthdays.is_empty() && month.is_none() && setpos.is_none() => {
            let days = if byday.is_empty() { vec![day_of_week(first.weekday())] } else { plain_days()? };
            Some(Recurrence { frequency: Frequency::Weekly, days_of_week: days, ..base })
        }
        "MONTHLY" if month.is_none() => in_month(Recurrence { frequency: Frequency::Monthly, ..base }),
        "YEARLY" => in_month(Recurrence { frequency: Frequency::Yearly, month: Some(month.unwrap_or(first.month())), ..base }),
        _ => None,
    }
}

/// The `RRULE` value for a [`Recurrence`] of a series starting at `start`
/// (whose form decides `UNTIL`'s).
pub fn rrule_text(rec: &Recurrence, start: &DateValue, zones: &Zones) -> String {
    let mut parts = vec![format!(
        "FREQ={}",
        match rec.frequency {
            Frequency::Daily => "DAILY",
            Frequency::Weekly => "WEEKLY",
            Frequency::Monthly => "MONTHLY",
            Frequency::Yearly => "YEARLY",
        }
    )];
    if rec.interval > 1 {
        parts.push(format!("INTERVAL={}", rec.interval));
    }
    let first = start.local().date();
    let nth = |week: WeekOfMonth| match week {
        WeekOfMonth::First => 1,
        WeekOfMonth::Second => 2,
        WeekOfMonth::Third => 3,
        WeekOfMonth::Fourth => 4,
        WeekOfMonth::Last => -1,
    };
    let in_month = |parts: &mut Vec<String>| match (rec.week_of_month, rec.days_of_week.first()) {
        (Some(week), Some(day)) => parts.push(format!("BYDAY={}{}", nth(week), weekday_code(weekday(*day)))),
        _ => parts.push(format!("BYMONTHDAY={}", rec.day_of_month.unwrap_or(first.day()))),
    };
    match rec.frequency {
        Frequency::Daily => {}
        Frequency::Weekly => {
            let days: Vec<&str> = if rec.days_of_week.is_empty() {
                vec![weekday_code(first.weekday())]
            } else {
                rec.days_of_week.iter().map(|d| weekday_code(weekday(*d))).collect()
            };
            parts.push(format!("BYDAY={}", days.join(",")));
        }
        Frequency::Monthly => in_month(&mut parts),
        Frequency::Yearly => {
            parts.push(format!("BYMONTH={}", rec.month.unwrap_or(first.month())));
            in_month(&mut parts);
        }
    }
    if let Some(count) = rec.count {
        parts.push(format!("COUNT={}", count.max(1)));
    } else if let Some(until) = rec.until.as_deref().and_then(|u| NaiveDate::parse_from_str(u, "%Y-%m-%d").ok()) {
        parts.push(format!("UNTIL={}", until_value(until, start, zones)));
    }
    parts.join(";")
}

/// `UNTIL` for the last date a series may occur on: a date for all-day
/// series, else the end of that day in the series' zone, in UTC (floating
/// series: floating).
pub fn until_value(until: NaiveDate, start: &DateValue, zones: &Zones) -> String {
    let end_of_day = until.and_time(NaiveTime::from_hms_opt(23, 59, 59).unwrap_or(NaiveTime::MIN));
    match start {
        DateValue::Date(_) => until.format("%Y%m%d").to_string(),
        DateValue::Floating(_) => end_of_day.format("%Y%m%dT%H%M%S").to_string(),
        other => format!("{}Z", zones.zone_of(other).to_utc(end_of_day).format("%Y%m%dT%H%M%S")),
    }
}
