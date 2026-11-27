-- Server id of a draft's copy, for providers that track drafts by id
-- (Microsoft Graph).  IMAP finds drafts by their X-Draft-Id header instead.
ALTER TABLE drafts ADD COLUMN remote_id TEXT;
