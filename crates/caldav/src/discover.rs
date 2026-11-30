//! Finding an account's calendars (RFC 6764 / 4791): a starting URL, the
//! user's principal, its calendar homes (a server may give several, e.g.
//! one per calendar), and the calendars in them.

use anyhow::Result;
use tokushi_core::account::{Account, ProviderKind};
use tokushi_core::{ErrorKind, MailError};
use url::Url;

use crate::dav::{same_collection, Dav, DavResponse};
use crate::xml::{APPLE, CALDAV, CS, DAV};

/// A calendar collection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarInfo {
    pub url:      Url,
    /// Its path (the calendar's id).
    pub id:       String,
    pub name:     String,
    /// `#rrggbb`.
    pub color:    Option<String>,
    pub can_edit: bool,
    /// Changes whenever anything in it does (`getctag` or `sync-token`).
    pub version:  Option<String>,
    pub order:    Option<i64>,
}

/// What discovery found.
#[derive(Debug, Clone, Default)]
pub struct Discovery {
    /// Where calendars live (`calendar-home-set`; new calendars go in the first).
    pub homes:         Vec<Url>,
    pub calendars:     Vec<CalendarInfo>,
    /// Your addresses as the server knows them (`calendar-user-address-set`).
    pub addresses:     Vec<String>,
    /// Where free / busy questions go (scheduling servers).
    pub outbox:        Option<Url>,
    /// The server sends invitations and answers itself (RFC 6638).
    pub auto_schedule: bool,
    /// The calendar invitations go to (`schedule-default-calendar-URL`).
    pub default_id:    Option<String>,
}

/// Properties asked of a starting URL.
const START_PROPS: &str = "<D:current-user-principal/><D:resourcetype/><D:displayname/><C:calendar-home-set/>\
    <A:calendar-color/><C:supported-calendar-component-set/><D:current-user-privilege-set/><CS:getctag/><D:sync-token/>";

const PRINCIPAL_PROPS: &str =
    "<C:calendar-home-set/><C:calendar-user-address-set/><C:schedule-outbox-URL/><C:schedule-inbox-URL/>";

/// Properties of each calendar in a home.
pub const LIST_PROPS: &str = "<D:resourcetype/><D:displayname/><A:calendar-color/><A:calendar-order/>\
    <C:supported-calendar-component-set/><D:current-user-privilege-set/><CS:getctag/><D:sync-token/>";

/// Where to start looking: the address set for the account, else what its
/// kind of mailbox suggests.  The flag says the user gave it.
pub fn start_urls(account: &Account) -> (Vec<Url>, bool) {
    let configured: Vec<Url> = account
        .config
        .calendar_url
        .as_deref()
        .unwrap_or_default()
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .filter_map(|s| {
            let s = if s.contains("://") { s.to_string() } else { format!("https://{s}") };
            Url::parse(&s).ok()
        })
        .collect();
    if !configured.is_empty() {
        return (configured, true);
    }
    let mut urls = Vec::new();
    let mut add = |s: String| {
        if let Ok(u) = Url::parse(&s) {
            if !urls.contains(&u) {
                urls.push(u);
            }
        }
    };
    let imap_host = account.config.imap.host.trim().to_ascii_lowercase();
    match account.provider {
        ProviderKind::Zoho => {
            // imap.zoho.eu / imappro.zoho.com.au → calendar.zoho.eu / calendar.zoho.com.au
            let domain = imap_host.split_once('.').map(|(_, d)| d.to_string()).filter(|d| d.contains("zoho"));
            let domain = domain.unwrap_or_else(|| "zoho.com".into());
            add(format!("https://calendar.{domain}/.well-known/caldav"));
            add(format!("https://calendar.{domain}/caldav/"));
        }
        _ => {
            for (host, url) in KNOWN_HOSTS {
                if imap_host == *host || imap_host.ends_with(&format!(".{host}")) {
                    add(url.to_string());
                }
            }
            let email_domain = account.email.rsplit_once('@').map(|(_, d)| d.trim().to_ascii_lowercase());
            if let Some(d) = email_domain.filter(|d| !d.is_empty()) {
                add(format!("https://{d}/.well-known/caldav"));
            }
            // imap.example.net → example.net
            let parts: Vec<&str> = imap_host.split('.').collect();
            if parts.len() > 2 {
                add(format!("https://{}/.well-known/caldav", parts[1..].join(".")));
            }
            if !imap_host.is_empty() {
                add(format!("https://{imap_host}/.well-known/caldav"));
            }
        }
    }
    (urls, false)
}

/// Mail servers whose calendars aren't where `.well-known` would say.
const KNOWN_HOSTS: &[(&str, &str)] = &[
    ("mail.me.com", "https://caldav.icloud.com/"),
    ("imap.mail.me.com", "https://caldav.icloud.com/"),
    ("imap.mail.yahoo.com", "https://caldav.calendar.yahoo.com/"),
    ("imap.fastmail.com", "https://caldav.fastmail.com/"),
    ("imap.mailbox.org", "https://dav.mailbox.org/"),
    ("posteo.de", "https://posteo.de:8443/"),
];

fn is_calendar(r: &DavResponse) -> bool {
    r.prop(DAV, "resourcetype").is_some_and(|t| t.child(CALDAV, "calendar").is_some())
}

/// Holds events (not only tasks).
fn has_events(r: &DavResponse) -> bool {
    match r.prop(CALDAV, "supported-calendar-component-set") {
        Some(set) if !set.children.is_empty() => {
            set.children_named(CALDAV, "comp").any(|c| c.attr("name").is_some_and(|n| n.eq_ignore_ascii_case("VEVENT")))
        }
        _ => true,
    }
}

fn can_write(r: &DavResponse) -> bool {
    match r.prop(DAV, "current-user-privilege-set") {
        Some(set) => set
            .children_named(DAV, "privilege")
            .flat_map(|p| p.children.iter())
            .any(|p| p.ns == DAV && matches!(p.name.as_str(), "all" | "write" | "write-content" | "bind")),
        None => true,
    }
}

/// `#RRGGBBAA` / `#RRGGBB` → `#rrggbb`.
fn color(text: &str) -> Option<String> {
    let t = text.trim();
    let hex = t.strip_prefix('#')?;
    (hex.len() >= 6 && hex[..6].bytes().all(|b| b.is_ascii_hexdigit())).then(|| format!("#{}", hex[..6].to_ascii_lowercase()))
}

pub fn calendar_info(base: &Url, r: &DavResponse) -> Option<CalendarInfo> {
    if !is_calendar(r) || !has_events(r) {
        return None;
    }
    let url = base.join(&r.href).ok()?;
    let id = url.path().to_string();
    let fallback = crate::dav::percent_decode(id.trim_end_matches('/').rsplit('/').next().unwrap_or("Calendar"));
    Some(CalendarInfo {
        name: r.text(DAV, "displayname").unwrap_or(fallback),
        color: r.text(APPLE, "calendar-color").and_then(|c| color(&c)),
        can_edit: can_write(r),
        version: r.text(CS, "getctag").or_else(|| r.text(DAV, "sync-token")),
        order: r.text(APPLE, "calendar-order").and_then(|o| o.parse().ok()),
        url,
        id,
    })
}

/// What a collection is, for the log (`collection, calendar`).
fn kinds(r: &DavResponse) -> String {
    r.prop(DAV, "resourcetype")
        .map(|t| t.children.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", "))
        .unwrap_or_default()
}

/// The calendars in a home collection (the home too, when it is one).
pub async fn list_home(dav: &Dav, home: &Url) -> Result<Vec<CalendarInfo>> {
    let (base, responses) = dav.propfind(home, 1, LIST_PROPS).await?;
    let mut calendars = Vec::new();
    for r in &responses {
        let info = calendar_info(&base, r);
        tracing::debug!(
            href = %r.href,
            name = r.text(DAV, "displayname").unwrap_or_default(),
            kinds = kinds(r),
            listed = info.is_some(),
            "calendar home entry"
        );
        calendars.extend(info);
    }
    // Server order (Apple's calendar-order where given), stable.
    calendars.sort_by_key(|c| c.order.unwrap_or(i64::MAX));
    Ok(calendars)
}

/// The calendars in every home; fails only when none could be listed.
pub async fn list_homes(dav: &Dav, homes: &[Url]) -> Result<Vec<CalendarInfo>> {
    let mut calendars: Vec<CalendarInfo> = Vec::new();
    let mut first_error = None;
    let mut listed = 0;
    for home in homes {
        match list_home(dav, home).await {
            Ok(list) => {
                listed += 1;
                for c in list {
                    if !calendars.iter().any(|x| x.id == c.id) {
                        calendars.push(c);
                    }
                }
            }
            Err(e) if tokushi_core::error::mail_error_kind(&e) == Some(ErrorKind::Auth) => return Err(e),
            Err(e) => {
                tracing::debug!(%home, error = %format!("{e:#}"), "couldn't list a calendar home");
                first_error.get_or_insert(e);
            }
        }
    }
    match first_error {
        Some(e) if listed == 0 => Err(e),
        _ => Ok(calendars),
    }
}

/// Every `calendar-home-set` href of a response, as URLs.
fn homes_of(base: &Url, r: &DavResponse) -> Vec<Url> {
    r.prop(CALDAV, "calendar-home-set")
        .map(|p| p.hrefs().iter().filter_map(|h| base.join(h).ok()).collect())
        .unwrap_or_default()
}

fn add_homes(homes: &mut Vec<Url>, more: Vec<Url>) {
    for h in more {
        if !homes.iter().any(|x| same_collection(x.as_str(), h.as_str()) && x.host_str() == h.host_str()) {
            homes.push(h);
        }
    }
}

/// Find the calendars from the starting URLs.  `configured`: the user gave
/// them, so failing to reach them is an error (otherwise it just means the
/// account has no calendar server).
pub async fn discover(dav: &Dav, starts: &[Url], configured: bool) -> Result<Discovery> {
    let mut found = Discovery::default();
    let mut principal: Option<Url> = None;
    let mut direct: Vec<CalendarInfo> = Vec::new();
    let mut last_error = None;
    for start in starts {
        match dav.propfind(start, 0, START_PROPS).await {
            Ok((base, responses)) => {
                for r in &responses {
                    if let Some(info) = calendar_info(&base, r) {
                        direct.push(info);
                    }
                    if principal.is_none() {
                        principal = r.prop(DAV, "current-user-principal").and_then(|p| p.hrefs().first().and_then(|h| base.join(h).ok()));
                    }
                    add_homes(&mut found.homes, homes_of(&base, r));
                }
                tracing::debug!(%start, principal = ?principal.as_ref().map(Url::as_str), direct = direct.len(), "calendar discovery");
                if !configured && (principal.is_some() || !found.homes.is_empty() || !direct.is_empty()) {
                    break;
                }
            }
            Err(e) => {
                if tokushi_core::error::mail_error_kind(&e) == Some(ErrorKind::Auth) {
                    return Err(e);
                }
                tracing::debug!(%start, error = %format!("{e:#}"), "no calendars here");
                last_error = Some(e);
            }
        }
    }
    let mut inbox = None;
    if let Some(principal) = &principal {
        match dav.propfind(principal, 0, PRINCIPAL_PROPS).await {
            Ok((base, responses)) => {
                for r in &responses {
                    let first = |name: &str| r.prop(CALDAV, name).and_then(|p| p.hrefs().first().and_then(|h| base.join(h).ok()));
                    add_homes(&mut found.homes, homes_of(&base, r));
                    found.outbox = first("schedule-outbox-URL");
                    inbox = first("schedule-inbox-URL");
                    if let Some(set) = r.prop(CALDAV, "calendar-user-address-set") {
                        found.addresses = set
                            .hrefs()
                            .into_iter()
                            .filter_map(|h| h.strip_prefix("mailto:").or_else(|| h.strip_prefix("MAILTO:")).map(str::to_string))
                            .collect();
                    }
                }
            }
            Err(e) if tokushi_core::error::mail_error_kind(&e) == Some(ErrorKind::Auth) => return Err(e),
            Err(e) => tracing::debug!(error = %format!("{e:#}"), "couldn't read the calendar principal"),
        }
    }
    if !found.homes.is_empty() {
        match list_homes(dav, &found.homes).await {
            Ok(list) => found.calendars = list,
            Err(e) if direct.is_empty() => return Err(e),
            Err(e) => tracing::debug!(error = %format!("{e:#}"), "couldn't list the calendar homes"),
        }
    }
    for info in direct {
        if !found.calendars.iter().any(|c| c.id == info.id) {
            found.calendars.push(info);
        }
    }
    tracing::info!(
        principal = ?principal.as_ref().map(Url::as_str),
        homes = ?found.homes.iter().map(Url::as_str).collect::<Vec<_>>(),
        calendars = ?found.calendars.iter().map(|c| format!("{} ({})", c.name, c.id)).collect::<Vec<_>>(),
        "CalDAV discovery"
    );
    if found.calendars.is_empty() && found.homes.is_empty() {
        return match (configured, last_error) {
            (true, Some(e)) => Err(e),
            (true, None) => Err(anyhow::anyhow!(MailError::NotFound("No calendars were found at that address".into()))),
            // No calendar server for this account.
            (false, _) => Ok(found),
        };
    }
    // Does the server send invitations itself?
    let probe = found.homes.first().cloned().or_else(|| found.calendars.first().map(|c| c.url.clone()));
    if let Some(url) = probe {
        if let Ok(dav_header) = dav.options(&url).await {
            found.auto_schedule = dav_header.split(',').any(|f| f.trim().eq_ignore_ascii_case("calendar-auto-schedule"));
        }
    }
    if let Some(inbox) = inbox {
        if let Ok((base, responses)) = dav.propfind(&inbox, 0, "<C:schedule-default-calendar-URL/>").await {
            found.default_id = responses
                .iter()
                .find_map(|r| r.prop(CALDAV, "schedule-default-calendar-URL"))
                .and_then(|p| p.hrefs().first().and_then(|h| base.join(h).ok()))
                .map(|u| u.path().to_string());
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use tokushi_core::account::preset_config;

    use super::*;

    fn account(provider: ProviderKind, email: &str, imap: &str, url: Option<&str>) -> Account {
        let mut config = preset_config(provider);
        config.imap.host = imap.into();
        config.calendar_url = url.map(Into::into);
        Account { id: "a".into(), email: email.into(), display_name: "A".into(), provider, config, label: None, use_mail: true, use_calendar: true }
    }

    #[test]
    fn zoho_regions_from_the_imap_host() {
        let (urls, configured) = start_urls(&account(ProviderKind::Zoho, "me@example.com", "imappro.zoho.eu", None));
        assert!(!configured);
        assert_eq!(urls[0].as_str(), "https://calendar.zoho.eu/.well-known/caldav");
        assert_eq!(urls[1].as_str(), "https://calendar.zoho.eu/caldav/");
        let (urls, _) = start_urls(&account(ProviderKind::Zoho, "me@zoho.com", "imap.zoho.com.au", None));
        assert_eq!(urls[0].host_str(), Some("calendar.zoho.com.au"));
    }

    #[test]
    fn other_servers_from_the_address_and_host() {
        let (urls, _) = start_urls(&account(ProviderKind::Imap, "me@example.org", "imap.mail.example.net", None));
        let urls: Vec<&str> = urls.iter().map(Url::as_str).collect();
        assert_eq!(urls, [
            "https://example.org/.well-known/caldav",
            "https://mail.example.net/.well-known/caldav",
            "https://imap.mail.example.net/.well-known/caldav",
        ]);
        let (urls, _) = start_urls(&account(ProviderKind::Imap, "me@me.com", "imap.mail.me.com", None));
        assert_eq!(urls[0].as_str(), "https://caldav.icloud.com/");
    }

    #[test]
    fn the_address_you_set_wins() {
        let (urls, configured) = start_urls(&account(
            ProviderKind::Zoho,
            "me@example.com",
            "imap.zoho.com",
            Some("https://calendar.zoho.com/caldav/abc/events/\ncalendar.zoho.com/caldav/def/events/"),
        ));
        assert!(configured);
        assert_eq!(urls.len(), 2);
        assert_eq!(urls[1].as_str(), "https://calendar.zoho.com/caldav/def/events/");
    }

    #[test]
    fn every_calendar_home_counts() {
        let body = r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
<d:response><d:href>/caldav/p/</d:href><d:propstat><d:prop>
  <c:calendar-home-set><d:href>/caldav/aaa/</d:href><d:href>https://cal.example.com/caldav/bbb/</d:href></c:calendar-home-set>
</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
</d:multistatus>"#;
        let (responses, _) = crate::dav::parse_multistatus(body).unwrap();
        let base = Url::parse("https://cal.example.com/caldav/p/").unwrap();
        let mut homes = Vec::new();
        add_homes(&mut homes, homes_of(&base, &responses[0]));
        add_homes(&mut homes, homes_of(&base, &responses[0]));
        let homes: Vec<&str> = homes.iter().map(Url::as_str).collect();
        assert_eq!(homes, ["https://cal.example.com/caldav/aaa/", "https://cal.example.com/caldav/bbb/"]);
    }

    #[test]
    fn reads_calendar_collections() {
        let body = r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:a="http://apple.com/ns/ical/" xmlns:cs="http://calendarserver.org/ns/">
<d:response><d:href>/dav/home/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
<d:response><d:href>/dav/home/work/</d:href><d:propstat><d:prop>
  <d:resourcetype><d:collection/><c:calendar/></d:resourcetype><d:displayname>Work</d:displayname>
  <a:calendar-color>#FF8800FF</a:calendar-color><cs:getctag>42</cs:getctag>
  <d:current-user-privilege-set><d:privilege><d:read/></d:privilege></d:current-user-privilege-set>
</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
<d:response><d:href>/dav/home/tasks/</d:href><d:propstat><d:prop>
  <d:resourcetype><d:collection/><c:calendar/></d:resourcetype>
  <c:supported-calendar-component-set><c:comp name="VTODO"/></c:supported-calendar-component-set>
</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
<d:response><d:href>/dav/home/my%20stuff/</d:href><d:propstat><d:prop>
  <d:resourcetype><d:collection/><c:calendar/></d:resourcetype><d:sync-token>t1</d:sync-token>
</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
</d:multistatus>"#;
        let (responses, _) = crate::dav::parse_multistatus(body).unwrap();
        let base = Url::parse("https://dav.example.com/dav/home/").unwrap();
        let calendars: Vec<CalendarInfo> = responses
            .iter()
            .filter(|r| !same_collection(&r.href, base.as_str()))
            .filter_map(|r| calendar_info(&base, r))
            .collect();
        assert_eq!(calendars.len(), 2, "the home and the task list aren't calendars");
        assert_eq!(calendars[0].name, "Work");
        assert_eq!(calendars[0].color.as_deref(), Some("#ff8800"));
        assert!(!calendars[0].can_edit);
        assert_eq!(calendars[0].version.as_deref(), Some("42"));
        assert_eq!(calendars[1].name, "my stuff");
        assert!(calendars[1].can_edit);
        assert_eq!(calendars[1].id, "/dav/home/my%20stuff/");
    }
}
