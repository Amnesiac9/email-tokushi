-- A draft closed with Save leaves the draft bar (it's still in Drafts and in
-- its conversation) until it's opened again.
ALTER TABLE drafts ADD COLUMN closed INTEGER NOT NULL DEFAULT 0;
