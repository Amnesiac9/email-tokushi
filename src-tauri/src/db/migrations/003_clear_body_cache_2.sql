-- Bodies cached with the broken MIME boundary parser (case-insensitive
-- boundary matching, missing nested multipart support) are stored with
-- raw QP-encoded content or MIME-boundary artefacts visible as text.
-- Clear them so they are re-fetched with the corrected parser (v0.1.2).
UPDATE messages SET body_html = NULL, body_text = NULL, fetched_at = datetime('now');
