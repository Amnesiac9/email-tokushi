-- Track Exchange Online's $FollowUpComplete keyword (Outlook "Mark as Complete").
-- Defaults to 0 so existing rows are unaffected.
ALTER TABLE messages ADD COLUMN is_completed INTEGER NOT NULL DEFAULT 0;
