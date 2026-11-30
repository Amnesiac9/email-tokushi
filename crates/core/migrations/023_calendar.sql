-- Calendars and their events (see docs/PLAN.md, Calendar).

CREATE TABLE calendars (
    account_id    TEXT    NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    id            TEXT    NOT NULL,
    name          TEXT    NOT NULL,
    color         TEXT,
    can_edit      INTEGER NOT NULL DEFAULT 0,
    is_default    INTEGER NOT NULL DEFAULT 0,
    owner_name    TEXT,
    owner_address TEXT,
    -- Order the server lists them in.
    position      INTEGER NOT NULL DEFAULT 0,
    -- Opaque provider sync state (JSON) and when it last synced (RFC 3339 UTC).
    cursor        TEXT,
    synced_at     TEXT,
    PRIMARY KEY (account_id, id)
);

-- Single events and the occurrences of recurring ones in the sync window.
-- Times are RFC 3339 UTC; all-day events float (midnight UTC of their dates).
CREATE TABLE calendar_events (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id        TEXT    NOT NULL,
    calendar_id       TEXT    NOT NULL,
    remote_id         TEXT    NOT NULL,
    change_key        TEXT,
    series_id         TEXT,
    kind              TEXT    NOT NULL DEFAULT 'single',
    title             TEXT    NOT NULL DEFAULT '',
    location          TEXT    NOT NULL DEFAULT '',
    start_at          TEXT    NOT NULL,
    end_at            TEXT    NOT NULL,
    all_day           INTEGER NOT NULL DEFAULT 0,
    time_zone         TEXT,
    show_as           TEXT    NOT NULL DEFAULT 'busy',
    sensitivity       TEXT    NOT NULL DEFAULT 'normal',
    categories        TEXT    NOT NULL DEFAULT '[]',
    organizer_name    TEXT,
    organizer_address TEXT,
    is_organizer      INTEGER NOT NULL DEFAULT 0,
    attendees         TEXT    NOT NULL DEFAULT '[]',
    my_response       TEXT    NOT NULL DEFAULT 'none',
    reminder_minutes  INTEGER,
    online_url        TEXT,
    is_cancelled      INTEGER NOT NULL DEFAULT 0,
    preview           TEXT    NOT NULL DEFAULT '',
    has_attachments   INTEGER NOT NULL DEFAULT 0,
    -- Description, fetched when the event is opened; cleared when it changes.
    body_html         TEXT,
    UNIQUE (account_id, calendar_id, remote_id),
    FOREIGN KEY (account_id, calendar_id) REFERENCES calendars(account_id, id) ON DELETE CASCADE
);

CREATE INDEX calendar_events_by_time ON calendar_events (start_at, end_at);
