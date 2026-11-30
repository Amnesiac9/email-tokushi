//! Time zone names: IANA (`Europe/Paris`) and Windows (`Romance Standard
//! Time`, which Exchange / Microsoft Graph use).

use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, TimeZone, Timelike, Utc};
use chrono_tz::Tz;

/// Windows zone → IANA zone (CLDR `windowsZones.xml`, territory "001").
const WINDOWS_ZONES: &[(&str, &str)] = &[
    ("Dateline Standard Time", "Etc/GMT+12"),
    ("UTC-11", "Etc/GMT+11"),
    ("Aleutian Standard Time", "America/Adak"),
    ("Hawaiian Standard Time", "Pacific/Honolulu"),
    ("Marquesas Standard Time", "Pacific/Marquesas"),
    ("Alaskan Standard Time", "America/Anchorage"),
    ("UTC-09", "Etc/GMT+9"),
    ("Pacific Standard Time (Mexico)", "America/Tijuana"),
    ("UTC-08", "Etc/GMT+8"),
    ("Pacific Standard Time", "America/Los_Angeles"),
    ("US Mountain Standard Time", "America/Phoenix"),
    ("Mountain Standard Time (Mexico)", "America/Mazatlan"),
    ("Mountain Standard Time", "America/Denver"),
    ("Yukon Standard Time", "America/Whitehorse"),
    ("Central America Standard Time", "America/Guatemala"),
    ("Central Standard Time", "America/Chicago"),
    ("Easter Island Standard Time", "Pacific/Easter"),
    ("Central Standard Time (Mexico)", "America/Mexico_City"),
    ("Canada Central Standard Time", "America/Regina"),
    ("SA Pacific Standard Time", "America/Bogota"),
    ("Eastern Standard Time (Mexico)", "America/Cancun"),
    ("Eastern Standard Time", "America/New_York"),
    ("Haiti Standard Time", "America/Port-au-Prince"),
    ("Cuba Standard Time", "America/Havana"),
    ("US Eastern Standard Time", "America/Indiana/Indianapolis"),
    ("Turks And Caicos Standard Time", "America/Grand_Turk"),
    ("Paraguay Standard Time", "America/Asuncion"),
    ("Atlantic Standard Time", "America/Halifax"),
    ("Venezuela Standard Time", "America/Caracas"),
    ("Central Brazilian Standard Time", "America/Cuiaba"),
    ("SA Western Standard Time", "America/La_Paz"),
    ("Pacific SA Standard Time", "America/Santiago"),
    ("Newfoundland Standard Time", "America/St_Johns"),
    ("Tocantins Standard Time", "America/Araguaina"),
    ("E. South America Standard Time", "America/Sao_Paulo"),
    ("SA Eastern Standard Time", "America/Cayenne"),
    ("Argentina Standard Time", "America/Argentina/Buenos_Aires"),
    ("Greenland Standard Time", "America/Nuuk"),
    ("Montevideo Standard Time", "America/Montevideo"),
    ("Magallanes Standard Time", "America/Punta_Arenas"),
    ("Saint Pierre Standard Time", "America/Miquelon"),
    ("Bahia Standard Time", "America/Bahia"),
    ("UTC-02", "Etc/GMT+2"),
    ("Mid-Atlantic Standard Time", "Etc/GMT+2"),
    ("Azores Standard Time", "Atlantic/Azores"),
    ("Cape Verde Standard Time", "Atlantic/Cape_Verde"),
    ("UTC", "Etc/UTC"),
    ("Coordinated Universal Time", "Etc/UTC"),
    ("GMT Standard Time", "Europe/London"),
    ("Greenwich Standard Time", "Atlantic/Reykjavik"),
    ("Sao Tome Standard Time", "Africa/Sao_Tome"),
    ("Morocco Standard Time", "Africa/Casablanca"),
    ("W. Europe Standard Time", "Europe/Berlin"),
    ("Central Europe Standard Time", "Europe/Budapest"),
    ("Romance Standard Time", "Europe/Paris"),
    ("Central European Standard Time", "Europe/Warsaw"),
    ("W. Central Africa Standard Time", "Africa/Lagos"),
    ("Jordan Standard Time", "Asia/Amman"),
    ("GTB Standard Time", "Europe/Bucharest"),
    ("Middle East Standard Time", "Asia/Beirut"),
    ("Egypt Standard Time", "Africa/Cairo"),
    ("E. Europe Standard Time", "Europe/Chisinau"),
    ("Syria Standard Time", "Asia/Damascus"),
    ("West Bank Standard Time", "Asia/Hebron"),
    ("South Africa Standard Time", "Africa/Johannesburg"),
    ("FLE Standard Time", "Europe/Kyiv"),
    ("Israel Standard Time", "Asia/Jerusalem"),
    ("South Sudan Standard Time", "Africa/Juba"),
    ("Kaliningrad Standard Time", "Europe/Kaliningrad"),
    ("Sudan Standard Time", "Africa/Khartoum"),
    ("Libya Standard Time", "Africa/Tripoli"),
    ("Namibia Standard Time", "Africa/Windhoek"),
    ("Arabic Standard Time", "Asia/Baghdad"),
    ("Turkey Standard Time", "Europe/Istanbul"),
    ("Arab Standard Time", "Asia/Riyadh"),
    ("Belarus Standard Time", "Europe/Minsk"),
    ("Russian Standard Time", "Europe/Moscow"),
    ("E. Africa Standard Time", "Africa/Nairobi"),
    ("Volgograd Standard Time", "Europe/Volgograd"),
    ("Iran Standard Time", "Asia/Tehran"),
    ("Arabian Standard Time", "Asia/Dubai"),
    ("Astrakhan Standard Time", "Europe/Astrakhan"),
    ("Azerbaijan Standard Time", "Asia/Baku"),
    ("Russia Time Zone 3", "Europe/Samara"),
    ("Mauritius Standard Time", "Indian/Mauritius"),
    ("Saratov Standard Time", "Europe/Saratov"),
    ("Georgian Standard Time", "Asia/Tbilisi"),
    ("Caucasus Standard Time", "Asia/Yerevan"),
    ("Afghanistan Standard Time", "Asia/Kabul"),
    ("West Asia Standard Time", "Asia/Tashkent"),
    ("Ekaterinburg Standard Time", "Asia/Yekaterinburg"),
    ("Pakistan Standard Time", "Asia/Karachi"),
    ("Qyzylorda Standard Time", "Asia/Qyzylorda"),
    ("India Standard Time", "Asia/Kolkata"),
    ("Sri Lanka Standard Time", "Asia/Colombo"),
    ("Nepal Standard Time", "Asia/Kathmandu"),
    ("Central Asia Standard Time", "Asia/Bishkek"),
    ("Bangladesh Standard Time", "Asia/Dhaka"),
    ("Omsk Standard Time", "Asia/Omsk"),
    ("Myanmar Standard Time", "Asia/Yangon"),
    ("SE Asia Standard Time", "Asia/Bangkok"),
    ("Altai Standard Time", "Asia/Barnaul"),
    ("W. Mongolia Standard Time", "Asia/Hovd"),
    ("North Asia Standard Time", "Asia/Krasnoyarsk"),
    ("N. Central Asia Standard Time", "Asia/Novosibirsk"),
    ("Tomsk Standard Time", "Asia/Tomsk"),
    ("China Standard Time", "Asia/Shanghai"),
    ("North Asia East Standard Time", "Asia/Irkutsk"),
    ("Singapore Standard Time", "Asia/Singapore"),
    ("W. Australia Standard Time", "Australia/Perth"),
    ("Taipei Standard Time", "Asia/Taipei"),
    ("Ulaanbaatar Standard Time", "Asia/Ulaanbaatar"),
    ("Aus Central W. Standard Time", "Australia/Eucla"),
    ("Transbaikal Standard Time", "Asia/Chita"),
    ("Tokyo Standard Time", "Asia/Tokyo"),
    ("North Korea Standard Time", "Asia/Pyongyang"),
    ("Korea Standard Time", "Asia/Seoul"),
    ("Yakutsk Standard Time", "Asia/Yakutsk"),
    ("Cen. Australia Standard Time", "Australia/Adelaide"),
    ("AUS Central Standard Time", "Australia/Darwin"),
    ("E. Australia Standard Time", "Australia/Brisbane"),
    ("AUS Eastern Standard Time", "Australia/Sydney"),
    ("West Pacific Standard Time", "Pacific/Port_Moresby"),
    ("Tasmania Standard Time", "Australia/Hobart"),
    ("Vladivostok Standard Time", "Asia/Vladivostok"),
    ("Lord Howe Standard Time", "Australia/Lord_Howe"),
    ("Bougainville Standard Time", "Pacific/Bougainville"),
    ("Russia Time Zone 10", "Asia/Srednekolymsk"),
    ("Magadan Standard Time", "Asia/Magadan"),
    ("Norfolk Standard Time", "Pacific/Norfolk"),
    ("Sakhalin Standard Time", "Asia/Sakhalin"),
    ("Central Pacific Standard Time", "Pacific/Guadalcanal"),
    ("Russia Time Zone 11", "Asia/Kamchatka"),
    ("New Zealand Standard Time", "Pacific/Auckland"),
    ("UTC+12", "Etc/GMT-12"),
    ("Fiji Standard Time", "Pacific/Fiji"),
    ("Kamchatka Standard Time", "Asia/Kamchatka"),
    ("Chatham Islands Standard Time", "Pacific/Chatham"),
    ("UTC+13", "Etc/GMT-13"),
    ("Tonga Standard Time", "Pacific/Tongatapu"),
    ("Samoa Standard Time", "Pacific/Apia"),
    ("Line Islands Standard Time", "Pacific/Kiritimati"),
];

/// The zone for an IANA or Windows name (`None` when unknown, e.g. a
/// custom Outlook zone).
pub fn zone(name: &str) -> Option<Tz> {
    let name = name.trim();
    if let Ok(tz) = name.parse::<Tz>() {
        return Some(tz);
    }
    WINDOWS_ZONES
        .iter()
        .find(|(windows, _)| windows.eq_ignore_ascii_case(name))
        .and_then(|(_, iana)| iana.parse().ok())
}

/// IANA name for an IANA or Windows name.
pub fn iana_name(name: &str) -> Option<String> {
    zone(name).map(|tz| tz.name().to_string())
}

/// Older IANA names (browsers still report some, from ICU) → the names in
/// [`WINDOWS_ZONES`].
const ALIASES: &[(&str, &str)] = &[
    ("Asia/Calcutta", "Asia/Kolkata"),
    ("Asia/Katmandu", "Asia/Kathmandu"),
    ("Asia/Rangoon", "Asia/Yangon"),
    ("Europe/Kiev", "Europe/Kyiv"),
    ("America/Godthab", "America/Nuuk"),
    ("America/Buenos_Aires", "America/Argentina/Buenos_Aires"),
    ("America/Indianapolis", "America/Indiana/Indianapolis"),
    ("Asia/Saigon", "Asia/Bangkok"),
    ("Asia/Ho_Chi_Minh", "Asia/Bangkok"),
    ("Asia/Kuala_Lumpur", "Asia/Singapore"),
    ("Asia/Hong_Kong", "Asia/Shanghai"),
    ("Europe/Amsterdam", "Europe/Berlin"),
    ("Europe/Rome", "Europe/Berlin"),
    ("Europe/Madrid", "Europe/Paris"),
    ("Europe/Brussels", "Europe/Paris"),
    ("Europe/Dublin", "Europe/London"),
    ("Europe/Lisbon", "Europe/London"),
    ("America/Toronto", "America/New_York"),
    ("America/Detroit", "America/New_York"),
    ("America/Vancouver", "America/Los_Angeles"),
    ("America/Edmonton", "America/Denver"),
    ("America/Winnipeg", "America/Chicago"),
    ("Australia/Melbourne", "Australia/Sydney"),
];

/// The Windows name for a zone (Exchange takes these), when there is one.
pub fn windows_name(name: &str) -> Option<&'static str> {
    let iana = zone(name)?.name();
    if matches!(iana, "UTC" | "Etc/UTC" | "Etc/GMT" | "GMT" | "Etc/Universal" | "Universal" | "Etc/Zulu" | "Zulu") {
        return Some("UTC");
    }
    let iana = ALIASES.iter().find(|(old, _)| *old == iana).map_or(iana, |(_, new)| new);
    WINDOWS_ZONES.iter().find(|(_, i)| *i == iana).map(|(windows, _)| *windows)
}

/// A wall-clock time in `zone` as UTC (the earlier one when the clocks go
/// back; skipped times move forward an hour).  Unknown zones count as UTC.
pub fn to_utc(local: NaiveDateTime, zone_name: &str) -> DateTime<Utc> {
    let Some(tz) = zone(zone_name) else { return local.and_utc() };
    match tz.from_local_datetime(&local) {
        chrono::LocalResult::Single(t) | chrono::LocalResult::Ambiguous(t, _) => t.to_utc(),
        chrono::LocalResult::None => tz
            .from_local_datetime(&(local + Duration::hours(1)))
            .earliest()
            .map_or_else(|| local.and_utc(), |t| t.to_utc()),
    }
}

/// The date of an all-day boundary that a server reported as an instant:
/// midnight in the event's zone, converted to UTC.  Already midnight UTC:
/// that date.  Unknown zone: the nearest midnight.
pub fn all_day_date(instant: DateTime<Utc>, zone_name: Option<&str>) -> NaiveDate {
    let time = instant.time();
    if time.num_seconds_from_midnight() == 0 {
        return instant.date_naive();
    }
    if let Some(tz) = zone_name.and_then(zone) {
        let local = instant.with_timezone(&tz);
        if local.time().num_seconds_from_midnight() == 0 {
            return local.date_naive();
        }
    }
    if time.hour() >= 12 {
        instant.date_naive() + Duration::days(1)
    } else {
        instant.date_naive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_windows_zone_maps_to_a_known_iana_zone() {
        for (windows, iana) in WINDOWS_ZONES {
            assert!(iana.parse::<Tz>().is_ok(), "{windows} → {iana} isn't a zone chrono-tz knows");
        }
    }

    #[test]
    fn names_resolve() {
        assert_eq!(iana_name("Pacific Standard Time").as_deref(), Some("America/Los_Angeles"));
        assert_eq!(iana_name("romance standard time").as_deref(), Some("Europe/Paris"));
        assert_eq!(iana_name("Europe/Paris").as_deref(), Some("Europe/Paris"));
        assert_eq!(iana_name("tzone://Microsoft/Custom"), None);
    }

    #[test]
    fn windows_names_come_back() {
        assert_eq!(windows_name("America/New_York"), Some("Eastern Standard Time"));
        assert_eq!(windows_name("Europe/Paris"), Some("Romance Standard Time"));
        assert_eq!(windows_name("Tokyo Standard Time"), Some("Tokyo Standard Time"));
        assert_eq!(windows_name("UTC"), Some("UTC"));
        assert_eq!(windows_name("Asia/Calcutta"), Some("India Standard Time"));
        assert_eq!(windows_name("Europe/Madrid"), Some("Romance Standard Time"));
        assert_eq!(windows_name("nowhere"), None);
        for (old, new) in ALIASES {
            assert!(old.parse::<Tz>().is_ok() && WINDOWS_ZONES.iter().any(|(_, i)| i == new), "{old} → {new}");
        }
    }

    #[test]
    fn local_times_convert_to_utc() {
        let local = NaiveDate::from_ymd_opt(2026, 7, 1).unwrap().and_hms_opt(9, 0, 0).unwrap();
        assert_eq!(to_utc(local, "Eastern Standard Time").to_rfc3339(), "2026-07-01T13:00:00+00:00");
        assert_eq!(to_utc(local, "nowhere").to_rfc3339(), "2026-07-01T09:00:00+00:00");
        // 02:30 doesn't exist on 2026-03-08 in New York: an hour later.
        let skipped = NaiveDate::from_ymd_opt(2026, 3, 8).unwrap().and_hms_opt(2, 30, 0).unwrap();
        assert_eq!(to_utc(skipped, "America/New_York").to_rfc3339(), "2026-03-08T07:30:00+00:00");
    }

    #[test]
    fn all_day_dates_come_back_from_instants() {
        let at = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().to_utc();
        let day = |d: u32| NaiveDate::from_ymd_opt(2026, 11, d).unwrap();
        // Midnight in New York (UTC-5), Tokyo (UTC+9) and Auckland (UTC+13).
        assert_eq!(all_day_date(at("2026-11-29T05:00:00Z"), Some("Eastern Standard Time")), day(29));
        assert_eq!(all_day_date(at("2026-11-28T15:00:00Z"), Some("Asia/Tokyo")), day(29));
        assert_eq!(all_day_date(at("2026-11-28T11:00:00Z"), Some("New Zealand Standard Time")), day(29));
        // Already floating, and an unknown zone (nearest midnight).
        assert_eq!(all_day_date(at("2026-11-29T00:00:00Z"), Some("Asia/Tokyo")), day(29));
        assert_eq!(all_day_date(at("2026-11-28T15:00:00Z"), None), day(29));
        assert_eq!(all_day_date(at("2026-11-29T08:00:00Z"), None), day(29));
    }
}
