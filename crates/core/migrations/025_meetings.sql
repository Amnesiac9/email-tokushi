-- Calendars whose events can be online (Teams) meetings.
ALTER TABLE calendars ADD COLUMN online_meetings INTEGER NOT NULL DEFAULT 0;

-- Snoozed reminders come back at this time (RFC 3339 UTC).
ALTER TABLE reminders_shown ADD COLUMN snooze_until TEXT;
