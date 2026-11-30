-- Event reminders already shown, so they show once (an event moved to a new
-- start reminds again).  Rows for events long past are pruned.
CREATE TABLE reminders_shown (
    account_id  TEXT NOT NULL,
    calendar_id TEXT NOT NULL,
    remote_id   TEXT NOT NULL,
    start_at    TEXT NOT NULL,
    shown_at    TEXT NOT NULL,
    PRIMARY KEY (account_id, calendar_id, remote_id, start_at)
);
