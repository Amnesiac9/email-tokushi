//! [`CalDavCalendar`]: an account's CalDAV calendars as a
//! [`CalendarProvider`].
//!
//! Ids: a calendar is its collection's path; an event its UID; one
//! occurrence of a series `uid#<original start>` (see
//! [`ical::occurrence_id`]).  Where each UID's object lives is remembered
//! per calendar (in the sync cursor too), and found by a UID search when not.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use tokushi_core::account::Account;
use tokushi_core::calendar::ical::{self, Component, DateValue, Identity, MeetingMail, Property, Zone, Zones};
use tokushi_core::calendar::{
    BusySlot, CalendarProvider, CalendarSink, CalendarSyncRequest, EventInput, EventKind, FreeBusy, Recurrence,
    RemoteCalendar, RemoteEvent, RemoteSeries, RsvpInput, ShowAs, SyncWindow,
};
use tokushi_core::error::mail_error_kind;
use tokushi_core::provider::{CalendarPart, CredentialSource, MailProvider, OutgoingMessage};
use tokushi_core::{ErrorKind, MailError};
use url::Url;

use crate::dav::{Dav, DavResponse, Precondition};
use crate::discover::{self, CalendarInfo, Discovery};
use crate::expand::events_in;
use crate::xml::{self, CALDAV, CS, DAV};

/// Objects fetched per `calendar-multiget`.
const MULTIGET_BATCH: usize = 50;
/// Events handed to the cache at a time.
const UPSERT_BATCH: usize = 200;

pub struct CalDavCalendar {
    dav:        Dav,
    starts:     Vec<Url>,
    configured: bool,
    me:         Identity,
    /// Sends meeting emails when the server doesn't.
    mail:       Arc<dyn MailProvider>,
    state:      Mutex<State>,
}

#[derive(Default)]
struct State {
    found: Option<Discovery>,
    /// Calendar id → UID → its object.
    index: HashMap<String, HashMap<String, Stored>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Stored {
    /// Absolute URL.
    href: String,
    etag: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Cursor {
    /// The calendar's ctag / sync-token when listed.
    version: Option<String>,
    /// The window listed (Unix seconds).
    window:  (i64, i64),
    index:   HashMap<String, Stored>,
}

/// A calendar object as fetched for a change.
struct Object {
    url:  Url,
    etag: Option<String>,
    cal:  Component,
}

/// A downloaded calendar object.
struct Resource {
    href: String,
    etag: Option<String>,
    data: String,
}

fn invalid(msg: impl Into<String>) -> anyhow::Error {
    anyhow!(MailError::Invalid(msg.into()))
}

fn not_found() -> anyhow::Error {
    anyhow!(MailError::NotFound("The event wasn't found on the calendar server".into()))
}

fn stamp(t: DateTime<Utc>) -> String {
    t.format("%Y%m%dT%H%M%SZ").to_string()
}

/// `base` + `name`, as a child of the collection.
fn child_url(base: &Url, name: &str) -> Result<Url> {
    let mut base = base.clone();
    if !base.path().ends_with('/') {
        let path = format!("{}/", base.path());
        base.set_path(&path);
    }
    Ok(base.join(name)?)
}

fn is_auth(e: &anyhow::Error) -> bool {
    mail_error_kind(e) == Some(ErrorKind::Auth)
}

// ── Calendar objects ─────────────────────────────────────────────────────────

fn master_index(cal: &Component) -> Option<usize> {
    cal.components.iter().position(|c| c.name == "VEVENT" && c.get("RECURRENCE-ID").is_none())
}

fn override_index(cal: &Component, key: &str, zones: &Zones) -> Option<usize> {
    cal.components.iter().position(|c| {
        c.name == "VEVENT"
            && c.get("RECURRENCE-ID").and_then(DateValue::parse).is_some_and(|r| ical::recurrence_key(&r, zones) == key)
    })
}

/// The `RECURRENCE-ID` (in the form of the series' DTSTART) for an
/// occurrence key.
fn recurrence_id(master: &Component, key: &str, zones: &Zones) -> Option<DateValue> {
    let dtstart = DateValue::parse(master.get("DTSTART")?)?;
    if key.len() == 8 {
        return NaiveDate::parse_from_str(key, "%Y%m%d").ok().map(DateValue::Date);
    }
    let instant = chrono::NaiveDateTime::parse_from_str(key.trim_end_matches('Z'), "%Y%m%dT%H%M%S").ok()?.and_utc();
    Some(match &dtstart {
        DateValue::Date(_) => DateValue::Date(instant.date_naive()),
        DateValue::Utc(_) => DateValue::Utc(instant),
        DateValue::Floating(_) => DateValue::Floating(Zone::Local.to_local(instant)),
        DateValue::Zoned(_, tzid) => DateValue::Zoned(zones.resolve(tzid).to_local(instant), tzid.clone()),
    })
}

/// The occurrence's own copy, made from the series when it has none yet.
fn occurrence_index(cal: &mut Component, key: &str) -> Result<usize> {
    let zones = Zones::of(cal);
    if let Some(i) = override_index(cal, key, &zones) {
        return Ok(i);
    }
    let master = &cal.components[master_index(cal).ok_or_else(not_found)?];
    let rid = recurrence_id(master, key, &zones).ok_or_else(not_found)?;
    let length = ical::event_times(master, &zones).map(|t| t.end - t.start).unwrap_or_default();
    let mut own = master.clone();
    for name in ["RRULE", "RDATE", "EXDATE", "EXRULE", "DURATION"] {
        own.remove(name);
    }
    own.set(rid.to_property("RECURRENCE-ID"));
    own.set(rid.to_property("DTSTART"));
    own.set(rid.with_local(rid.local() + length).to_property("DTEND"));
    cal.components.push(own);
    Ok(cal.components.len() - 1)
}

/// Add the `VTIMEZONE` a zone needs, unless it's there.
fn ensure_zone(cal: &mut Component, tz: Option<chrono_tz::Tz>, year: i32) {
    let Some(tz) = tz else { return };
    if cal.children("VTIMEZONE").any(|v| v.get("TZID").is_some_and(|p| p.value.trim() == tz.name())) {
        return;
    }
    cal.components.insert(0, ical::vtimezone(tz, year));
}

fn is_meeting(ev: &Component) -> bool {
    !ical::attendee_addresses(ev).is_empty()
}

fn organized_by(ev: &Component, me: &Identity) -> bool {
    ev.get("ORGANIZER").is_none_or(|o| me.is_me(&o.address()))
}

fn all_attendees(cal: &Component) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for ev in cal.children("VEVENT") {
        for a in ical::attendee_addresses(ev) {
            if !out.iter().any(|x| x.eq_ignore_ascii_case(&a)) {
                out.push(a);
            }
        }
    }
    out
}

/// An event of an object as Tokushi shows it.
fn remote(cal: &Component, ev: &Component, remote_id: &str, etag: Option<String>, me: &Identity) -> Result<RemoteEvent> {
    let zones = Zones::of(cal);
    let times = ical::event_times(ev, &zones).ok_or_else(|| invalid("The event has no start"))?;
    let mut e = ical::read_event(ev, &times, me);
    let (uid, key) = ical::split_occurrence(remote_id);
    e.remote_id = remote_id.to_string();
    e.change_key = etag;
    e.kind = if key.is_some() {
        EventKind::Exception
    } else if ev.get("RRULE").is_some() || ev.get("RDATE").is_some() {
        EventKind::SeriesMaster
    } else {
        EventKind::Single
    };
    if key.is_some() && master_index(cal).is_some() || e.kind == EventKind::SeriesMaster {
        e.series_id = Some(uid.to_string());
    }
    Ok(e)
}

/// Text fields copied to a series' own occurrences when they matched the series.
const SHARED: &[&str] = &["SUMMARY", "LOCATION", "DESCRIPTION", "X-ALT-DESC", "CLASS", "CATEGORIES", "TRANSP", "X-MICROSOFT-CDO-BUSYSTATUS"];

impl CalDavCalendar {
    pub fn new(account: &Account, credentials: Arc<dyn CredentialSource>, mail: Arc<dyn MailProvider>) -> Self {
        let (starts, configured) = discover::start_urls(account);
        Self {
            dav: Dav::new(&account.config.username, credentials),
            starts,
            configured,
            me: Identity::new(&account.display_name, &account.email),
            mail,
            state: Mutex::new(State::default()),
        }
    }

    fn identity(&self, found: &Discovery) -> Identity {
        let mut me = self.me.clone();
        for a in &found.addresses {
            me.add(a);
        }
        me
    }

    /// What discovery found (once), or found again with the calendars
    /// listed afresh (`refresh`).
    async fn discovery(&self, refresh: bool) -> Result<Discovery> {
        let cached = self.state.lock().unwrap().found.clone();
        let found = match cached {
            Some(found) if !refresh => return Ok(found),
            Some(mut found) => match self.relist(&found).await {
                Ok(calendars) => {
                    found.calendars = calendars;
                    found
                }
                Err(e) if mail_error_kind(&e) == Some(ErrorKind::NotFound) => {
                    discover::discover(&self.dav, &self.starts, self.configured).await?
                }
                Err(e) => return Err(e),
            },
            None => discover::discover(&self.dav, &self.starts, self.configured).await?,
        };
        tracing::debug!(calendars = found.calendars.len(), auto_schedule = found.auto_schedule, "CalDAV calendars");
        self.state.lock().unwrap().found = Some(found.clone());
        Ok(found)
    }

    /// The calendars again: the homes' listings, plus calendars given one by one.
    async fn relist(&self, found: &Discovery) -> Result<Vec<CalendarInfo>> {
        let mut calendars = if found.homes.is_empty() {
            Vec::new()
        } else {
            discover::list_homes(&self.dav, &found.homes).await?
        };
        for c in &found.calendars {
            let in_a_home = found.homes.iter().any(|h| c.url.as_str().starts_with(h.as_str()));
            if calendars.iter().any(|x| x.id == c.id) || in_a_home {
                continue;
            }
            match self.dav.propfind(&c.url, 0, discover::LIST_PROPS).await {
                Ok((base, responses)) => {
                    calendars.extend(responses.iter().find_map(|r| discover::calendar_info(&base, r)));
                }
                Err(e) if is_auth(&e) => return Err(e),
                Err(e) => {
                    tracing::debug!(calendar = %c.name, error = %format!("{e:#}"), "couldn't refresh a calendar");
                    calendars.push(c.clone());
                }
            }
        }
        Ok(calendars)
    }

    async fn calendar(&self, id: &str) -> Result<CalendarInfo> {
        let found = self.discovery(false).await?;
        if let Some(c) = found.calendars.iter().find(|c| c.id == id) {
            return Ok(c.clone());
        }
        let found = self.discovery(true).await?;
        found
            .calendars
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(|| anyhow!(MailError::NotFound("That calendar isn't on the server any more".into())))
    }

    async fn version(&self, url: &Url) -> Result<Option<String>> {
        match self.dav.propfind(url, 0, "<CS:getctag/><D:sync-token/>").await {
            Ok((_, responses)) => Ok(responses.first().and_then(|r| r.text(CS, "getctag").or_else(|| r.text(DAV, "sync-token")))),
            Err(e) if is_auth(&e) => Err(e),
            Err(_) => Ok(None),
        }
    }

    /// The objects with events in the window (with their data).
    async fn fetch_window(&self, url: &Url, window: SyncWindow) -> Result<Vec<Resource>> {
        let body = format!(
            r#"<?xml version="1.0" encoding="utf-8"?><C:calendar-query xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav"><D:prop><D:getetag/><C:calendar-data/></D:prop><C:filter><C:comp-filter name="VCALENDAR"><C:comp-filter name="VEVENT"><C:time-range start="{}" end="{}"/></C:comp-filter></C:comp-filter></C:filter></C:calendar-query>"#,
            stamp(window.start),
            stamp(window.end)
        );
        let responses = match self.dav.report(url, 1, body).await {
            Ok((responses, _)) => responses,
            Err(e) if is_auth(&e) => return Err(e),
            Err(e) => {
                // Some servers can't search by time: list everything instead.
                tracing::debug!(error = %format!("{e:#}"), "calendar-query failed; listing the whole calendar");
                let (base, listed) = self.dav.propfind(url, 1, "<D:getetag/><D:resourcetype/>").await?;
                let hrefs: Vec<String> = listed
                    .iter()
                    .filter(|r| !crate::dav::same_collection(&r.href, base.as_str()))
                    .filter(|r| r.prop(DAV, "resourcetype").is_none_or(|t| t.child(DAV, "collection").is_none()))
                    .map(|r| r.href.clone())
                    .collect();
                return self.multiget(url, &hrefs).await;
            }
        };
        let mut resources = Vec::new();
        let mut missing = Vec::new();
        for r in responses {
            if r.status.is_some_and(|s| s >= 300) {
                continue;
            }
            match r.prop(CALDAV, "calendar-data").map(|d| d.text.clone()).filter(|d| !d.trim().is_empty()) {
                Some(data) => resources.push(Resource { href: self.absolute(url, &r.href), etag: r.text(DAV, "getetag"), data }),
                None => missing.push(r.href.clone()),
            }
        }
        if !missing.is_empty() {
            resources.extend(self.multiget(url, &missing).await?);
        }
        Ok(resources)
    }

    fn absolute(&self, base: &Url, href: &str) -> String {
        base.join(href).map(|u| u.to_string()).unwrap_or_else(|_| href.to_string())
    }

    async fn multiget(&self, url: &Url, hrefs: &[String]) -> Result<Vec<Resource>> {
        let mut out = Vec::new();
        for chunk in hrefs.chunks(MULTIGET_BATCH) {
            let list: String = chunk.iter().map(|h| format!("<D:href>{}</D:href>", xml::escape(h))).collect();
            let body = format!(
                r#"<?xml version="1.0" encoding="utf-8"?><C:calendar-multiget xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav"><D:prop><D:getetag/><C:calendar-data/></D:prop>{list}</C:calendar-multiget>"#
            );
            match self.dav.report(url, 1, body).await {
                Ok((responses, _)) => out.extend(responses.into_iter().filter_map(|r: DavResponse| {
                    let data = r.prop(CALDAV, "calendar-data")?.text.clone();
                    Some(Resource { href: self.absolute(url, &r.href), etag: r.text(DAV, "getetag"), data })
                })),
                Err(e) if is_auth(&e) => return Err(e),
                Err(e) => {
                    // No multiget either: one at a time.
                    tracing::debug!(error = %format!("{e:#}"), "calendar-multiget failed; fetching objects one by one");
                    for href in chunk {
                        let Ok(target) = url.join(href) else { continue };
                        match self.dav.get(&target).await {
                            Ok(reply) => out.push(Resource { href: target.to_string(), etag: reply.etag(), data: reply.body }),
                            Err(e) if is_auth(&e) => return Err(e),
                            Err(e) => tracing::debug!(%href, error = %format!("{e:#}"), "couldn't fetch a calendar object"),
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    /// Where the object with this UID is, by asking the server.
    async fn find_uid(&self, calendar: &Url, uid: &str) -> Result<Option<Url>> {
        let body = format!(
            r#"<?xml version="1.0" encoding="utf-8"?><C:calendar-query xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav"><D:prop><D:getetag/></D:prop><C:filter><C:comp-filter name="VCALENDAR"><C:comp-filter name="VEVENT"><C:prop-filter name="UID"><C:text-match collation="i;octet">{}</C:text-match></C:prop-filter></C:comp-filter></C:comp-filter></C:filter></C:calendar-query>"#,
            xml::escape(uid)
        );
        match self.dav.report(calendar, 1, body).await {
            Ok((responses, _)) => {
                Ok(responses.iter().find(|r| r.status.is_none_or(|s| s < 300)).and_then(|r| calendar.join(&r.href).ok()))
            }
            Err(e) if is_auth(&e) => Err(e),
            Err(_) => {
                // Many servers name objects after their UID.
                let guess = child_url(calendar, &format!("{uid}.ics"))?;
                Ok(self.dav.get(&guess).await.ok().map(|_| guess))
            }
        }
    }

    /// Fetch the object an event (by UID) is in.
    async fn object(&self, calendar_id: &str, uid: &str) -> Result<Object> {
        let info = self.calendar(calendar_id).await?;
        let stored = self.state.lock().unwrap().index.get(calendar_id).and_then(|i| i.get(uid)).cloned();
        let url = match &stored {
            Some(s) => Url::parse(&s.href)?,
            None => self.find_uid(&info.url, uid).await?.ok_or_else(not_found)?,
        };
        let reply = match self.dav.get(&url).await {
            Ok(r) => r,
            Err(e) if stored.is_some() && mail_error_kind(&e) == Some(ErrorKind::NotFound) => {
                let url = self.find_uid(&info.url, uid).await?.ok_or_else(not_found)?;
                self.dav.get(&url).await?
            }
            Err(e) => return Err(e),
        };
        let etag = reply.etag();
        let cal = Component::parse(&reply.body).ok_or_else(|| invalid("The calendar server sent an event Tokushi couldn't read"))?;
        Ok(Object { url: reply.url, etag, cal })
    }

    fn remember(&self, calendar_id: &str, uid: &str, url: &Url, etag: Option<String>) {
        self.state
            .lock()
            .unwrap()
            .index
            .entry(calendar_id.to_string())
            .or_default()
            .insert(uid.to_string(), Stored { href: url.to_string(), etag });
    }

    fn forget(&self, calendar_id: &str, uid: &str) {
        if let Some(index) = self.state.lock().unwrap().index.get_mut(calendar_id) {
            index.remove(uid);
        }
    }

    /// Store a changed object (if it's still the version fetched).  Its
    /// meetings' emails are Tokushi's to send (see [`ical::take_scheduling`]).
    async fn save(&self, calendar_id: &str, uid: &str, obj: &Object, cal: &Component) -> Result<Option<String>> {
        let mut cal = cal.clone();
        let me = self.me.clone();
        for ev in cal.children_mut("VEVENT") {
            if ev.get("ORGANIZER").is_some() {
                ical::take_scheduling(ev, &me);
            }
        }
        let cal = &cal;
        let when = match &obj.etag {
            Some(tag) => Precondition::Version(tag),
            None => Precondition::Any,
        };
        let etag = self.dav.put(&obj.url, cal.to_ics(), when).await?;
        self.remember(calendar_id, uid, &obj.url, etag.clone());
        Ok(etag)
    }

    /// Email a meeting message (when the server doesn't send them).
    async fn send_itip(&self, msg: &Component, to: &[String], kind: MeetingMail, event: &RemoteEvent, comment: &str, me: &Identity) -> Result<()> {
        if to.is_empty() {
            return Ok(());
        }
        let text = ical::meeting_mail(kind, event, &me.name, comment);
        let method = msg.get("METHOD").map(|p| p.value.trim().to_string()).unwrap_or_else(|| "REQUEST".into());
        let out = OutgoingMessage {
            from_name: me.name.clone(),
            from_address: me.address().to_string(),
            to_address: to.join(", "),
            subject: text.subject,
            body_html: Some(text.html),
            body_text: text.text,
            calendar: Some(CalendarPart { method, ics: msg.to_ics() }),
            ..OutgoingMessage::default()
        };
        self.mail
            .send(&out, None)
            .await
            .context("Saved in the calendar, but the meeting email couldn't be sent")
    }
}

#[async_trait]
impl CalendarProvider for CalDavCalendar {
    async fn list_calendars(&self) -> Result<Vec<RemoteCalendar>> {
        let found = self.discovery(true).await?;
        let default_id = found
            .default_id
            .clone()
            .filter(|id| found.calendars.iter().any(|c| &c.id == id && c.can_edit))
            .or_else(|| found.calendars.iter().find(|c| c.can_edit).map(|c| c.id.clone()));
        Ok(found
            .calendars
            .iter()
            .map(|c| RemoteCalendar {
                id:              c.id.clone(),
                name:            c.name.clone(),
                color:           c.color.clone(),
                can_edit:        c.can_edit,
                is_default:      default_id.as_ref() == Some(&c.id),
                owner:           None,
                online_meetings: false,
            })
            .collect())
    }

    async fn sync_calendar(&self, req: CalendarSyncRequest<'_>, sink: &mut dyn CalendarSink) -> Result<serde_json::Value> {
        let info = self.calendar(req.calendar_id).await?;
        let found = self.discovery(false).await?;
        let me = self.identity(&found);
        let cursor: Cursor = req.cursor.and_then(|c| serde_json::from_value(c).ok()).unwrap_or_default();
        let window = (req.window.start.timestamp(), req.window.end.timestamp());
        let version = self.version(&info.url).await?;
        if version.is_some() && version == cursor.version && cursor.window == window {
            self.state.lock().unwrap().index.insert(info.id.clone(), cursor.index.clone());
            return Ok(serde_json::to_value(&cursor)?);
        }
        let resources = self.fetch_window(&info.url, req.window).await?;
        let mut index = HashMap::new();
        let mut batch = Vec::new();
        for res in resources {
            let Some(cal) = Component::parse(&res.data) else {
                tracing::debug!(href = %res.href, "unreadable calendar object");
                continue;
            };
            for (uid, events) in events_in(&cal, res.etag.as_deref(), req.window, &me) {
                index.insert(uid, Stored { href: res.href.clone(), etag: res.etag.clone() });
                batch.extend(events);
            }
            if batch.len() >= UPSERT_BATCH {
                sink.upsert(std::mem::take(&mut batch)).await?;
            }
        }
        if !batch.is_empty() {
            sink.upsert(batch).await?;
        }
        sink.remove_unseen().await?;
        self.state.lock().unwrap().index.insert(info.id.clone(), index.clone());
        Ok(serde_json::to_value(Cursor { version, window, index })?)
    }

    async fn event_body(&self, calendar_id: &str, remote_id: &str) -> Result<String> {
        let (uid, key) = ical::split_occurrence(remote_id);
        let obj = self.object(calendar_id, uid).await?;
        let zones = Zones::of(&obj.cal);
        let index = key.and_then(|k| override_index(&obj.cal, k, &zones)).or_else(|| master_index(&obj.cal));
        Ok(index.map(|i| ical::body_html(&obj.cal.components[i])).unwrap_or_default())
    }

    async fn series(&self, calendar_id: &str, series_id: &str) -> Result<RemoteSeries> {
        let obj = self.object(calendar_id, series_id).await?;
        let master = &obj.cal.components[master_index(&obj.cal).ok_or_else(not_found)?];
        let zones = Zones::of(&obj.cal);
        let times = ical::event_times(master, &zones).ok_or_else(not_found)?;
        let dtstart = master.get("DTSTART").and_then(DateValue::parse).ok_or_else(not_found)?;
        let recurrence = master.get("RRULE").and_then(|r| ical::recurrence_from_rrule(&r.value, &dtstart, &zones));
        Ok(RemoteSeries { start: times.start, end: times.end, recurrence })
    }

    async fn create_event(&self, calendar_id: &str, input: &EventInput) -> Result<RemoteEvent> {
        let info = self.calendar(calendar_id).await?;
        let found = self.discovery(false).await?;
        let me = self.identity(&found);
        let now = Utc::now();
        let uid = uuid::Uuid::new_v4().to_string();
        let (start, end, tz) = ical::input_times(input).map_err(invalid)?;
        let mut ev = ical::new_event(&uid, now);
        ical::apply_input(&mut ev, input, &start, &end);
        if let Some(rec) = &input.recurrence {
            ev.set(Property::new("RRULE", ical::rrule_text(rec, &start, &Zones::default())));
        }
        if let Some(people) = &input.attendees {
            ical::set_attendees(&mut ev, people, &me);
        }
        if is_meeting(&ev) {
            ical::take_scheduling(&mut ev, &me);
        }
        let mut cal = ical::new_calendar();
        cal.components.push(ev);
        ensure_zone(&mut cal, tz, start.local().year());
        let url = child_url(&info.url, &format!("{uid}.ics"))?;
        let etag = self.dav.put(&url, cal.to_ics(), Precondition::New).await?;
        self.remember(calendar_id, &uid, &url, etag.clone());
        let ev = &cal.components[master_index(&cal).ok_or_else(not_found)?];
        let created = remote(&cal, ev, &uid, etag, &me)?;
        if is_meeting(ev) {
            let msg = ical::itip_request(&cal);
            self.send_itip(&msg, &ical::attendee_addresses(ev), MeetingMail::Invitation, &created, "", &me).await?;
        }
        Ok(created)
    }

    async fn update_event(&self, calendar_id: &str, remote_id: &str, input: &EventInput) -> Result<RemoteEvent> {
        let found = self.discovery(false).await?;
        let me = self.identity(&found);
        let now = Utc::now();
        let (uid, key) = ical::split_occurrence(remote_id);
        let obj = self.object(calendar_id, uid).await?;
        let mut cal = obj.cal.clone();
        let (start, end, tz) = ical::input_times(input).map_err(invalid)?;
        let invited_before = all_attendees(&cal);
        let target = match key {
            Some(key) => occurrence_index(&mut cal, key)?,
            None => master_index(&cal).ok_or_else(not_found)?,
        };
        let old = cal.components[target].clone();
        {
            let ev = &mut cal.components[target];
            ical::apply_input(ev, input, &start, &end);
            if let Some(people) = &input.attendees {
                ical::set_attendees(ev, people, &me);
            }
        }
        ensure_zone(&mut cal, tz, start.local().year());
        if key.is_none() {
            let zones = Zones::of(&cal);
            if let Some(rec) = &input.recurrence {
                cal.components[target].set(Property::new("RRULE", ical::rrule_text(rec, &start, &zones)));
            }
            let new = cal.components[target].clone();
            let retimed = old.get("DTSTART") != new.get("DTSTART") || old.get("RRULE") != new.get("RRULE");
            if retimed && new.get("RRULE").is_some() {
                // A new time or pattern: the old exceptions no longer fit.
                cal.components[target].remove("EXDATE");
                cal.components.retain(|c| c.name != "VEVENT" || c.get("RECURRENCE-ID").is_none());
            } else {
                for o in cal.components.iter_mut().filter(|c| c.name == "VEVENT" && c.get("RECURRENCE-ID").is_some()) {
                    for name in SHARED {
                        let before: Vec<&Property> = old.all(name).collect();
                        let theirs: Vec<&Property> = o.all(name).collect();
                        if before == theirs {
                            o.remove(name);
                            for p in new.all(name) {
                                o.push(p.clone());
                            }
                        }
                    }
                    if let Some(people) = &input.attendees {
                        ical::set_attendees(o, people, &me);
                    }
                }
            }
        }
        let target = match key {
            Some(k) => override_index(&cal, k, &Zones::of(&cal)).unwrap_or(target),
            None => master_index(&cal).unwrap_or(target),
        };
        let meeting = is_meeting(&cal.components[target]) || !invited_before.is_empty();
        ical::touch(&mut cal.components[target], meeting, now);
        let etag = self.save(calendar_id, uid, &obj, &cal).await?;
        let ev = &cal.components[target];
        let updated = remote(&cal, ev, remote_id, etag, &me)?;
        if meeting && organized_by(ev, &me) {
            let invited = all_attendees(&cal);
            let removed: Vec<String> =
                invited_before.into_iter().filter(|a| !invited.iter().any(|x| x.eq_ignore_ascii_case(a))).collect();
            if !invited.is_empty() {
                self.send_itip(&ical::itip_request(&cal), &invited, MeetingMail::Update, &updated, "", &me).await?;
            }
            if !removed.is_empty() {
                let zones = Zones::of(&obj.cal);
                let rid = key.and_then(|k| master_index(&obj.cal).and_then(|m| recurrence_id(&obj.cal.components[m], k, &zones)));
                if let Some(msg) = ical::itip_cancel(&obj.cal, rid.as_ref(), Some(&removed), "", now) {
                    self.send_itip(&msg, &removed, MeetingMail::Cancellation, &updated, "", &me).await?;
                }
            }
        }
        Ok(updated)
    }

    async fn delete_event(&self, calendar_id: &str, remote_id: &str) -> Result<()> {
        let (uid, key) = ical::split_occurrence(remote_id);
        let obj = self.object(calendar_id, uid).await?;
        let Some(key) = key else {
            self.dav.delete(&obj.url, obj.etag.as_deref()).await?;
            self.forget(calendar_id, uid);
            return Ok(());
        };
        let mut cal = obj.cal.clone();
        let zones = Zones::of(&cal);
        if let Some(i) = override_index(&cal, key, &zones) {
            cal.components.remove(i);
        }
        match master_index(&cal) {
            Some(m) => {
                let rid = recurrence_id(&cal.components[m], key, &zones).ok_or_else(not_found)?;
                let meeting = is_meeting(&cal.components[m]);
                let master = &mut cal.components[m];
                master.push(rid.to_property("EXDATE"));
                ical::touch(master, meeting, Utc::now());
            }
            None if cal.children("VEVENT").next().is_none() => {
                self.dav.delete(&obj.url, obj.etag.as_deref()).await?;
                self.forget(calendar_id, uid);
                return Ok(());
            }
            None => {}
        }
        self.save(calendar_id, uid, &obj, &cal).await?;
        Ok(())
    }

    async fn update_personal(&self, calendar_id: &str, remote_id: &str, input: &EventInput) -> Result<RemoteEvent> {
        let found = self.discovery(false).await?;
        let me = self.identity(&found);
        let (uid, key) = ical::split_occurrence(remote_id);
        let obj = self.object(calendar_id, uid).await?;
        let mut cal = obj.cal.clone();
        let target = match key {
            Some(key) => occurrence_index(&mut cal, key)?,
            None => master_index(&cal).ok_or_else(not_found)?,
        };
        let all_day = cal.components[target].get("DTSTART").and_then(DateValue::parse).is_some_and(|v| v.is_date());
        ical::apply_personal(&mut cal.components[target], input, all_day);
        ical::touch(&mut cal.components[target], false, Utc::now());
        let etag = self.save(calendar_id, uid, &obj, &cal).await?;
        remote(&cal, &cal.components[target], remote_id, etag, &me)
    }

    async fn set_recurrence(
        &self,
        calendar_id: &str,
        series_id: &str,
        recurrence: &Recurrence,
        _first_date: NaiveDate,
        _time_zone: Option<&str>,
    ) -> Result<()> {
        let found = self.discovery(false).await?;
        let me = self.identity(&found);
        let obj = self.object(calendar_id, series_id).await?;
        let mut cal = obj.cal.clone();
        let zones = Zones::of(&cal);
        let m = master_index(&cal).ok_or_else(not_found)?;
        let dtstart = cal.components[m].get("DTSTART").and_then(DateValue::parse).ok_or_else(not_found)?;
        cal.components[m].set(Property::new("RRULE", ical::rrule_text(recurrence, &dtstart, &zones)));
        if let Some(until) = recurrence.until.as_deref().and_then(|u| NaiveDate::parse_from_str(u, "%Y-%m-%d").ok()) {
            // Occurrences after the new end go too.
            let zone = zones.zone_of(&dtstart);
            cal.components.retain(|c| {
                let rid = c.get("RECURRENCE-ID").and_then(DateValue::parse);
                rid.is_none_or(|r| match &r {
                    DateValue::Date(d) => *d <= until,
                    other => zone.to_local(zones.instant(other)).date() <= until,
                })
            });
        }
        let meeting = is_meeting(&cal.components[m]);
        ical::touch(&mut cal.components[m], meeting, Utc::now());
        let etag = self.save(calendar_id, series_id, &obj, &cal).await?;
        let master = &cal.components[m];
        if meeting && organized_by(master, &me) {
            let updated = remote(&cal, master, series_id, etag, &me)?;
            self.send_itip(&ical::itip_request(&cal), &all_attendees(&cal), MeetingMail::Update, &updated, "", &me).await?;
        }
        Ok(())
    }

    async fn respond(&self, calendar_id: &str, remote_id: &str, rsvp: &RsvpInput) -> Result<()> {
        let found = self.discovery(false).await?;
        let me = self.identity(&found);
        let now = Utc::now();
        let answer = ical::rsvp_partstat(rsvp.response);
        let (uid, key) = ical::split_occurrence(remote_id);
        let obj = self.object(calendar_id, uid).await?;
        let mut cal = obj.cal.clone();
        let target = match key {
            Some(key) => occurrence_index(&mut cal, key)?,
            None => master_index(&cal).ok_or_else(not_found)?,
        };
        for (i, ev) in cal.components.iter_mut().enumerate() {
            // The whole series: every occurrence's own copy too.
            if i == target || key.is_none() && ev.name == "VEVENT" {
                ical::set_partstat(ev, &me, answer);
                ical::touch(ev, false, now);
            }
        }
        let etag = self.save(calendar_id, uid, &obj, &cal).await?;
        let ev = &cal.components[target];
        let organizer = ev.get("ORGANIZER").map(Property::address).unwrap_or_default();
        if rsvp.send && !organizer.is_empty() && !me.is_me(&organizer) {
            let parse = |s: &Option<String>| s.as_deref().and_then(|t| DateTime::parse_from_rfc3339(t).ok()).map(|t| DateValue::Utc(t.to_utc()));
            let proposed = parse(&rsvp.proposed_start).zip(parse(&rsvp.proposed_end));
            let kind = if proposed.is_some() { MeetingMail::Proposal(rsvp.response) } else { MeetingMail::Answer(rsvp.response) };
            let msg = ical::itip_reply(&cal, ev, &me, answer, &rsvp.comment, proposed, now);
            let event = remote(&cal, ev, remote_id, etag, &me)?;
            self.send_itip(&msg, &[organizer], kind, &event, &rsvp.comment, &me).await?;
        }
        Ok(())
    }

    fn answers_by_email(&self) -> bool {
        true
    }

    async fn add_invitation(&self, calendar_id: &str, ics: &str, rsvp: &RsvpInput) -> Result<()> {
        let info = self.calendar(calendar_id).await?;
        let found = self.discovery(false).await?;
        let me = self.identity(&found);
        let now = Utc::now();
        let invite = Component::parse(ics).ok_or_else(|| invalid("The invitation couldn't be read"))?;
        let first = invite.children("VEVENT").find(|e| e.get("RECURRENCE-ID").is_none()).or_else(|| invite.children("VEVENT").next());
        let first = first.ok_or_else(|| invalid("The invitation has no event"))?;
        let uid = first.get("UID").map(|p| p.value.trim().to_string()).ok_or_else(|| invalid("The invitation has no id"))?;
        let answer = ical::rsvp_partstat(rsvp.response);

        let existing = self.find_uid(&info.url, &uid).await.unwrap_or(None);
        let (url, etag, mut cal) = match existing {
            Some(url) => {
                let reply = self.dav.get(&url).await?;
                let etag = reply.etag();
                let cal = Component::parse(&reply.body).ok_or_else(|| invalid("The calendar server sent an event Tokushi couldn't read"))?;
                (reply.url, etag, Some(cal))
            }
            None => (child_url(&info.url, &format!("{}.ics", uuid::Uuid::new_v4()))?, None, None),
        };
        let had_copy = cal.is_some();
        let mut copy = cal.take().unwrap_or_else(|| {
            let mut c = ical::new_calendar();
            c.components.extend(invite.components.iter().filter(|c| c.name == "VTIMEZONE" || c.name == "VEVENT").cloned());
            c
        });
        for ev in copy.children_mut("VEVENT") {
            ical::set_partstat(ev, &me, answer);
            ical::take_scheduling(ev, &me);
        }
        match (rsvp.response, had_copy) {
            (tokushi_core::calendar::Rsvp::Decline, true) => self.dav.delete(&url, etag.as_deref()).await?,
            (tokushi_core::calendar::Rsvp::Decline, false) => {}
            (_, _) => {
                let when = match (&etag, had_copy) {
                    (Some(t), _) => Precondition::Version(t),
                    (None, true) => Precondition::Any,
                    (None, false) => Precondition::New,
                };
                let new_etag = self.dav.put(&url, copy.to_ics(), when).await?;
                self.remember(calendar_id, &uid, &url, new_etag);
            }
        }
        let organizer = first.get("ORGANIZER").map(Property::address).unwrap_or_default();
        if rsvp.send && !organizer.is_empty() && !me.is_me(&organizer) {
            let parse = |s: &Option<String>| s.as_deref().and_then(|t| DateTime::parse_from_rfc3339(t).ok()).map(|t| DateValue::Utc(t.to_utc()));
            let proposed = parse(&rsvp.proposed_start).zip(parse(&rsvp.proposed_end));
            let kind = if proposed.is_some() { MeetingMail::Proposal(rsvp.response) } else { MeetingMail::Answer(rsvp.response) };
            let msg = ical::itip_reply(&invite, first, &me, answer, &rsvp.comment, proposed, now);
            let event = remote(&invite, first, &uid, None, &me)?;
            self.send_itip(&msg, &[organizer], kind, &event, &rsvp.comment, &me).await?;
        }
        Ok(())
    }

    async fn apply_reply(&self, calendar_id: &str, ics: &str) -> Result<bool> {
        let found = self.discovery(false).await?;
        let me = self.identity(&found);
        let Some(reply) = Component::parse(ics) else { return Ok(false) };
        if reply.get("METHOD").is_none_or(|m| !m.value.trim().eq_ignore_ascii_case("REPLY")) {
            return Ok(false);
        }
        let Some(ev) = reply.children("VEVENT").next() else { return Ok(false) };
        let Some(uid) = ev.get("UID").map(|p| p.value.trim().to_string()) else { return Ok(false) };
        let Some(who) = ev.get("ATTENDEE") else { return Ok(false) };
        let (address, answer) = (who.address(), who.param("PARTSTAT").unwrap_or("NEEDS-ACTION").to_ascii_uppercase());
        let key = ev.get("RECURRENCE-ID").and_then(DateValue::parse).map(|r| ical::recurrence_key(&r, &Zones::of(&reply)));
        let obj = match self.object(calendar_id, &uid).await {
            Ok(obj) => obj,
            Err(e) if mail_error_kind(&e) == Some(ErrorKind::NotFound) => return Ok(false),
            Err(e) => return Err(e),
        };
        let mut cal = obj.cal.clone();
        let target = match &key {
            Some(k) => occurrence_index(&mut cal, k)?,
            None => master_index(&cal).ok_or_else(not_found)?,
        };
        let ev = &mut cal.components[target];
        if !organized_by(ev, &me) {
            return Ok(false);
        }
        let Some(p) = ev.properties.iter_mut().find(|p| p.name == "ATTENDEE" && p.address().eq_ignore_ascii_case(&address)) else {
            return Ok(false);
        };
        if p.param("PARTSTAT").is_some_and(|s| s.eq_ignore_ascii_case(&answer)) {
            return Ok(false);
        }
        p.set_param("PARTSTAT", answer);
        p.remove_param("RSVP");
        ical::touch(ev, false, Utc::now());
        self.save(calendar_id, &uid, &obj, &cal).await?;
        Ok(true)
    }

    async fn cancel_event(&self, calendar_id: &str, remote_id: &str, comment: &str) -> Result<()> {
        let found = self.discovery(false).await?;
        let me = self.identity(&found);
        let (uid, key) = ical::split_occurrence(remote_id);
        let obj = self.object(calendar_id, uid).await?;
        let zones = Zones::of(&obj.cal);
        let target = key.and_then(|k| override_index(&obj.cal, k, &zones)).or_else(|| master_index(&obj.cal));
        if let Some(t) = target {
            let ev = &obj.cal.components[t];
            let people = ical::attendee_addresses(ev);
            if organized_by(ev, &me) && !people.is_empty() {
                let rid = key.and_then(|k| master_index(&obj.cal).and_then(|m| recurrence_id(&obj.cal.components[m], k, &zones)));
                if let Some(msg) = ical::itip_cancel(&obj.cal, rid.as_ref(), None, comment, Utc::now()) {
                    let mut event = remote(&obj.cal, ev, remote_id, None, &me)?;
                    if let Some(r) = &rid {
                        // One occurrence: say when that one was.
                        let length = event.end - event.start;
                        event.start = zones.instant(r);
                        event.end = event.start + length;
                    }
                    self.send_itip(&msg, &people, MeetingMail::Cancellation, &event, comment, &me).await?;
                }
                // A server that schedules would tell the attendees again when it's
                // deleted, unless the meeting says its emails are Tokushi's.
                let unmarked = obj.cal.children("VEVENT").any(|e| {
                    e.all("ATTENDEE").any(|a| a.param("SCHEDULE-AGENT").is_none_or(|v| !v.eq_ignore_ascii_case("CLIENT")))
                });
                if key.is_none() && found.auto_schedule && unmarked {
                    self.save(calendar_id, uid, &obj, &obj.cal).await?;
                }
            }
        }
        self.delete_event(calendar_id, remote_id).await
    }

    async fn free_busy(&self, addresses: &[String], start: DateTime<Utc>, end: DateTime<Utc>) -> Result<Vec<FreeBusy>> {
        let found = self.discovery(false).await?;
        let Some(outbox) = found.outbox.clone().filter(|_| found.auto_schedule) else { return Ok(Vec::new()) };
        let me = self.identity(&found);
        let mut fb = Component::new("VFREEBUSY");
        fb.push(Property::new("UID", uuid::Uuid::new_v4().to_string()));
        fb.push(Property::new("DTSTAMP", ical::utc_stamp(Utc::now())));
        fb.push(Property::new("DTSTART", stamp(start)));
        fb.push(Property::new("DTEND", stamp(end)));
        fb.push(Property::new("ORGANIZER", format!("mailto:{}", me.address())));
        for a in addresses {
            fb.push(Property::new("ATTENDEE", format!("mailto:{a}")));
        }
        let mut cal = ical::new_calendar();
        cal.push(Property::new("METHOD", "REQUEST"));
        cal.components.push(fb);
        match self.dav.post(&outbox, "text/calendar; charset=utf-8", cal.to_ics(), &[]).await {
            Ok(body) => Ok(parse_schedule_response(&body, addresses)),
            Err(e) if is_auth(&e) => Err(e),
            Err(e) => {
                // Free / busy is a nicety: the scheduling assistant does without.
                tracing::debug!(error = %format!("{e:#}"), "free/busy question failed");
                Ok(Vec::new())
            }
        }
    }

    async fn create_calendar(&self, name: &str) -> Result<RemoteCalendar> {
        let found = self.discovery(false).await?;
        let home = found.homes.first().cloned().ok_or_else(|| invalid("This calendar server doesn't let Tokushi add calendars"))?;
        let url = child_url(&home, &format!("{}/", uuid::Uuid::new_v4()))?;
        self.dav.mkcalendar(&url, name).await?;
        self.discovery(true).await?;
        Ok(RemoteCalendar {
            id: url.path().to_string(),
            name: name.to_string(),
            color: None,
            can_edit: true,
            is_default: false,
            owner: None,
            online_meetings: false,
        })
    }

    async fn rename_calendar(&self, calendar_id: &str, name: &str) -> Result<()> {
        let info = self.calendar(calendar_id).await?;
        self.dav.rename(&info.url, name).await
    }

    async fn delete_calendar(&self, calendar_id: &str) -> Result<()> {
        let info = self.calendar(calendar_id).await?;
        self.dav.delete(&info.url, None).await?;
        self.state.lock().unwrap().index.remove(calendar_id);
        Ok(())
    }
}

/// Busy times from a scheduling outbox's reply (RFC 6638).
fn parse_schedule_response(body: &str, addresses: &[String]) -> Vec<FreeBusy> {
    let Ok(root) = xml::parse(body) else { return Vec::new() };
    let mut out: Vec<FreeBusy> = Vec::new();
    for r in root.children_named(CALDAV, "response") {
        let recipient = r.find(DAV, "href").map(|h| h.trimmed().trim_start_matches("mailto:").to_string()).unwrap_or_default();
        let status = r.child(CALDAV, "request-status").map(|s| s.trimmed().to_string()).unwrap_or_default();
        let address = addresses.iter().find(|a| a.eq_ignore_ascii_case(&recipient)).cloned().unwrap_or(recipient);
        if !status.starts_with('2') {
            out.push(FreeBusy { address, busy: Vec::new(), error: Some("Their calendar isn't shared".into()) });
            continue;
        }
        let mut busy = Vec::new();
        if let Some(cal) = r.child(CALDAV, "calendar-data").and_then(|d| Component::parse(&d.text)) {
            for fb in cal.children("VFREEBUSY") {
                for p in fb.all("FREEBUSY") {
                    let status = match p.param("FBTYPE").unwrap_or("BUSY").to_ascii_uppercase().as_str() {
                        "FREE" => continue,
                        "BUSY-TENTATIVE" => ShowAs::Tentative,
                        "BUSY-UNAVAILABLE" => ShowAs::Away,
                        _ => ShowAs::Busy,
                    };
                    for period in p.value.split(',') {
                        let Some((from, to)) = period.split_once('/') else { continue };
                        let Some(DateValue::Utc(s)) = DateValue::parse(&Property::new("X", from.trim())) else { continue };
                        let e = match DateValue::parse(&Property::new("X", to.trim())) {
                            Some(DateValue::Utc(e)) => e,
                            _ => match ical::parse_duration(to) {
                                Some(d) => s + d,
                                None => continue,
                            },
                        };
                        busy.push(BusySlot { start: tokushi_core::store::utc_text(s), end: tokushi_core::store::utc_text(e), status });
                    }
                }
            }
        }
        out.push(FreeBusy { address, busy, error: None });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn occurrence_copies_and_recurrence_ids() {
        let ics = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:s\nDTSTART;TZID=Europe/Berlin:20261201T090000\nDTEND;TZID=Europe/Berlin:20261201T100000\n\
                   RRULE:FREQ=DAILY\nEXDATE;TZID=Europe/Berlin:20261203T090000\nSUMMARY:S\nEND:VEVENT\nEND:VCALENDAR";
        let mut cal = Component::parse(ics).unwrap();
        let i = occurrence_index(&mut cal, "20261205T080000Z").unwrap();
        let own = &cal.components[i];
        assert_eq!(own.get("RECURRENCE-ID").unwrap().value, "20261205T090000");
        assert_eq!(own.get("RECURRENCE-ID").unwrap().param("TZID"), Some("Europe/Berlin"));
        assert_eq!(own.get("DTEND").unwrap().value, "20261205T100000");
        assert!(own.get("RRULE").is_none() && own.get("EXDATE").is_none());
        // Asking again finds the same copy.
        assert_eq!(occurrence_index(&mut cal, "20261205T080000Z").unwrap(), i);
        assert!(occurrence_index(&mut cal, "bogus").is_err());
    }

    #[test]
    fn child_urls_stay_inside_the_collection() {
        let base = Url::parse("https://h.example/cal/work").unwrap();
        assert_eq!(child_url(&base, "x.ics").unwrap().as_str(), "https://h.example/cal/work/x.ics");
    }

    #[test]
    fn reads_free_busy_replies() {
        let body = r#"<C:schedule-response xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
<C:response><C:recipient><D:href>mailto:bo@example.com</D:href></C:recipient><C:request-status>2.0;Success</C:request-status>
<C:calendar-data>BEGIN:VCALENDAR
BEGIN:VFREEBUSY
FREEBUSY;FBTYPE=BUSY:20261201T090000Z/20261201T100000Z,20261201T130000Z/PT30M
FREEBUSY;FBTYPE=BUSY-TENTATIVE:20261201T150000Z/20261201T160000Z
END:VFREEBUSY
END:VCALENDAR</C:calendar-data></C:response>
<C:response><C:recipient><D:href>mailto:x@other.org</D:href></C:recipient><C:request-status>3.7;Invalid calendar user</C:request-status></C:response>
</C:schedule-response>"#;
        let found = parse_schedule_response(body, &["Bo@example.com".into(), "x@other.org".into()]);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].address, "Bo@example.com");
        assert_eq!(found[0].busy.len(), 3);
        assert_eq!(found[0].busy[1].end, "2026-12-01T13:30:00Z");
        assert_eq!(found[0].busy[2].status, ShowAs::Tentative);
        assert!(found[1].error.is_some());
    }
}
