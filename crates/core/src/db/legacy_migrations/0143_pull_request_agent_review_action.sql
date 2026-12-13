-- Your own pull request that no agent has reviewed (one an agent opened in
-- its own shell, say) can get an agent review. The shipped Manual and
-- Semi-automatic workflows get a person-started State -> Action rule on
-- `pr_agent_review_needed` that runs a copy of the workflow's own review
-- step. Sync posts the finished review to the pull request.
--
-- Saved, approved and active-run copies all get it, where the `review` step
-- is still a local review and no rule for that state exists yet.
CREATE TEMP TABLE m0143_definitions AS
WITH definitions (kind, id, definition) AS (
    SELECT 'workflow', id, definition_json FROM workflows
    UNION ALL SELECT 'approval', workflow_id, definition_json FROM workflow_approvals
    UNION ALL SELECT 'run', id, run_json -> '$.definition' FROM stream_runs WHERE active = 1
)
SELECT d.kind, d.id, d.definition, (
    SELECT n.value FROM json_each(d.definition, '$.nodes') n
    WHERE n.value ->> '$.id' = 'review'
      AND n.value ->> '$.body.kind' = 'agent_task'
      AND n.value ->> '$.body.purpose' = 'local_review'
) AS review
FROM definitions d
WHERE d.definition ->> '$.id' IN (
        '00000000-0000-7002-8000-000000000001',
        '00000000-0000-7002-8000-000000000002'
    )
  AND json_type(d.definition, '$.attached') = 'object'
  AND NOT EXISTS (
      SELECT 1 FROM json_each(d.definition, '$.attached.stateActions') r
      WHERE r.value ->> '$.state' = 'pr_agent_review_needed'
         OR r.value ->> '$.id' = 'pr-agent-review'
  )
  AND NOT EXISTS (
      SELECT 1 FROM json_each(d.definition, '$.nodes') n
      WHERE n.value ->> '$.id' = 'pr-agent-review'
  );

DELETE FROM m0143_definitions WHERE review IS NULL;

UPDATE m0143_definitions
SET definition = json_set(definition, '$.attached.stateActions', json_insert(
    coalesce(definition -> '$.attached.stateActions', json_array()),
    '$[#]',
    json_object(
        'id', 'pr-agent-review',
        'state', 'pr_agent_review_needed',
        'automatic', json('false'),
        'thenNode', NULL,
        'timeLimitMinutes', NULL,
        'node', json_set(json(review), '$.id', 'pr-agent-review', '$.label', 'Agent review')
    )
));

UPDATE workflows AS w SET definition_json = d.definition
FROM m0143_definitions d WHERE d.kind = 'workflow' AND d.id = w.id;

UPDATE workflow_approvals AS wa SET definition_json = d.definition
FROM m0143_definitions d WHERE d.kind = 'approval' AND d.id = wa.workflow_id;

UPDATE stream_runs AS r SET run_json = json_set(r.run_json, '$.definition', json(d.definition))
FROM m0143_definitions d WHERE d.kind = 'run' AND d.id = r.id;

DROP TABLE m0143_definitions;
