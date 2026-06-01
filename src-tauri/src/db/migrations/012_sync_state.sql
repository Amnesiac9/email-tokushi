CREATE TABLE IF NOT EXISTS sync_state (
    account_id      TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    folder_name     TEXT NOT NULL,
    last_uid        INTEGER NOT NULL DEFAULT 0,
    uid_validity    INTEGER NOT NULL DEFAULT 0,
    last_synced_at  TEXT,
    PRIMARY KEY (account_id, folder_name)
);
