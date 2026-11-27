-- Bodies cached before the quoted-printable / base64 decoder fix (v0.1.1)
-- are stored as raw encoded bytes and will render incorrectly.
-- Clear them so they are re-fetched from IMAP with the corrected parser.
UPDATE messages SET body_html = NULL, body_text = NULL, fetched_at = datetime('now');
