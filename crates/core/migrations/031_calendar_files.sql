-- Calendar files (`.ics`) attached to an email now count as its calendar
-- data, also in Outlook accounts and without a METHOD.  Emails recorded as
-- having none while one of their files is a calendar file are looked at
-- again when opened.
UPDATE messages SET calendar_data = NULL
 WHERE calendar_data = ''
   AND attachments IS NOT NULL
   AND (lower(attachments) LIKE '%.ics"%'
        OR lower(attachments) LIKE '%text/calendar%'
        OR lower(attachments) LIKE '%application/ics%');
