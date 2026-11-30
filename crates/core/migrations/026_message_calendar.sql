-- The meeting message (iCalendar) in a downloaded email: '' when it has
-- none, NULL when the body was cached before this was recorded.
ALTER TABLE messages ADD COLUMN calendar_data TEXT;
