-- Provider-neutral identity (see docs/PLAN.md, phase 2).
--
--   * accounts carry a provider kind and server config (NULL config = preset).
--   * folders are keyed by the provider's folder id (IMAP: mailbox path) and
--     have a separate display name.
--   * messages are keyed by (account, folder id, remote id); remote id is the
--     IMAP UID as text, or a Graph message id.  Local integer ids are kept.
--   * images and tags reference messages by local id and cascade on delete.
--   * per-folder sync state becomes an opaque, provider-owned JSON cursor.

ALTER TABLE accounts ADD COLUMN provider TEXT NOT NULL DEFAULT 'outlook';
ALTER TABLE accounts ADD COLUMN config   TEXT;

-- ── folders ─────────────────────────────────────────────────────────────────
CREATE TABLE folders_v2 (
    account_id  TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    id          TEXT NOT NULL,
    name        TEXT NOT NULL,
    delimiter   TEXT,
    special_use TEXT,
    PRIMARY KEY (account_id, id)
);
INSERT INTO folders_v2 (account_id, id, name, delimiter, special_use)
SELECT account_id, name, name, delimiter, special_use FROM folders;
DROP TABLE folders;
ALTER TABLE folders_v2 RENAME TO folders;

-- ── messages ────────────────────────────────────────────────────────────────
CREATE TABLE messages_v2 (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id          TEXT    NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    folder_id           TEXT    NOT NULL,
    remote_id           TEXT    NOT NULL,
    subject             TEXT,
    from_address        TEXT,
    from_name           TEXT,
    date_received       TEXT,
    is_read             INTEGER NOT NULL DEFAULT 0,
    is_flagged          INTEGER NOT NULL DEFAULT 0,
    is_pinned           INTEGER NOT NULL DEFAULT 0,
    is_completed        INTEGER NOT NULL DEFAULT 0,
    has_attachments     INTEGER NOT NULL DEFAULT 0,
    preview             TEXT,
    internet_message_id TEXT,
    body_html           TEXT,
    body_text           TEXT,
    fetched_at          TEXT,
    UNIQUE (account_id, folder_id, remote_id)
);
INSERT INTO messages_v2 (
    id, account_id, folder_id, remote_id, subject, from_address, from_name,
    date_received, is_read, is_flagged, is_pinned, is_completed, has_attachments,
    preview, internet_message_id, body_html, body_text, fetched_at
)
SELECT
    id, account_id, folder_name, CAST(uid AS TEXT), subject, from_address, from_name,
    date_received, is_read, is_flagged, is_pinned, is_completed, has_attachments,
    preview, internet_message_id, body_html, body_text, fetched_at
FROM messages;
DROP TABLE messages;
ALTER TABLE messages_v2 RENAME TO messages;
CREATE INDEX idx_messages_folder ON messages(account_id, folder_id, date_received DESC);
CREATE INDEX idx_messages_date   ON messages(account_id, date_received);

-- ── message_images ──────────────────────────────────────────────────────────
CREATE TABLE message_images_v2 (
    message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    content_id TEXT    NOT NULL,
    data_uri   TEXT    NOT NULL,
    PRIMARY KEY (message_id, content_id)
);
INSERT INTO message_images_v2 (message_id, content_id, data_uri)
SELECT m.id, i.content_id, i.data_uri
FROM message_images i
JOIN messages m
  ON m.account_id = i.account_id
 AND m.folder_id  = i.folder_name
 AND m.remote_id  = CAST(i.uid AS TEXT);
DROP TABLE message_images;
ALTER TABLE message_images_v2 RENAME TO message_images;

-- ── message_tags ────────────────────────────────────────────────────────────
CREATE TABLE message_tags_v2 (
    message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    tag        TEXT    NOT NULL,
    position   INTEGER NOT NULL,
    PRIMARY KEY (message_id, tag)
);
INSERT INTO message_tags_v2 (message_id, tag, position)
SELECT m.id, t.tag, t.position
FROM message_tags t
JOIN messages m
  ON m.account_id = t.account_id
 AND m.folder_id  = t.folder_name
 AND m.remote_id  = CAST(t.uid AS TEXT);
DROP TABLE message_tags;
ALTER TABLE message_tags_v2 RENAME TO message_tags;

-- ── per-folder sync cursor ──────────────────────────────────────────────────
CREATE TABLE folder_sync (
    account_id     TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    folder_id      TEXT NOT NULL,
    cursor         TEXT,
    last_synced_at TEXT,
    PRIMARY KEY (account_id, folder_id)
);
INSERT INTO folder_sync (account_id, folder_id, cursor, last_synced_at)
SELECT account_id, folder_name,
       json_object('uid_validity', uid_validity, 'last_uid', last_uid),
       last_synced_at
FROM sync_state;
DROP TABLE sync_state;

-- ── drafts ──────────────────────────────────────────────────────────────────
CREATE TABLE drafts_v2 (
    id              TEXT    PRIMARY KEY,
    account_id      TEXT    NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    reply_to_id     INTEGER,
    folder_id       TEXT,
    to_address      TEXT    NOT NULL DEFAULT '',
    subject         TEXT    NOT NULL DEFAULT '',
    body_html       TEXT,
    body_text       TEXT    NOT NULL DEFAULT '',
    in_reply_to     TEXT,
    is_html_capable INTEGER NOT NULL DEFAULT 1,
    created_at      TEXT    NOT NULL DEFAULT (datetime('now')),
    updated_at      TEXT    NOT NULL DEFAULT (datetime('now'))
);
INSERT INTO drafts_v2 (
    id, account_id, reply_to_id, folder_id, to_address, subject, body_html,
    body_text, in_reply_to, is_html_capable, created_at, updated_at
)
SELECT
    d.id, d.account_id,
    (SELECT m.id FROM messages m
      WHERE m.account_id = d.account_id
        AND m.folder_id  = d.folder_name
        AND m.remote_id  = CAST(d.reply_to_uid AS TEXT)),
    d.folder_name, d.to_address, d.subject, d.body_html,
    d.body_text, d.in_reply_to, d.is_html_capable, d.created_at, d.updated_at
FROM drafts d;
DROP TABLE drafts;
ALTER TABLE drafts_v2 RENAME TO drafts;
CREATE INDEX idx_drafts_account ON drafts(account_id, updated_at DESC);
