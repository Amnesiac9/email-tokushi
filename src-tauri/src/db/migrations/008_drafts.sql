CREATE TABLE IF NOT EXISTS drafts (
    id              TEXT    PRIMARY KEY,
    account_id      TEXT    NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    reply_to_uid    INTEGER,            -- UID of the message being replied to (NULL for new compose)
    folder_name     TEXT,               -- IMAP folder of the original message
    to_address      TEXT    NOT NULL DEFAULT '',
    subject         TEXT    NOT NULL DEFAULT '',
    body_html       TEXT,
    body_text       TEXT    NOT NULL DEFAULT '',
    in_reply_to     TEXT,               -- Message-ID of the original for threading
    is_html_capable INTEGER NOT NULL DEFAULT 1,  -- 0 = plain-text mode only
    created_at      TEXT    NOT NULL DEFAULT (datetime('now')),
    updated_at      TEXT    NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_drafts_account
    ON drafts(account_id, updated_at DESC);
