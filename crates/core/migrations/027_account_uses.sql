-- Each account can be used for mail, its calendars, or both, and can have a
-- name.  (Allowing an address once per kind of account, instead of once,
-- needs the table rebuilt with foreign keys off: `Store::migrate` does that,
-- as migrations here run inside a transaction.)
ALTER TABLE accounts ADD COLUMN label        TEXT;
ALTER TABLE accounts ADD COLUMN use_mail     INTEGER NOT NULL DEFAULT 1;
ALTER TABLE accounts ADD COLUMN use_calendar INTEGER NOT NULL DEFAULT 1;
