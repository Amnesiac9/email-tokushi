-- Add server-side flag and pin state to the cached message metadata.
-- Both default to 0 (false) so existing rows are unaffected.
ALTER TABLE messages ADD COLUMN is_flagged INTEGER NOT NULL DEFAULT 0;
ALTER TABLE messages ADD COLUMN is_pinned  INTEGER NOT NULL DEFAULT 0;
