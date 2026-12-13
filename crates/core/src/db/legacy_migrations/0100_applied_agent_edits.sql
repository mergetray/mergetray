-- Agents' context edits now land at once, as versions, and wait for a
-- person to accept or undo them a turn at a time. `batch` groups one turn's edits.
ALTER TABLE context_proposals ADD COLUMN batch TEXT NOT NULL DEFAULT '';
-- Proposals from before were never applied; set them aside.
UPDATE context_proposals SET status = 'rejected', decided_at = created_at WHERE status IN ('pending', 'superseded');
