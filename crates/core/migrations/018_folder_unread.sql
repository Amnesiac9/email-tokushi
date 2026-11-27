-- Unread counts: the server's count at the last folder sync, and the cache's
-- unread count at that moment.  Shown as server + (cache now - base), so
-- local reads and newly synced mail update the badge between syncs.
ALTER TABLE folders ADD COLUMN server_unread INTEGER;
ALTER TABLE folders ADD COLUMN unread_base   INTEGER;
