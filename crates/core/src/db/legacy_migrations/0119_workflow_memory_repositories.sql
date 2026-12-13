-- Recover the repository from the admitted run, then from the stream it worked
-- in: seeded person-started workflows have no repository of their own, and
-- older runs have no repository snapshot.
UPDATE workflow_memory AS memory
SET note_json = json_set(memory.note_json, '$.repositoryId', (
    SELECT coalesce(
        json_extract(run.run_json, '$.repositoryId'),
        (SELECT repository_id FROM streams WHERE id = run.stream_id),
        json_extract(run.run_json, '$.definition.repositoryId'),
        CASE WHEN json_array_length(run.run_json, '$.definition.repositoryIds') = 1
             THEN json_extract(run.run_json, '$.definition.repositoryIds[0]') END
    )
    FROM workflow_runs AS run WHERE run.id = memory.run_id
));

CREATE INDEX workflow_memory_repository_recent ON workflow_memory(
    workflow_id, json_extract(note_json, '$.repositoryId'), recorded_at DESC
);
