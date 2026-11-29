//! Calendars over Microsoft Graph: `/me/calendars`, and each calendar's
//! `calendarView` (occurrences of recurring events expanded by the server).
//!
//! `calendarView/delta` is only documented for the primary calendar, so every
//! sync lists the whole window; the sink skips events whose `changeKey` is
//! unchanged and drops the ones the listing no longer has.

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveDateTime, NaiveTime, Utc};
use serde::Deserialize;
use serde_json::json;
use tokushi_core::calendar::{
    tz, Attendee, AttendeeKind, CalendarProvider, CalendarSink, CalendarSyncRequest, EventKind, EventPerson, RemoteCalendar,
    RemoteEvent, ResponseStatus, Sensitivity, ShowAs, SyncWindow,
};
use tokushi_core::store::utc_text;

use crate::client::{get, segment, url_with, GraphClient, GraphGet};
use crate::model::{EmailAddress, Page, Recipient};

const CALENDAR_SELECT: &str = "id,name,color,hexColor,canEdit,isDefaultCalendar,owner";
const EVENT_SELECT: &str = "id,subject,start,end,isAllDay,originalStartTimeZone,location,showAs,sensitivity,\
    categories,organizer,attendees,responseStatus,isOrganizer,isReminderOn,reminderMinutesBeforeStart,\
    onlineMeeting,onlineMeetingUrl,isCancelled,bodyPreview,changeKey,type,seriesMasterId,hasAttachments";
/// Times in UTC (all-day events too: see [`tz::all_day_date`]).
const PREFER_UTC: &str = r#"outlook.timezone="UTC""#;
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
}

pub(crate) async fn list_calendars(api: &dyn GraphGet) -> Result<Vec<RemoteCalendar>> {
    let mut url = url_with("/me/calendars", &[("$select", CALENDAR_SELECT), ("$top", "100")]);
    let mut calendars = Vec::new();
    loop {
        let page: Page<GraphCalendarInfo> = get(api, &url, &[]).await?;
        calendars.extend(page.value.into_iter().map(|c| RemoteCalendar {
            color: calendar_color(c.hex_color.as_deref(), c.color.as_deref()),
            owner: c.owner.and_then(person),
            id: c.id,
            name: c.name,
            can_edit: c.can_edit,
            is_default: c.is_default_calendar,
        }));
        match page.next_link {
            Some(next) => url = next,
            None => break,
        }
    }
    Ok(calendars)
}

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
    let online_url = non_empty(e.online_meeting.and_then(|m| m.join_url)).or_else(|| non_empty(e.online_meeting_url));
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
        location: e.location.and_then(|l| l.display_name).unwrap_or_default().trim().to_string(),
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
        preview: e.body_preview.unwrap_or_default().trim().to_string(),
        has_attachments: e.has_attachments,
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
              "end": { "dateTime": "2026-12-02T08:00:00", "timeZone": "UTC" } },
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
    }
}
