-- Files attached to a message (JSON list of `MessageAttachment`), recorded
-- when its body is fetched or its attachments are listed.  NULL: not listed.
ALTER TABLE messages ADD COLUMN attachments TEXT;

-- Mail loaded from beyond the sync window on request is kept until this time
-- (RFC 3339 UTC), so a sync cycle doesn't prune it while it's being read.
ALTER TABLE messages ADD COLUMN keep_until TEXT;

-- Messages in the folder on the server, including mail outside the window.
ALTER TABLE folders ADD COLUMN server_total INTEGER;
