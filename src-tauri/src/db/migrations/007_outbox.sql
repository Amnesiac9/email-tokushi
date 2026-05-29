CREATE TABLE IF NOT EXISTS outbox (
    id          TEXT PRIMARY KEY,
    account_id  TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    to_address  TEXT NOT NULL,
    subject     TEXT NOT NULL,
    body_html   TEXT,
    body_text   TEXT NOT NULL,
    in_reply_to TEXT,
    status      TEXT NOT NULL DEFAULT 'pending',  -- pending | sending | sent | failed
    error_msg   TEXT,
    created_at  TEXT NOT NULL DEFAULT (datetime('now')),
    sent_at     TEXT
);

CREATE INDEX IF NOT EXISTS idx_outbox_account
    ON outbox(account_id, status, created_at DESC);
