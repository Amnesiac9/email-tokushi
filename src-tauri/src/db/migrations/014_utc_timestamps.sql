-- Normalise stored timestamps to UTC.  Dates were stored as RFC 3339 with the
-- sender's offset, so ORDER BY date_received sorted mixed time zones wrongly.
-- SQLite's strftime converts any "+HH:MM" / "Z" suffix to UTC.
UPDATE messages
SET date_received = strftime('%Y-%m-%dT%H:%M:%S+00:00', date_received)
WHERE date_received IS NOT NULL
  AND strftime('%Y-%m-%dT%H:%M:%S+00:00', date_received) IS NOT NULL;

-- last_synced_at was written with datetime('now') ("YYYY-MM-DD HH:MM:SS", UTC
-- but without a zone marker); switch to RFC 3339 so the frontend parses it as UTC.
UPDATE sync_state
SET last_synced_at = strftime('%Y-%m-%dT%H:%M:%SZ', last_synced_at)
WHERE last_synced_at IS NOT NULL
  AND strftime('%Y-%m-%dT%H:%M:%SZ', last_synced_at) IS NOT NULL;
