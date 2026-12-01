-- Messages wait in the outbox until their send time (delayed send), and the
-- draft stays until the message is sent, so a cancelled send goes back to
-- it.  Rows are removed once sent: the server's Sent folder has the copy.
ALTER TABLE outbox ADD COLUMN cc_address  TEXT NOT NULL DEFAULT '';
ALTER TABLE outbox ADD COLUMN bcc_address TEXT NOT NULL DEFAULT '';
ALTER TABLE outbox ADD COLUMN reply_to_id INTEGER;
ALTER TABLE outbox ADD COLUMN draft_id    TEXT;
-- When to send (UTC, RFC 3339).
ALTER TABLE outbox ADD COLUMN send_at     TEXT;

-- Copies of everything sent so far (never read).
DELETE FROM outbox WHERE status = 'sent';

CREATE INDEX IF NOT EXISTS idx_outbox_draft ON outbox(draft_id);
