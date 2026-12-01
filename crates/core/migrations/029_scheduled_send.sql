-- Scheduled send: chosen with Send later (not the account's short delay).
-- `remote_id`: the server holds it and sends it itself (Outlook), so it goes
-- even while Tokushi isn't running.
ALTER TABLE outbox ADD COLUMN scheduled INTEGER NOT NULL DEFAULT 0;
ALTER TABLE outbox ADD COLUMN remote_id TEXT;
