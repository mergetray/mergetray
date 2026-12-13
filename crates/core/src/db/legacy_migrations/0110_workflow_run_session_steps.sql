-- Keep session membership searchable without reopening past run snapshots.
CREATE TABLE workflow_run_session_steps (
    run_id TEXT NOT NULL REFERENCES workflow_runs(id) ON DELETE CASCADE,
    step_index INTEGER NOT NULL,
    stream_id TEXT NOT NULL,
    session_id TEXT NOT NULL,
    turn_id TEXT,
    PRIMARY KEY (run_id, step_index)
) STRICT, WITHOUT ROWID;

INSERT INTO workflow_run_session_steps
SELECT run.id, step.key, run.stream_id,
       json_extract(step.value, '$.sessionId'), json_extract(step.value, '$.turnId')
FROM workflow_runs run, json_each(run.run_json, '$.steps') step
WHERE run.stream_id IS NOT NULL AND json_extract(step.value, '$.sessionId') IS NOT NULL;

CREATE INDEX workflow_run_session_steps_lookup
ON workflow_run_session_steps(stream_id, session_id, turn_id);

CREATE TRIGGER workflow_run_session_steps_insert AFTER INSERT ON workflow_runs
WHEN new.stream_id IS NOT NULL
BEGIN
    INSERT INTO workflow_run_session_steps
    SELECT new.id, step.key, new.stream_id,
           json_extract(step.value, '$.sessionId'), json_extract(step.value, '$.turnId')
    FROM json_each(new.run_json, '$.steps') step
    WHERE json_extract(step.value, '$.sessionId') IS NOT NULL;
END;

CREATE TRIGGER workflow_run_session_steps_update AFTER UPDATE OF run_json, stream_id ON workflow_runs
WHEN old.stream_id IS NOT new.stream_id
     OR json_extract(old.run_json, '$.steps') IS NOT json_extract(new.run_json, '$.steps')
BEGIN
    DELETE FROM workflow_run_session_steps WHERE run_id = old.id;
    INSERT INTO workflow_run_session_steps
    SELECT new.id, step.key, new.stream_id,
           json_extract(step.value, '$.sessionId'), json_extract(step.value, '$.turnId')
    FROM json_each(new.run_json, '$.steps') step
    WHERE new.stream_id IS NOT NULL AND json_extract(step.value, '$.sessionId') IS NOT NULL;
END;
