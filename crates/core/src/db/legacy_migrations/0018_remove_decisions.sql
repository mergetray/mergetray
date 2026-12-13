-- Keep action history readable after removing the old outcome variant.
UPDATE actions SET outcome_json = NULL WHERE kind IN ('raise_decision', 'resolve_decision');
DELETE FROM events WHERE kind IN ('decision_raised', 'decision_resolved');
DROP TABLE decisions;
