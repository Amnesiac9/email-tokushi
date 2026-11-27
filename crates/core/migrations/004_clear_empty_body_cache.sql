-- Bodies cached as empty strings ('') arose when IMAP returned no fetch results
-- for stale/moved UIDs (ok_fetches=0).  Empty string is NOT NULL in SQLite, so
-- these rows were being served as cache "hits" and rendered as "(No content)".
-- Clear them so they are either re-fetched (if the UID reappears) or show the
-- proper "message not found" error.
UPDATE messages
SET body_html  = NULL,
    body_text  = NULL
WHERE (body_html IS NULL OR body_html  = '')
  AND (body_text IS NULL OR body_text  = '');
