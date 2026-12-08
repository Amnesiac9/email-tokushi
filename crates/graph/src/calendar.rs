//! Calendars over Microsoft Graph: `/me/calendars`, and each calendar's
//! `calendarView` (occurrences of recurring events expanded by the server).
//!
//! `calendarView/delta` is only documented for the primary calendar, so every
//! sync lists the whole window; the sink skips events whose `changeKey` is
//! unchanged and drops the ones the listing no longer has.

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{json, Value};
use tokushi_core::calendar::{
    tz, Attendee, AttendeeKind, BusySlot, CalendarProvider, CalendarSink, CalendarSyncRequest, DayOfWeek, EventInput,
    EventKind, EventPerson, FreeBusy, Frequency, Recurrence, RemoteCalendar, RemoteEvent, RemoteSeries, ResponseStatus,
    Rsvp, RsvpInput, Sensitivity, ShowAs, SyncWindow, WeekOfMonth,
};
use tokushi_core::calendar::ical::meeting_link;
use tokushi_core::store::utc_text;
use tokushi_core::MailError;

use crate::client::{get, segment, url_with, GraphClient, GraphGet};
use crate::model::{EmailAddress, Page, Recipient};

const CALENDAR_SELECT: &str = "id,name,color,hexColor,canEdit,isDefaultCalendar,owner,allowedOnlineMeetingProviders";
const EVENT_SELECT: &str = "id,subject,start,end,isAllDay,originalStartTimeZone,location,showAs,sensitivity,\
    categories,organizer,attendees,responseStatus,isOrganizer,isReminderOn,reminderMinutesBeforeStart,\
    onlineMeeting,onlineMeetingUrl,isCancelled,bodyPreview,changeKey,type,seriesMasterId,hasAttachments";
/// Times in UTC (all-day events too: see [`tz::all_day_date`]).
const PREFER_UTC: &str = r#"outlook.timezone="UTC""#;
const PREFER_HTML_BODY: &str = r#"outlook.body-content-type="html""#;
const PAGE_SIZE: &str = "250";
/// Events written to the store at a time.
const BATCH: usize = 100;

pub struct GraphCalendar {
    client: GraphClient,
}

impl GraphCalendar {
    pub fn new(client: GraphClient) -> Self {
        Self { client }
    }
}

#[async_trait]
impl CalendarProvider for GraphCalendar {
    async fn list_calendars(&self) -> Result<Vec<RemoteCalendar>> {
        list_calendars(&self.client).await
    }

    async fn sync_calendar(&self, req: CalendarSyncRequest<'_>, sink: &mut dyn CalendarSink) -> Result<serde_json::Value> {
        sync_view(&self.client, req.calendar_id, req.window, sink).await
    }

    async fn event_body(&self, calendar_id: &str, remote_id: &str) -> Result<String> {
        let url = url_with(&event_path(calendar_id, remote_id), &[("$select", "body")]);
        let v = self.client.get_value(&url, &[PREFER_HTML_BODY]).await?;
        Ok(v["body"]["content"].as_str().unwrap_or_default().to_string())
    }

    async fn series(&self, calendar_id: &str, series_id: &str) -> Result<RemoteSeries> {
        let url = url_with(
            &event_path(calendar_id, series_id),
            &[("$select", "id,start,end,isAllDay,originalStartTimeZone,recurrence")],
        );
        let v = self.client.get_value(&url, &[PREFER_UTC]).await?;
        let recurrence = parse_recurrence(&v["recurrence"]);
        let event: GraphEvent = serde_json::from_value(v).context("unexpected Graph event")?;
        let e = remote_event(event).ok_or_else(|| anyhow!("the series has no start"))?;
        Ok(RemoteSeries { start: e.start, end: e.end, recurrence })
    }

    async fn create_event(&self, calendar_id: &str, event: &EventInput) -> Result<RemoteEvent> {
        let url = format!("/me/calendars/{}/events", segment(calendar_id));
        let body = event_json(event, true)?;
        let v = self.client.request(Method::POST, &url, Some(&body), &[PREFER_UTC]).await?;
        returned_event(v)
    }

    async fn update_event(&self, calendar_id: &str, remote_id: &str, event: &EventInput) -> Result<RemoteEvent> {
        let body = event_json(event, event.recurrence.is_some())?;
        let v = self.client.request(Method::PATCH, &event_path(calendar_id, remote_id), Some(&body), &[PREFER_UTC]).await?;
        returned_event(v)
    }

    async fn delete_event(&self, calendar_id: &str, remote_id: &str) -> Result<()> {
        self.client.delete(&event_path(calendar_id, remote_id)).await
    }

    async fn update_personal(&self, calendar_id: &str, remote_id: &str, event: &EventInput) -> Result<RemoteEvent> {
        let body = personal_json(event);
        let v = self.client.request(Method::PATCH, &event_path(calendar_id, remote_id), Some(&body), &[PREFER_UTC]).await?;
        returned_event(v)
    }

    async fn set_recurrence(
        &self,
        calendar_id: &str,
        series_id: &str,
        recurrence: &Recurrence,
        first_date: NaiveDate,
        time_zone: Option<&str>,
    ) -> Result<()> {
        let (zone_name, _) = graph_zone(time_zone);
        let body = json!({ "recurrence": recurrence_json(recurrence, first_date, zone_name)? });
        self.client.patch(&event_path(calendar_id, series_id), &body).await
    }

    async fn respond(&self, calendar_id: &str, remote_id: &str, rsvp: &RsvpInput) -> Result<()> {
        let action = match rsvp.response {
            Rsvp::Accept => "accept",
            Rsvp::Tentative => "tentativelyAccept",
            Rsvp::Decline => "decline",
        };
        let body = respond_json(rsvp)?;
        self.client.post(&format!("{}/{action}", event_path(calendar_id, remote_id)), &body).await.map(drop)
    }

    async fn cancel_event(&self, calendar_id: &str, remote_id: &str, comment: &str) -> Result<()> {
        let body = json!({ "comment": comment });
        self.client.post(&format!("{}/cancel", event_path(calendar_id, remote_id)), &body).await.map(drop)
    }

    async fn free_busy(&self, addresses: &[String], start: DateTime<Utc>, end: DateTime<Utc>) -> Result<Vec<FreeBusy>> {
        if addresses.is_empty() {
            return Ok(Vec::new());
        }
        let stamp = |t: DateTime<Utc>| json!({ "dateTime": t.naive_utc().format("%Y-%m-%dT%H:%M:%S").to_string(), "timeZone": "UTC" });
        let body = json!({
            "schedules": addresses,
            "startTime": stamp(start),
            "endTime": stamp(end),
            "availabilityViewInterval": 30,
        });
        let v = self.client.request(Method::POST, "/me/calendar/getSchedule", Some(&body), &[PREFER_UTC]).await?;
        Ok(parse_schedules(&v.unwrap_or_default()))
    }

    async fn search_people(&self, query: &str) -> Result<Vec<EventPerson>> {
        let url = url_with(
            "/me/people",
            &[("$search", &format!("\"{}\"", query.replace('"', ""))), ("$top", "10"), ("$select", "displayName,scoredEmailAddresses")],
        );
        let v = self.client.get_value(&url, &[]).await?;
        Ok(parse_people(&v))
    }

    async fn snooze_reminder(&self, calendar_id: &str, remote_id: &str, until: DateTime<Utc>) -> Result<()> {
        let body = json!({ "newReminderTime": {
            "dateTime": until.naive_utc().format("%Y-%m-%dT%H:%M:%S").to_string(), "timeZone": "UTC",
        }});
        self.client.post(&format!("{}/snoozeReminder", event_path(calendar_id, remote_id)), &body).await.map(drop)
    }

    async fn dismiss_reminder(&self, calendar_id: &str, remote_id: &str) -> Result<()> {
        self.client.post(&format!("{}/dismissReminder", event_path(calendar_id, remote_id)), &json!({})).await.map(drop)
    }

    async fn create_calendar(&self, name: &str) -> Result<RemoteCalendar> {
        let v = self.client.post("/me/calendars", &json!({ "name": name })).await?;
        let c: GraphCalendarInfo =
            serde_json::from_value(v.ok_or_else(|| anyhow!("empty reply creating a calendar"))?).context("unexpected Graph calendar")?;
        Ok(remote_calendar(c))
    }

    async fn rename_calendar(&self, calendar_id: &str, name: &str) -> Result<()> {
        self.client.patch(&format!("/me/calendars/{}", segment(calendar_id)), &json!({ "name": name })).await
    }

    async fn delete_calendar(&self, calendar_id: &str) -> Result<()> {
        self.client.delete(&format!("/me/calendars/{}", segment(calendar_id))).await
    }
}

fn event_path(calendar_id: &str, remote_id: &str) -> String {
    format!("/me/calendars/{}/events/{}", segment(calendar_id), segment(remote_id))
}

fn returned_event(v: Option<Value>) -> Result<RemoteEvent> {
    let v = v.ok_or_else(|| anyhow!("empty reply from Microsoft Graph"))?;
    let event: GraphEvent = serde_json::from_value(v).context("unexpected Graph event")?;
    remote_event(event).ok_or_else(|| anyhow!("the event Graph returned has no start"))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphCalendarInfo {
    id:                  String,
    #[serde(default)]
    name:                String,
    color:               Option<String>,
    hex_color:           Option<String>,
    #[serde(default)]
    can_edit:            bool,
    #[serde(default)]
    is_default_calendar: bool,
    owner:               Option<EmailAddress>,
    #[serde(default)]
    allowed_online_meeting_providers: Vec<String>,
}

pub(crate) async fn list_calendars(api: &dyn GraphGet) -> Result<Vec<RemoteCalendar>> {
    let mut url = url_with("/me/calendars", &[("$select", CALENDAR_SELECT), ("$top", "100")]);
    let mut calendars = Vec::new();
    loop {
        let page: Page<GraphCalendarInfo> = get(api, &url, &[]).await?;
        calendars.extend(page.value.into_iter().map(remote_calendar));
        match page.next_link {
            Some(next) => url = next,
            None => break,
        }
    }
    Ok(calendars)
}

fn remote_calendar(c: GraphCalendarInfo) -> RemoteCalendar {
    RemoteCalendar {
        color: calendar_color(c.hex_color.as_deref(), c.color.as_deref()),
        owner: c.owner.and_then(person),
        id: c.id,
        name: c.name,
        can_edit: c.can_edit,
        is_default: c.is_default_calendar,
        online_meetings: c.allowed_online_meeting_providers.iter().any(|p| p == TEAMS),
    }
}

/// The online meeting provider Tokushi creates (work and school accounts).
const TEAMS: &str = "teamsForBusiness";

/// `#rrggbb` from `hexColor`, else the named colour Outlook shows; `None` for "auto".
fn calendar_color(hex: Option<&str>, named: Option<&str>) -> Option<String> {
    if let Some(hex) = hex.map(str::trim).filter(|h| h.len() == 7 && h.starts_with('#')) {
        return Some(hex.to_ascii_lowercase());
    }
    let hex = match named? {
        "lightBlue" => "#4f8fd8",
        "lightGreen" => "#55a35a",
        "lightOrange" => "#e8844a",
        "lightGray" => "#8c8c8c",
        "lightYellow" => "#d4a72c",
        "lightTeal" => "#36a39d",
        "lightPink" => "#d6679c",
        "lightBrown" => "#a67a50",
        "lightRed" => "#d4524e",
        _ => return None,
    };
    Some(hex.to_string())
}

fn person(e: EmailAddress) -> Option<EventPerson> {
    let name = e.name.unwrap_or_default().trim().to_string();
    let address = e.address.unwrap_or_default().trim().to_string();
    (!name.is_empty() || !address.is_empty()).then_some(EventPerson { name, address })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DateTimeZone {
    date_time: String,
    time_zone: Option<String>,
}

impl DateTimeZone {
    fn to_utc(&self) -> Option<DateTime<Utc>> {
        let local = NaiveDateTime::parse_from_str(self.date_time.trim(), "%Y-%m-%dT%H:%M:%S%.f").ok()?;
        Some(match self.time_zone.as_deref().map(str::trim) {
            None | Some("") | Some("UTC") | Some("Etc/UTC") => local.and_utc(),
            Some(zone) => tz::to_utc(local, zone),
        })
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Location {
    display_name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct Response {
    response: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphAttendee {
    #[serde(default)]
    email_address: EmailAddress,
    #[serde(rename = "type")]
    kind:          Option<String>,
    status:        Option<Response>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OnlineMeeting {
    join_url: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphEvent {
    id:                            String,
    subject:                       Option<String>,
    start:                         Option<DateTimeZone>,
    end:                           Option<DateTimeZone>,
    #[serde(default)]
    is_all_day:                    bool,
    original_start_time_zone:      Option<String>,
    location:                      Option<Location>,
    show_as:                       Option<String>,
    sensitivity:                   Option<String>,
    #[serde(default)]
    categories:                    Vec<String>,
    organizer:                     Option<Recipient>,
    #[serde(default)]
    attendees:                     Vec<GraphAttendee>,
    response_status:               Option<Response>,
    #[serde(default)]
    is_organizer:                  bool,
    #[serde(default)]
    is_reminder_on:                bool,
    reminder_minutes_before_start: Option<i64>,
    online_meeting:                Option<OnlineMeeting>,
    online_meeting_url:            Option<String>,
    #[serde(default)]
    is_cancelled:                  bool,
    body_preview:                  Option<String>,
    change_key:                    Option<String>,
    #[serde(rename = "type")]
    kind:                          Option<String>,
    series_master_id:              Option<String>,
    #[serde(default)]
    has_attachments:               bool,
}

fn response(r: Option<&str>) -> ResponseStatus {
    match r.unwrap_or_default() {
        "organizer" => ResponseStatus::Organizer,
        "accepted" => ResponseStatus::Accepted,
        "tentativelyAccepted" => ResponseStatus::Tentative,
        "declined" => ResponseStatus::Declined,
        "notResponded" => ResponseStatus::NotResponded,
        _ => ResponseStatus::None,
    }
}

fn midnight(date: chrono::NaiveDate) -> DateTime<Utc> {
    date.and_time(NaiveTime::MIN).and_utc()
}

/// The cached form of a Graph event; `None` without a start.
/// A join link in an event's preview, unless it runs to the end of a full
/// preview (Graph cuts it at 255 characters, maybe mid-link).
fn preview_link(preview: &str) -> Option<String> {
    let url = meeting_link(preview)?;
    let cut = preview.chars().count() >= 250 && preview.trim_end().ends_with(url.as_str());
    (!cut).then_some(url)
}

fn remote_event(e: GraphEvent) -> Option<RemoteEvent> {
    let zone = e.original_start_time_zone.as_deref();
    let start = e.start.as_ref()?.to_utc()?;
    let end = e.end.as_ref().and_then(DateTimeZone::to_utc).unwrap_or(start);
    let (start, end) = if e.is_all_day {
        let first = tz::all_day_date(start, zone);
        let after = tz::all_day_date(end, zone).max(first + Duration::days(1));
        (midnight(first), midnight(after))
    } else {
        (start, end.max(start))
    };
    let non_empty = |s: Option<String>| s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let location = e.location.and_then(|l| l.display_name).unwrap_or_default().trim().to_string();
    let preview = e.body_preview.unwrap_or_default().trim().to_string();
    // Teams, else a join link in the place or the description (a Zoom meeting added by hand).
    let online_url = non_empty(e.online_meeting.and_then(|m| m.join_url))
        .or_else(|| non_empty(e.online_meeting_url))
        .or_else(|| meeting_link(&location))
        .or_else(|| preview_link(&preview));
    Some(RemoteEvent {
        remote_id: e.id,
        change_key: e.change_key,
        series_id: e.series_master_id,
        kind: match e.kind.as_deref() {
            Some("occurrence") => EventKind::Occurrence,
            Some("exception") => EventKind::Exception,
            Some("seriesMaster") => EventKind::SeriesMaster,
            _ => EventKind::Single,
        },
        title: e.subject.unwrap_or_default().trim().to_string(),
        location,
        start,
        end,
        all_day: e.is_all_day,
        time_zone: zone.and_then(tz::iana_name),
        show_as: match e.show_as.as_deref() {
            Some("free") => ShowAs::Free,
            Some("tentative") => ShowAs::Tentative,
            Some("oof") => ShowAs::Away,
            Some("workingElsewhere") => ShowAs::WorkingElsewhere,
            Some("unknown") => ShowAs::Unknown,
            _ => ShowAs::Busy,
        },
        sensitivity: match e.sensitivity.as_deref() {
            Some("personal") => Sensitivity::Personal,
            Some("private") => Sensitivity::Private,
            Some("confidential") => Sensitivity::Confidential,
            _ => Sensitivity::Normal,
        },
        categories: e.categories,
        organizer: e.organizer.and_then(|o| person(o.email_address)),
        is_organizer: e.is_organizer,
        attendees: e
            .attendees
            .into_iter()
            .filter_map(|a| {
                let who = person(a.email_address)?;
                Some(Attendee {
                    name: who.name,
                    address: who.address,
                    kind: match a.kind.as_deref() {
                        Some("optional") => AttendeeKind::Optional,
                        Some("resource") => AttendeeKind::Resource,
                        _ => AttendeeKind::Required,
                    },
                    response: response(a.status.and_then(|s| s.response).as_deref()),
                })
            })
            .collect(),
        my_response: if e.is_organizer {
            ResponseStatus::Organizer
        } else {
            response(e.response_status.and_then(|s| s.response).as_deref())
        },
        reminder_minutes: e
            .is_reminder_on
            .then(|| e.reminder_minutes_before_start.unwrap_or(0).clamp(0, u32::MAX as i64) as u32),
        online_url,
        is_cancelled: e.is_cancelled,
        preview,
        has_attachments: e.has_attachments,
    })
}

// ── Writing events ───────────────────────────────────────────────────────────

/// Exchange's zone for an event: its Windows name (DST-aware), else UTC.
fn graph_zone(time_zone: Option<&str>) -> (&'static str, Option<chrono_tz::Tz>) {
    match time_zone.and_then(|z| Some((tz::windows_name(z)?, tz::zone(z)?))) {
        Some((windows, zone)) => (windows, Some(zone)),
        None => ("UTC", None),
    }
}

fn invalid(message: impl Into<String>) -> anyhow::Error {
    anyhow!(MailError::Invalid(message.into()))
}

fn parse_instant(s: &str) -> Result<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s).map(|t| t.to_utc()).map_err(|_| invalid(format!("Not a date and time: {s}")))
}

/// `YYYY-MM-DD`, or the date part of an RFC 3339 string.
fn parse_date(s: &str) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(s.get(..10).unwrap_or(s), "%Y-%m-%d").map_err(|_| invalid(format!("Not a date: {s}")))
}

/// Graph's start / end and the first date (in the event's zone).
fn graph_times(event: &EventInput, zone_name: &str, zone: Option<chrono_tz::Tz>) -> Result<(Value, Value, NaiveDate)> {
    const FORMAT: &str = "%Y-%m-%dT%H:%M:%S";
    let stamp = |local: NaiveDateTime| json!({ "dateTime": local.format(FORMAT).to_string(), "timeZone": zone_name });
    if event.all_day {
        let (first, after) = (parse_date(&event.start)?, parse_date(&event.end)?);
        let after = after.max(first + Duration::days(1));
        return Ok((stamp(first.and_time(NaiveTime::MIN)), stamp(after.and_time(NaiveTime::MIN)), first));
    }
    let (start, end) = (parse_instant(&event.start)?, parse_instant(&event.end)?);
    if end < start {
        return Err(invalid("The event ends before it starts"));
    }
    let local = |t: DateTime<Utc>| zone.map_or(t.naive_utc(), |z| t.with_timezone(&z).naive_local());
    Ok((stamp(local(start)), stamp(local(end)), local(start).date()))
}

/// The JSON Graph takes to create or change an event.
fn event_json(event: &EventInput, with_recurrence: bool) -> Result<Value> {
    let (zone_name, zone) = graph_zone(event.time_zone.as_deref());
    let (start, end, first_date) = graph_times(event, zone_name, zone)?;
    let mut v = json!({
        "subject": event.title.trim(),
        "start": start,
        "end": end,
        "isAllDay": event.all_day,
        "location": { "displayName": event.location.trim() },
        "showAs": match event.show_as {
            ShowAs::Free => "free",
            ShowAs::Tentative => "tentative",
            ShowAs::Away => "oof",
            ShowAs::WorkingElsewhere => "workingElsewhere",
            ShowAs::Busy | ShowAs::Unknown => "busy",
        },
        "sensitivity": match event.sensitivity {
            Sensitivity::Normal => "normal",
            Sensitivity::Personal => "personal",
            Sensitivity::Private => "private",
            Sensitivity::Confidential => "confidential",
        },
        "categories": event.categories,
        "isReminderOn": event.reminder_minutes.is_some(),
    });
    if let Some(minutes) = event.reminder_minutes {
        v["reminderMinutesBeforeStart"] = json!(minutes);
    }
    if let Some(html) = &event.body_html {
        v["body"] = json!({ "contentType": "HTML", "content": html });
    }
    if let Some(attendees) = &event.attendees {
        v["attendees"] = attendees
            .iter()
            .filter(|a| a.address.contains('@'))
            .map(|a| {
                json!({
                    "emailAddress": { "address": a.address.trim(), "name": a.name.trim() },
                    "type": match a.kind {
                        AttendeeKind::Required => "required",
                        AttendeeKind::Optional => "optional",
                        AttendeeKind::Resource => "resource",
                    },
                })
            })
            .collect();
    }
    if let Some(online) = event.online_meeting {
        v["isOnlineMeeting"] = json!(online);
        if online {
            v["onlineMeetingProvider"] = json!(TEAMS);
        }
    }
    if with_recurrence {
        if let Some(r) = &event.recurrence {
            v["recurrence"] = recurrence_json(r, first_date, zone_name)?;
        }
    }
    Ok(v)
}

/// What an attendee may change on their copy of a meeting.
fn personal_json(event: &EventInput) -> Value {
    let mut v = json!({
        "categories": event.categories,
        "isReminderOn": event.reminder_minutes.is_some(),
        "showAs": match event.show_as {
            ShowAs::Free => "free",
            ShowAs::Tentative => "tentative",
            ShowAs::Away => "oof",
            ShowAs::WorkingElsewhere => "workingElsewhere",
            ShowAs::Busy | ShowAs::Unknown => "busy",
        },
    });
    if let Some(minutes) = event.reminder_minutes {
        v["reminderMinutesBeforeStart"] = json!(minutes);
    }
    v
}

fn respond_json(rsvp: &RsvpInput) -> Result<Value> {
    let mut v = json!({ "comment": rsvp.comment.trim(), "sendResponse": rsvp.send });
    if let (Some(start), Some(end), true) = (&rsvp.proposed_start, &rsvp.proposed_end, rsvp.response != Rsvp::Accept) {
        let stamp = |s: &str| -> Result<Value> {
            Ok(json!({ "dateTime": parse_instant(s)?.naive_utc().format("%Y-%m-%dT%H:%M:%S").to_string(), "timeZone": "UTC" }))
        };
        v["proposedNewTime"] = json!({ "start": stamp(start)?, "end": stamp(end)? });
        // A proposal has to reach the organizer.
        v["sendResponse"] = json!(true);
    }
    Ok(v)
}

/// `getSchedule`'s reply: busy times per person (times in UTC).
fn parse_schedules(v: &Value) -> Vec<FreeBusy> {
    let utc = |t: &Value| -> Option<String> {
        let local = NaiveDateTime::parse_from_str(t["dateTime"].as_str()?.trim(), "%Y-%m-%dT%H:%M:%S%.f").ok()?;
        Some(utc_text(local.and_utc()))
    };
    v["value"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| FreeBusy {
            address: s["scheduleId"].as_str().unwrap_or_default().to_string(),
            busy: s["scheduleItems"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|item| {
                    let status = match item["status"].as_str()? {
                        "free" => return None,
                        "tentative" => ShowAs::Tentative,
                        "oof" => ShowAs::Away,
                        "workingElsewhere" => ShowAs::WorkingElsewhere,
                        _ => ShowAs::Busy,
                    };
                    Some(BusySlot { start: utc(&item["start"])?, end: utc(&item["end"])?, status })
                })
                .collect(),
            error: s["error"]["message"].as_str().map(str::to_string),
        })
        .collect()
}

fn parse_people(v: &Value) -> Vec<EventPerson> {
    v["value"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let address = p["scoredEmailAddresses"][0]["address"].as_str()?.trim().to_string();
            address.contains('@').then(|| EventPerson { name: p["displayName"].as_str().unwrap_or_default().trim().to_string(), address })
        })
        .collect()
}

const DAYS: [(DayOfWeek, &str); 7] = [
    (DayOfWeek::Monday, "monday"),
    (DayOfWeek::Tuesday, "tuesday"),
    (DayOfWeek::Wednesday, "wednesday"),
    (DayOfWeek::Thursday, "thursday"),
    (DayOfWeek::Friday, "friday"),
    (DayOfWeek::Saturday, "saturday"),
    (DayOfWeek::Sunday, "sunday"),
];

const WEEKS: [(WeekOfMonth, &str); 5] = [
    (WeekOfMonth::First, "first"),
    (WeekOfMonth::Second, "second"),
    (WeekOfMonth::Third, "third"),
    (WeekOfMonth::Fourth, "fourth"),
    (WeekOfMonth::Last, "last"),
];

fn recurrence_json(r: &Recurrence, first_date: NaiveDate, zone_name: &str) -> Result<Value> {
    let days: Vec<&str> =
        r.days_of_week.iter().filter_map(|d| DAYS.iter().find(|(x, _)| x == d).map(|(_, n)| *n)).collect();
    let index = r.week_of_month.and_then(|w| WEEKS.iter().find(|(x, _)| *x == w).map(|(_, n)| *n));
    let interval = r.interval.max(1);
    let pattern = match (r.frequency, index) {
        (Frequency::Daily, _) => json!({ "type": "daily", "interval": interval }),
        (Frequency::Weekly, _) => {
            if days.is_empty() {
                return Err(invalid("Pick the days a weekly event repeats on"));
            }
            json!({ "type": "weekly", "interval": interval, "daysOfWeek": days, "firstDayOfWeek": "sunday" })
        }
        (Frequency::Monthly, Some(index)) => {
            json!({ "type": "relativeMonthly", "interval": interval, "daysOfWeek": days, "index": index })
        }
        (Frequency::Monthly, None) => json!({
            "type": "absoluteMonthly", "interval": interval,
            "dayOfMonth": r.day_of_month.unwrap_or_else(|| chrono::Datelike::day(&first_date)),
        }),
        (Frequency::Yearly, Some(index)) => json!({
            "type": "relativeYearly", "interval": interval, "daysOfWeek": days, "index": index,
            "month": r.month.unwrap_or_else(|| chrono::Datelike::month(&first_date)),
        }),
        (Frequency::Yearly, None) => json!({
            "type": "absoluteYearly", "interval": interval,
            "dayOfMonth": r.day_of_month.unwrap_or_else(|| chrono::Datelike::day(&first_date)),
            "month": r.month.unwrap_or_else(|| chrono::Datelike::month(&first_date)),
        }),
    };
    let start = first_date.format("%Y-%m-%d").to_string();
    let range = match (&r.until, r.count) {
        (Some(until), _) => json!({
            "type": "endDate", "startDate": start, "endDate": parse_date(until)?.format("%Y-%m-%d").to_string(),
            "recurrenceTimeZone": zone_name,
        }),
        (None, Some(count)) => json!({
            "type": "numbered", "startDate": start, "numberOfOccurrences": count.max(1), "recurrenceTimeZone": zone_name,
        }),
        (None, None) => json!({ "type": "noEnd", "startDate": start, "recurrenceTimeZone": zone_name }),
    };
    Ok(json!({ "pattern": pattern, "range": range }))
}

/// A series' pattern as Graph reports it (`None` for no or an unknown pattern).
fn parse_recurrence(v: &Value) -> Option<Recurrence> {
    let pattern = &v["pattern"];
    let kind = pattern["type"].as_str()?;
    let frequency = match kind {
        "daily" => Frequency::Daily,
        "weekly" => Frequency::Weekly,
        "absoluteMonthly" | "relativeMonthly" => Frequency::Monthly,
        "absoluteYearly" | "relativeYearly" => Frequency::Yearly,
        _ => return None,
    };
    let relative = kind.starts_with("relative");
    let days = pattern["daysOfWeek"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|d| DAYS.iter().find(|(_, n)| Some(*n) == d.as_str()).map(|(x, _)| *x))
                .collect()
        })
        .unwrap_or_default();
    let range = &v["range"];
    let number = |v: &Value| v.as_u64().filter(|n| *n > 0).map(|n| n as u32);
    Some(Recurrence {
        frequency,
        interval: number(&pattern["interval"]).unwrap_or(1),
        days_of_week: days,
        day_of_month: if relative { None } else { number(&pattern["dayOfMonth"]) },
        week_of_month: if relative {
            WEEKS.iter().find(|(_, n)| Some(*n) == pattern["index"].as_str()).map(|(x, _)| *x)
        } else {
            None
        },
        month: number(&pattern["month"]),
        until: (range["type"] == "endDate").then(|| range["endDate"].as_str().map(str::to_string)).flatten(),
        count: (range["type"] == "numbered").then(|| number(&range["numberOfOccurrences"])).flatten(),
    })
}

/// List a calendar's events in the window into the sink.
pub(crate) async fn sync_view(
    api: &dyn GraphGet,
    calendar_id: &str,
    window: SyncWindow,
    sink: &mut dyn CalendarSink,
) -> Result<serde_json::Value> {
    let (start, end) = (utc_text(window.start), utc_text(window.end));
    let mut url = url_with(
        &format!("/me/calendars/{}/calendarView", segment(calendar_id)),
        &[("startDateTime", &start), ("endDateTime", &end), ("$select", EVENT_SELECT), ("$top", PAGE_SIZE)],
    );
    loop {
        let page: Page<GraphEvent> = get(api, &url, &[PREFER_UTC]).await?;
        let events: Vec<RemoteEvent> = page.value.into_iter().filter_map(remote_event).collect();
        for batch in events.chunks(BATCH) {
            sink.upsert(batch.to_vec()).await?;
        }
        match page.next_link {
            Some(next) => url = next,
            None => break,
        }
    }
    sink.remove_unseen().await?;
    Ok(json!({ "start": start, "end": end }))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use serde_json::Value;

    use super::*;

    /// Answers GETs from `pages` (matched by a part of the URL) and records them.
    struct Canned {
        pages:    Vec<(&'static str, Value)>,
        requests: Mutex<Vec<(String, Vec<String>)>>,
    }

    #[async_trait]
    impl GraphGet for Canned {
        async fn get_value(&self, url: &str, prefer: &[&str]) -> Result<Value> {
            self.requests.lock().unwrap().push((url.to_string(), prefer.iter().map(|p| p.to_string()).collect()));
            self.pages
                .iter()
                .find(|(part, _)| url.contains(part))
                .map(|(_, v)| v.clone())
                .ok_or_else(|| anyhow::anyhow!("unexpected request {url}"))
        }
    }

    #[derive(Default)]
    struct Sink {
        upserted:      Vec<RemoteEvent>,
        removed_after: Option<usize>,
    }

    #[async_trait]
    impl CalendarSink for Sink {
        async fn upsert(&mut self, events: Vec<RemoteEvent>) -> Result<()> {
            self.upserted.extend(events);
            Ok(())
        }
        async fn remove(&mut self, _ids: Vec<String>) -> Result<()> {
            Ok(())
        }
        async fn remove_unseen(&mut self) -> Result<()> {
            self.removed_after = Some(self.upserted.len());
            Ok(())
        }
    }

    #[tokio::test]
    async fn lists_calendars_with_colours_and_owners() {
        let api = Canned {
            pages:    vec![(
                "/me/calendars",
                json!({ "value": [
                    { "id": "c1", "name": "Calendar", "color": "auto", "hexColor": "", "canEdit": true,
                      "isDefaultCalendar": true, "owner": { "name": "Alex", "address": "alex@x.y" } },
                    { "id": "c2", "name": "Team", "color": "lightGreen", "hexColor": "", "canEdit": false },
                    { "id": "c3", "name": "Mine", "color": "auto", "hexColor": "#E3008C" },
                ]}),
            )],
            requests: Mutex::default(),
        };
        let calendars = list_calendars(&api).await.unwrap();
        assert_eq!(calendars.len(), 3);
        assert!(calendars[0].is_default && calendars[0].can_edit);
        assert_eq!(calendars[0].color, None);
        assert_eq!(calendars[0].owner.as_ref().map(|o| o.address.as_str()), Some("alex@x.y"));
        assert_eq!(calendars[1].color.as_deref(), Some("#55a35a"));
        assert_eq!(calendars[2].color.as_deref(), Some("#e3008c"));
    }

    #[tokio::test]
    async fn syncs_the_window_page_by_page() {
        let first = json!({
            "value": [
                {
                    "id": "e1", "subject": " Standup ", "type": "occurrence", "seriesMasterId": "s1",
                    "start": { "dateTime": "2026-12-01T14:00:00.0000000", "timeZone": "UTC" },
                    "end": { "dateTime": "2026-12-01T14:15:00.0000000", "timeZone": "UTC" },
                    "originalStartTimeZone": "Eastern Standard Time",
                    "isOrganizer": false, "responseStatus": { "response": "tentativelyAccepted" },
                    "organizer": { "emailAddress": { "name": "Kim", "address": "kim@x.y" } },
                    "attendees": [
                        { "type": "required", "status": { "response": "accepted" },
                          "emailAddress": { "name": "Kim", "address": "kim@x.y" } },
                        { "type": "resource", "status": { "response": "none" },
                          "emailAddress": { "name": "Room 4", "address": "room4@x.y" } },
                    ],
                    "onlineMeeting": { "joinUrl": "https://teams.microsoft.com/l/meetup-join/abc" },
                    "isReminderOn": true, "reminderMinutesBeforeStart": 15,
                    "showAs": "tentative", "changeKey": "ck1", "location": { "displayName": "Room 4" },
                },
                {
                    "id": "e2", "subject": "Holiday", "type": "singleInstance", "isAllDay": true,
                    "start": { "dateTime": "2026-12-24T05:00:00.0000000", "timeZone": "UTC" },
                    "end": { "dateTime": "2026-12-26T05:00:00.0000000", "timeZone": "UTC" },
                    "originalStartTimeZone": "Eastern Standard Time",
                    "isOrganizer": true, "isReminderOn": false, "showAs": "oof", "sensitivity": "private",
                },
            ],
            "@odata.nextLink": "https://graph.microsoft.com/v1.0/me/calendars/c%2F1/calendarView?$skiptoken=2",
        });
        let second = json!({ "value": [
            { "id": "e3", "start": { "dateTime": "2026-12-02T09:00:00", "timeZone": "UTC" },
              "end": { "dateTime": "2026-12-02T08:00:00", "timeZone": "UTC" },
              "location": { "displayName": "https://us02web.zoom.us/j/123?pwd=x" } },
            { "id": "no-start" },
        ]});
        let api = Canned { pages: vec![("skiptoken=2", second), ("calendarView", first)], requests: Mutex::default() };
        let window = SyncWindow::around(DateTime::parse_from_rfc3339("2026-11-29T10:00:00Z").unwrap().to_utc());
        let mut sink = Sink::default();
        let cursor = sync_view(&api, "c/1", window, &mut sink).await.unwrap();
        assert_eq!(cursor["start"], "2026-08-31T00:00:00Z");

        let requests = api.requests.lock().unwrap().clone();
        assert_eq!(requests.len(), 2);
        assert!(requests[0].0.contains("/me/calendars/c%2F1/calendarView?startDateTime=2026-08-31T00%3A00%3A00Z"));
        assert_eq!(requests[0].1, [PREFER_UTC]);

        assert_eq!(sink.removed_after, Some(3), "unseen events are removed after the last page");
        let [standup, holiday, untitled] = &sink.upserted[..] else { panic!("{:?}", sink.upserted) };

        assert_eq!(standup.title, "Standup");
        assert_eq!((standup.kind, standup.series_id.as_deref()), (EventKind::Occurrence, Some("s1")));
        assert_eq!(utc_text(standup.start), "2026-12-01T14:00:00Z");
        assert_eq!(standup.time_zone.as_deref(), Some("America/New_York"));
        assert_eq!(standup.my_response, ResponseStatus::Tentative);
        assert_eq!(standup.show_as, ShowAs::Tentative);
        assert_eq!(standup.reminder_minutes, Some(15));
        assert_eq!(standup.location, "Room 4");
        assert_eq!(standup.online_url.as_deref(), Some("https://teams.microsoft.com/l/meetup-join/abc"));
        assert_eq!(standup.attendees[1].kind, AttendeeKind::Resource);
        assert_eq!(standup.organizer.as_ref().map(|o| o.name.as_str()), Some("Kim"));

        // Midnight in New York → floating dates, Dec 24 and 25.
        assert!(holiday.all_day);
        assert_eq!((utc_text(holiday.start).as_str(), utc_text(holiday.end).as_str()), ("2026-12-24T00:00:00Z", "2026-12-26T00:00:00Z"));
        assert_eq!(holiday.my_response, ResponseStatus::Organizer);
        assert_eq!((holiday.show_as, holiday.sensitivity, holiday.reminder_minutes), (ShowAs::Away, Sensitivity::Private, None));

        // An end before the start is clamped.
        assert_eq!(untitled.title, "");
        assert_eq!(untitled.end, untitled.start);
        assert_eq!(untitled.online_url.as_deref(), Some("https://us02web.zoom.us/j/123?pwd=x"), "a join link in the place");
    }

    #[test]
    fn join_links_cut_off_in_a_preview_are_left_out() {
        assert_eq!(preview_link("Join: https://zoom.us/j/123?pwd=x").as_deref(), Some("https://zoom.us/j/123?pwd=x"));
        let full = format!("{} https://zoom.us/j/123?pw", "x".repeat(230));
        assert_eq!(preview_link(&full), None);
    }

    fn input() -> EventInput {
        EventInput {
            calendar_id:      "c1".into(),
            title:            " Planning ".into(),
            location:         "Studio 2".into(),
            start:            "2026-12-01T14:00:00Z".into(),
            end:              "2026-12-01T15:30:00Z".into(),
            all_day:          false,
            time_zone:        Some("America/New_York".into()),
            show_as:          ShowAs::Tentative,
            sensitivity:      Sensitivity::Private,
            categories:       vec!["Client".into()],
            reminder_minutes: Some(10),
            body_html:        Some("<p>Agenda</p>".into()),
            recurrence:       None,
            attendees:        None,
            online_meeting:   None,
        }
    }

    #[test]
    fn meetings_send_attendees_and_teams() {
        let mut e = input();
        e.attendees = Some(vec![
            tokushi_core::calendar::Invitee { name: "Kim".into(), address: "kim@x.example".into(), kind: AttendeeKind::Required },
            tokushi_core::calendar::Invitee { name: String::new(), address: " room@x.example ".into(), kind: AttendeeKind::Resource },
            tokushi_core::calendar::Invitee { name: "Nobody".into(), address: "not an address".into(), kind: AttendeeKind::Optional },
        ]);
        e.online_meeting = Some(true);
        let v = event_json(&e, true).unwrap();
        assert_eq!(v["attendees"].as_array().unwrap().len(), 2);
        assert_eq!(v["attendees"][1], json!({ "emailAddress": { "address": "room@x.example", "name": "" }, "type": "resource" }));
        assert_eq!((v["isOnlineMeeting"].as_bool(), v["onlineMeetingProvider"].as_str()), (Some(true), Some("teamsForBusiness")));
        assert!(event_json(&input(), true).unwrap().get("attendees").is_none(), "left alone");

        let p = personal_json(&e);
        assert!(p.get("subject").is_none() && p.get("start").is_none());
        assert_eq!(p["reminderMinutesBeforeStart"], 10);
    }

    #[test]
    fn answers_and_proposals() {
        let mut rsvp = RsvpInput { response: Rsvp::Decline, comment: " Clash ".into(), send: false,
            proposed_start: Some("2026-12-02T15:00:00Z".into()), proposed_end: Some("2026-12-02T16:00:00Z".into()) };
        let v = respond_json(&rsvp).unwrap();
        assert_eq!(v["comment"], "Clash");
        assert_eq!(v["sendResponse"], true, "a proposal is sent");
        assert_eq!(v["proposedNewTime"]["start"], json!({ "dateTime": "2026-12-02T15:00:00", "timeZone": "UTC" }));
        rsvp.response = Rsvp::Accept;
        assert!(respond_json(&rsvp).unwrap().get("proposedNewTime").is_none(), "accepting proposes nothing");
    }

    #[test]
    fn schedules_and_people_parse() {
        let v = json!({ "value": [
            { "scheduleId": "kim@x.example", "availabilityView": "0220", "scheduleItems": [
                { "status": "busy", "start": { "dateTime": "2026-12-02T15:00:00.0000000", "timeZone": "UTC" },
                  "end": { "dateTime": "2026-12-02T16:00:00.0000000", "timeZone": "UTC" } },
                { "status": "free", "start": { "dateTime": "2026-12-02T17:00:00", "timeZone": "UTC" },
                  "end": { "dateTime": "2026-12-02T18:00:00", "timeZone": "UTC" } },
            ]},
            { "scheduleId": "ext@other.example", "error": { "message": "Not found" } },
        ]});
        let s = parse_schedules(&v);
        assert_eq!(s[0].busy, [BusySlot { start: "2026-12-02T15:00:00Z".into(), end: "2026-12-02T16:00:00Z".into(), status: ShowAs::Busy }]);
        assert_eq!(s[1].error.as_deref(), Some("Not found"));

        let people = parse_people(&json!({ "value": [
            { "displayName": "Kim Park", "scoredEmailAddresses": [{ "address": "kim@x.example" }] },
            { "displayName": "No mail", "scoredEmailAddresses": [] },
        ]}));
        assert_eq!(people, [EventPerson { name: "Kim Park".into(), address: "kim@x.example".into() }]);
    }

    #[test]
    fn events_are_sent_in_their_zone() {
        let v = event_json(&input(), true).unwrap();
        assert_eq!(v["subject"], "Planning");
        assert_eq!(v["start"], json!({ "dateTime": "2026-12-01T09:00:00", "timeZone": "Eastern Standard Time" }));
        assert_eq!(v["end"]["dateTime"], "2026-12-01T10:30:00");
        assert_eq!((v["showAs"].as_str(), v["sensitivity"].as_str()), (Some("tentative"), Some("private")));
        assert_eq!((v["isReminderOn"].as_bool(), v["reminderMinutesBeforeStart"].as_u64()), (Some(true), Some(10)));
        assert_eq!(v["body"]["content"], "<p>Agenda</p>");
        assert!(v.get("recurrence").is_none());

        // No description given: left alone.  Unknown zone: UTC.
        let mut e = input();
        e.body_html = None;
        e.time_zone = Some("Mars/Olympus_Mons".into());
        e.reminder_minutes = None;
        let v = event_json(&e, true).unwrap();
        assert!(v.get("body").is_none() && v.get("reminderMinutesBeforeStart").is_none());
        assert_eq!(v["start"], json!({ "dateTime": "2026-12-01T14:00:00", "timeZone": "UTC" }));

        e.end = "2026-12-01T13:00:00Z".into();
        assert!(event_json(&e, true).is_err(), "ends before it starts");
    }

    #[test]
    fn all_day_events_are_midnight_to_midnight() {
        let mut e = input();
        e.all_day = true;
        e.start = "2026-12-24".into();
        e.end = "2026-12-24".into(); // at least one day
        let v = event_json(&e, true).unwrap();
        assert_eq!(v["start"]["dateTime"], "2026-12-24T00:00:00");
        assert_eq!(v["end"]["dateTime"], "2026-12-25T00:00:00");
        assert_eq!(v["isAllDay"], true);
    }

    #[test]
    fn recurrence_round_trips() {
        let patterns = [
            Recurrence { frequency: Frequency::Weekly, interval: 2, days_of_week: vec![DayOfWeek::Tuesday, DayOfWeek::Thursday],
                day_of_month: None, week_of_month: None, month: None, until: Some("2027-03-31".into()), count: None },
            Recurrence { frequency: Frequency::Monthly, interval: 1, days_of_week: vec![DayOfWeek::Friday],
                day_of_month: None, week_of_month: Some(WeekOfMonth::Last), month: None, until: None, count: Some(6) },
            Recurrence { frequency: Frequency::Yearly, interval: 1, days_of_week: vec![],
                day_of_month: Some(1), week_of_month: None, month: Some(12), until: None, count: None },
            Recurrence { frequency: Frequency::Daily, interval: 3, days_of_week: vec![],
                day_of_month: None, week_of_month: None, month: None, until: None, count: None },
        ];
        for r in patterns {
            let mut e = input();
            e.recurrence = Some(r.clone());
            let v = event_json(&e, true).unwrap();
            assert_eq!(v["recurrence"]["range"]["startDate"], "2026-12-01");
            assert_eq!(v["recurrence"]["range"]["recurrenceTimeZone"], "Eastern Standard Time");
            assert_eq!(parse_recurrence(&v["recurrence"]), Some(r));
        }
        let mut e = input();
        e.recurrence = Some(Recurrence { frequency: Frequency::Weekly, interval: 1, days_of_week: vec![],
            day_of_month: None, week_of_month: None, month: None, until: None, count: None });
        assert!(event_json(&e, true).is_err(), "weekly needs days");
        assert!(event_json(&e, false).unwrap().get("recurrence").is_none(), "occurrences don't send one");
    }

}
