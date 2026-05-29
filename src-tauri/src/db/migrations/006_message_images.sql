-- Separate cache table for inline (cid:) images so the body HTML can be stored
-- and returned without the large base64 data URIs inlined, enabling fast display
-- of email text while images are loaded lazily on the frontend.
CREATE TABLE IF NOT EXISTS message_images (
    account_id   TEXT    NOT NULL,
    folder_name  TEXT    NOT NULL,
    uid          INTEGER NOT NULL,
    content_id   TEXT    NOT NULL,   -- normalised: lower-case, no angle brackets
    data_uri     TEXT    NOT NULL,   -- "data:image/...;base64,..."
    PRIMARY KEY (account_id, folder_name, uid, content_id)
);
