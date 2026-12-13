CREATE TABLE task_mappings_new (
    rule TEXT PRIMARY KEY,
    definition_id TEXT REFERENCES task_definitions(id)
);
INSERT INTO task_mappings_new SELECT rule, definition_id FROM task_mappings;
DROP TABLE task_mappings;
ALTER TABLE task_mappings_new RENAME TO task_mappings;
