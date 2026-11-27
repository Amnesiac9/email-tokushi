-- Conversation (thread) each message belongs to, as the provider reports it:
-- Graph `conversationId`; IMAP the thread's root Message-ID (first entry of
-- References, else In-Reply-To, else the message's own Message-ID).
ALTER TABLE messages ADD COLUMN conversation_id TEXT;
CREATE INDEX idx_messages_conversation ON messages (account_id, conversation_id);
