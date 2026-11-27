-- Store the RFC 2822 Message-ID header for each message so we can look it up
-- via the Microsoft Graph API (which indexes by internetMessageId).
-- Nullable because not every message has this header.
ALTER TABLE messages ADD COLUMN internet_message_id TEXT;
