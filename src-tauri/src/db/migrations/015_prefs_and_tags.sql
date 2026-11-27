-- App/UI preferences previously kept in the webview's localStorage.
-- One JSON document per key ('settings', 'folder_prefs', 'tag_defs').
CREATE TABLE IF NOT EXISTS app_prefs (
    key        TEXT PRIMARY KEY,
    value      TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);

-- Local message tags (previously localStorage).  `position` preserves the
-- order tags were applied in; the UI shows the most recent one.
CREATE TABLE IF NOT EXISTS message_tags (
    account_id  TEXT    NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    folder_name TEXT    NOT NULL,
    uid         INTEGER NOT NULL,
    tag         TEXT    NOT NULL,
    position    INTEGER NOT NULL,
    PRIMARY KEY (account_id, folder_name, uid, tag)
);
