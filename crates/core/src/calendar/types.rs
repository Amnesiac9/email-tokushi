//! Calendar types shared by providers, the store and the UI.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::error::ApiError;

/// A calendar of an account, as cached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Calendar {
    pub account_id: String,
    /// The provider's calendar id.
    pub id:         String,
    pub name:       String,
    /// `#rrggbb` set on the server; `None` lets the UI pick one.
    pub color:      Option<String>,
    pub can_edit:   bool,
    /// The account's main calendar (new events go here).
    pub is_default: bool,
    /// Whose calendar it is (someone else's for a calendar shared with you).
    pub owner:      Option<EventPerson>,
}

/// A calendar as the server lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteCalendar {
    pub id:         String,
    pub name:       String,
    pub color:      Option<String>,
    pub can_edit:   bool,
    pub is_default: bool,
    pub owner:      Option<EventPerson>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct EventPerson {
    pub name:    String,
    pub address: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    #[default]
    Single,
    /// One occurrence of a recurring series.
    Occurrence,
    /// An occurrence changed on its own.
    Exception,
    /// The series itself (its recurrence rule).
    SeriesMaster,
}

/// How the time shows in free / busy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ShowAs {
    Free,
    Tentative,
    #[default]
    Busy,
    /// Out of office.
    Away,
    WorkingElsewhere,
    Unknown,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum Sensitivity {
    #[default]
    Normal,
    Personal,
    Private,
    Confidential,
}

/// An attendee's (or your own) answer to an invitation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ResponseStatus {
    /// Not a meeting, or nothing known.
    #[default]
    None,
    Organizer,
    Accepted,
    Tentative,
    Declined,
    NotResponded,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum AttendeeKind {
    #[default]
    Required,
    Optional,
    /// A room or equipment.
    Resource,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Attendee {
    pub name:     String,
    pub address:  String,
    pub kind:     AttendeeKind,
    pub response: ResponseStatus,
}

/// An event (or one occurrence of a recurring one) as the server reports it.
///
/// All-day events float: `start` / `end` are midnight UTC of their first
/// day and of the day after their last, and show on those dates in every
/// time zone.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteEvent {
    pub remote_id:        String,
    /// Changes whenever the event does (Graph `changeKey`, CalDAV etag);
    /// `None` always rewrites the cached copy.
    pub change_key:       Option<String>,
    /// The series this occurrence belongs to.
    pub series_id:        Option<String>,
    pub kind:             EventKind,
    pub title:            String,
    pub location:         String,
    pub start:            DateTime<Utc>,
    /// Exclusive.
    pub end:              DateTime<Utc>,
    pub all_day:          bool,
    /// IANA zone the event was created in, when known.
    pub time_zone:        Option<String>,
    pub show_as:          ShowAs,
    pub sensitivity:      Sensitivity,
    pub categories:       Vec<String>,
    pub organizer:        Option<EventPerson>,
    pub is_organizer:     bool,
    pub attendees:        Vec<Attendee>,
    pub my_response:      ResponseStatus,
    /// Minutes before the start; `None` without a reminder.
    pub reminder_minutes: Option<u32>,
    /// Online meeting join link (Teams, Meet, Zoom, ...).
    pub online_url:       Option<String>,
    pub is_cancelled:     bool,
    /// Start of the description as plain text.
    pub preview:          String,
    pub has_attachments:  bool,
}

/// A cached event, as the UI gets it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct CalendarEvent {
    /// Local id.
    pub id:               i64,
    pub account_id:       String,
    pub calendar_id:      String,
    pub series_id:        Option<String>,
    pub kind:             EventKind,
    pub title:            String,
    pub location:         String,
    /// RFC 3339 UTC.  All-day events: midnight UTC of the first day.
    pub start:            String,
    /// RFC 3339 UTC, exclusive.  All-day events: midnight UTC after the last day.
    pub end:              String,
    pub all_day:          bool,
    pub time_zone:        Option<String>,
    pub show_as:          ShowAs,
    pub sensitivity:      Sensitivity,
    pub categories:       Vec<String>,
    pub organizer:        Option<EventPerson>,
    pub is_organizer:     bool,
    pub attendees:        Vec<Attendee>,
    pub my_response:      ResponseStatus,
    pub reminder_minutes: Option<u32>,
    pub online_url:       Option<String>,
    pub is_cancelled:     bool,
    pub preview:          String,
    pub has_attachments:  bool,
}

/// Calendar sync state of one account.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct CalendarStatus {
    pub account_id:     String,
    pub syncing:        bool,
    /// Why the last sync failed (`kind` `auth`: sign in again).
    pub error:          Option<ApiError>,
    /// RFC 3339 UTC.
    pub last_synced_at: Option<String>,
}

impl CalendarStatus {
    pub fn idle(account_id: &str) -> Self {
        Self { account_id: account_id.to_string(), syncing: false, error: None, last_synced_at: None }
    }
}
