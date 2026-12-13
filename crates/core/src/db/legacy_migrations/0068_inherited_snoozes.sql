-- A snooze covers its own stream, or its whole branch for the streams under
-- it. Existing snoozes keep their stream: earlier parent snoozes were copied
-- onto each descendant, and those copies stay as the children's own.
ALTER TABLE streams ADD COLUMN snooze_scope TEXT CHECK (snooze_scope IN ('stream', 'branch'));
UPDATE streams SET snooze_scope = 'stream' WHERE attention = 'snoozed';
UPDATE streams SET snoozed_at = updated_at WHERE attention = 'snoozed' AND snoozed_at IS NULL;

-- When the stream was last explicitly woken: snoozes that began earlier no
-- longer defer it, though an ancestor's can still defer the rest of its branch.
ALTER TABLE streams ADD COLUMN woken_at INTEGER;
