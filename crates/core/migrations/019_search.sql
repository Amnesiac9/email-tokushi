-- Full-text search over cached messages: subject, sender, preview and the
-- cached plain-text body.  External content (rows live in `messages`),
-- kept in step by triggers.
CREATE VIRTUAL TABLE messages_fts USING fts5(
    subject, from_name, from_address, preview, body_text,
    content = 'messages', content_rowid = 'id',
    tokenize = 'unicode61 remove_diacritics 2'
);

CREATE TRIGGER messages_fts_insert AFTER INSERT ON messages BEGIN
    INSERT INTO messages_fts (rowid, subject, from_name, from_address, preview, body_text)
    VALUES (new.id, new.subject, new.from_name, new.from_address, new.preview, new.body_text);
END;

CREATE TRIGGER messages_fts_delete AFTER DELETE ON messages BEGIN
    INSERT INTO messages_fts (messages_fts, rowid, subject, from_name, from_address, preview, body_text)
    VALUES ('delete', old.id, old.subject, old.from_name, old.from_address, old.preview, old.body_text);
END;

CREATE TRIGGER messages_fts_update AFTER UPDATE OF subject, from_name, from_address, preview, body_text ON messages BEGIN
    INSERT INTO messages_fts (messages_fts, rowid, subject, from_name, from_address, preview, body_text)
    VALUES ('delete', old.id, old.subject, old.from_name, old.from_address, old.preview, old.body_text);
    INSERT INTO messages_fts (rowid, subject, from_name, from_address, preview, body_text)
    VALUES (new.id, new.subject, new.from_name, new.from_address, new.preview, new.body_text);
END;

INSERT INTO messages_fts (messages_fts) VALUES ('rebuild');
