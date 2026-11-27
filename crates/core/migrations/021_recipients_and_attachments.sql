-- Recipients ("Name <addr>, ..."), for reply-all and the message header.
-- NULL until the message is next synced.
ALTER TABLE messages ADD COLUMN to_addresses TEXT;
ALTER TABLE messages ADD COLUMN cc_addresses TEXT;

-- Cc / Bcc on drafts.
ALTER TABLE drafts ADD COLUMN cc_address  TEXT NOT NULL DEFAULT '';
ALTER TABLE drafts ADD COLUMN bcc_address TEXT NOT NULL DEFAULT '';

-- Files attached to a draft, kept until it's sent or discarded.  Not tied to
-- the drafts row by a foreign key: a file can be attached before the draft
-- is first saved.
CREATE TABLE draft_attachments (
    id           TEXT    PRIMARY KEY,
    draft_id     TEXT    NOT NULL,
    name         TEXT    NOT NULL,
    content_type TEXT    NOT NULL,
    size         INTEGER NOT NULL,
    data         BLOB    NOT NULL,
    created_at   TEXT    NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX idx_draft_attachments_draft ON draft_attachments (draft_id);
