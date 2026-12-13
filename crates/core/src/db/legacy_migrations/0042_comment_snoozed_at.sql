-- When a comment was snoozed, so "until a newer comment" wakes on comments
-- posted after the snooze rather than after the comment itself. Existing
-- snoozes take their last update as the closest record of that moment.
ALTER TABLE comment_states ADD COLUMN snoozed_at INTEGER;
UPDATE comment_states SET snoozed_at = updated_at WHERE snoozed = 1;
