-- `remote_id` is noted as soon as the server has the scheduled message (as
-- a draft that's to go at `send_at`); `held` once it was submitted, so the
-- server sends it itself, even while Tokushi isn't running.
ALTER TABLE outbox ADD COLUMN held INTEGER NOT NULL DEFAULT 0;
