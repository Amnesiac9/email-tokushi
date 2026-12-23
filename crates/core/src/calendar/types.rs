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
    /// Events in it can be online (Teams) meetings.
    pub online_meetings: bool,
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
    pub online_meetings: bool,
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

/// A reminder that came due (for a notification).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ReminderNotice {
    pub event_id:   i64,
    pub account_id: String,
    pub title:      String,
    /// RFC 3339 UTC (all-day: midnight UTC of the date).
    pub start:      String,
    pub end:        String,
    pub all_day:    bool,
    pub location:   String,
    pub online_url: Option<String>,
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

// ── Editing ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum Frequency {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum DayOfWeek {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

/// "The second Tuesday" (monthly / yearly by weekday).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum WeekOfMonth {
    First,
    Second,
    Third,
    Fourth,
    Last,
}

/// How a series repeats.  The first occurrence is the event's own start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Recurrence {
    pub frequency:     Frequency,
    /// Every `interval` days / weeks / months / years.
    pub interval:      u32,
    /// Weekly: the days.  Monthly / yearly by weekday: the one day.
    pub days_of_week:  Vec<DayOfWeek>,
    /// Monthly / yearly on a date of the month.
    pub day_of_month:  Option<u32>,
    /// Monthly / yearly on a weekday ("the last Friday").
    pub week_of_month: Option<WeekOfMonth>,
    /// Yearly: 1–12.
    pub month:         Option<u32>,
    /// Last date it can occur on (`YYYY-MM-DD`, the event's time zone).
    pub until:         Option<String>,
    /// Or: how many times it occurs.
    pub count:         Option<u32>,
}

/// A new or changed event, from the editor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct EventInput {
    pub calendar_id:      String,
    pub title:            String,
    pub location:         String,
    /// Timed: RFC 3339 instants.  All-day: `YYYY-MM-DD` (end exclusive).
    pub start:            String,
    pub end:              String,
    pub all_day:          bool,
    /// IANA zone the event is in (its times show in it on other devices).
    pub time_zone:        Option<String>,
    pub show_as:          ShowAs,
    pub sensitivity:      Sensitivity,
    pub categories:       Vec<String>,
    pub reminder_minutes: Option<u32>,
    /// HTML; `None` leaves the description as it is.
    pub body_html:        Option<String>,
    /// New events: makes a series.  Series edits: the new pattern
    /// (`None` keeps it).  Ignored for one occurrence.
    pub recurrence:       Option<Recurrence>,
    /// People invited (a meeting); `None` leaves them as they are.
    pub attendees:        Option<Vec<Invitee>>,
    /// An online (Teams) meeting; `None` leaves it as it is.
    pub online_meeting:   Option<bool>,
}

/// Someone to invite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Invitee {
    pub name:    String,
    pub address: String,
    pub kind:    AttendeeKind,
}

/// Which events an edit or delete of an occurrence applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum EditScope {
    /// Just this one (a single event, or one occurrence).
    Occurrence,
    /// This occurrence and the ones after it (the series is split here).
    Following,
    /// The whole series.
    Series,
}

/// An answer to an invitation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum Rsvp {
    Accept,
    Tentative,
    Decline,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct RsvpInput {
    pub response:       Rsvp,
    /// A note to the organizer.
    pub comment:        String,
    /// Tell the organizer (else just update your calendar).
    pub send:           bool,
    /// Tentative / decline: a time to suggest instead (RFC 3339).
    pub proposed_start: Option<String>,
    pub proposed_end:   Option<String>,
}

/// One person's busy times (scheduling assistant).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct FreeBusy {
    pub address: String,
    pub busy:    Vec<BusySlot>,
    /// Why their calendar couldn't be read.
    pub error:   Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct BusySlot {
    /// RFC 3339 UTC.
    pub start:  String,
    pub end:    String,
    pub status: ShowAs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum InviteKind {
    /// An invitation (answer it).
    Request,
    /// The organizer cancelled it.
    Cancelled,
    /// Someone answered your invitation.
    Response,
}

/// Where a meeting email's meeting comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum InviteSource {
    /// The mail server says it's a meeting email (Outlook).
    Server,
    /// An invitation in the email (iCalendar) that's answered by email.
    Email,
    /// A calendar file (`.ics`) to add to your calendar; nobody is told.
    File,
    /// Meeting details in the email's text (a pasted Zoom invitation).
    Text,
    /// A time suggested in the email's text ("How about 1pm today?").
    Suggested,
    /// The time suggested in the email this one answers, agreed to here ("Works for me").
    Agreed,
}

/// What a meeting email (an invitation, a cancellation) is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct MeetingInvite {
    pub kind:   InviteKind,
    /// The meeting in your calendar (a series: its next occurrence), once synced.
    pub event:  Option<CalendarEvent>,
    /// It's a series (answers go to all of it).
    pub series: bool,
    /// `event` is the one in your calendar (else it's what the email says).
    pub in_calendar: bool,
    pub source: InviteSource,
    /// The online meeting service its join link is for ("Zoom", ...).
    pub service: Option<String>,
}

/// Events added from a calendar file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ImportResult {
    pub added:   u32,
    /// Already in the calendar (the same title at the same time).
    pub skipped: u32,
    /// The events that couldn't be added, with why.
    pub failed:  Vec<String>,
}

/// What a meeting email points at, as the mail server says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteInvite {
    pub kind:     InviteKind,
    /// The event's id in your calendar (`None`: not there, e.g. cancelled).
    pub event_id: Option<String>,
}

/// What the cache doesn't hold: fetched when an event is opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct EventDetails {
    pub body_html:    String,
    /// The series' pattern (for an occurrence or a series).
    pub recurrence:   Option<Recurrence>,
    /// The series' first start and end (RFC 3339; all-day: midnight UTC of the dates).
    pub series_start: Option<String>,
    pub series_end:   Option<String>,
}

/// The series an occurrence belongs to, as the server has it.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteSeries {
    pub start:      DateTime<Utc>,
    pub end:        DateTime<Utc>,
    pub recurrence: Option<Recurrence>,
}
