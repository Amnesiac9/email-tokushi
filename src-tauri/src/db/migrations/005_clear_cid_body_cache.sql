-- Bodies cached before inline-image support was added still contain raw
-- cid: references that render as broken images.  Clearing them forces a
-- re-fetch so the new parser can substitute data URIs in their place.
UPDATE messages
SET body_html = NULL,
    body_text = NULL
WHERE body_html LIKE '%cid:%';
