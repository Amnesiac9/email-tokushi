CREATE TABLE IF NOT EXISTS account_settings (
    account_id    TEXT PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    sync_lookback TEXT NOT NULL DEFAULT '3_months',
    sync_mode     TEXT NOT NULL DEFAULT '30_min',
    updated_at    TEXT NOT NULL DEFAULT (datetime('now'))
);
