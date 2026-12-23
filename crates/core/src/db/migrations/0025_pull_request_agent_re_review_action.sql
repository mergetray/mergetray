-- "Re-review #N with the agent" had no button on streams using the shipped
-- Manual and Semi-automatic workflows. They get a person-started State ->
-- Action rule on `pr_agent_re_review_needed` that copies their Agent review.
--
-- Saved, approved, active-run and queued-switch copies all get it, edited ones
-- included, unless Agent review was removed or a rule for that state exists.
-- The revision stays: active runs and approvals pin their own copies.
--
-- A linked step takes its shared node's name, so Re-review gets a shared node
-- of its own, starting from the current Agent review node. A copy linked to
-- anything else becomes a workflow-only step.
CREATE TEMP TABLE m0025_definitions AS
WITH definitions (kind, owner, definition) AS (
    SELECT 'workflow', id, definition_json FROM workflows
    UNION ALL SELECT 'approval', workflow_id, definition_json FROM workflow_approvals
    UNION ALL SELECT 'run', id, run_json -> '$.definition' FROM stream_runs WHERE active = 1
    UNION ALL SELECT 'switch', id, run_json -> '$.switchTo.definition' FROM stream_runs WHERE active = 1
)
SELECT d.kind, d.owner, d.definition, (
    SELECT r.value ->> '$.node' FROM json_each(d.definition, '$.attached.stateActions') r
    WHERE r.value ->> '$.id' = 'pr-agent-review'
      AND r.value ->> '$.state' = 'pr_agent_review_needed'
      AND r.value ->> '$.node.body.purpose' = 'local_review'
) AS review
FROM definitions d
WHERE d.definition ->> '$.id' IN (
        '00000000-0000-7002-8000-000000000001',
        '00000000-0000-7002-8000-000000000002'
    )
  AND NOT EXISTS (
      SELECT 1 FROM json_each(d.definition, '$.attached.stateActions') r
      WHERE r.value ->> '$.state' = 'pr_agent_re_review_needed'
         OR r.value ->> '$.id' = 'pr-agent-re-review'
  )
  AND NOT EXISTS (
      SELECT 1 FROM json_each(d.definition, '$.nodes') n
      WHERE n.value ->> '$.id' = 'pr-agent-re-review'
  );

DELETE FROM m0025_definitions WHERE review IS NULL;

INSERT INTO shared_nodes (id, revision, settings_json, created_at, updated_at)
SELECT '00000000-0000-7003-8000-000000000013', 1,
       json_set(settings_json, '$.name', 'Re-review'), created_at, updated_at
FROM shared_nodes
WHERE id = '00000000-0000-7003-8000-000000000006'
  AND archived_at IS NULL
  AND EXISTS (
      SELECT 1 FROM m0025_definitions d
      WHERE d.review ->> '$.shared.nodeId' = '00000000-0000-7003-8000-000000000006'
  );

UPDATE m0025_definitions
SET review = CASE
    WHEN review ->> '$.shared.nodeId' = '00000000-0000-7003-8000-000000000006'
        AND EXISTS (
            SELECT 1 FROM shared_nodes WHERE id = '00000000-0000-7003-8000-000000000013'
        )
    THEN json_set(review,
        '$.shared.nodeId', '00000000-0000-7003-8000-000000000013',
        '$.shared.revision', 1)
    ELSE json_remove(review, '$.shared')
END;

UPDATE m0025_definitions
SET definition = json_insert(definition, '$.attached.stateActions[#]', json_object(
    'id', 'pr-agent-re-review',
    'state', 'pr_agent_re_review_needed',
    'automatic', json('false'),
    'thenNode', NULL,
    'timeLimitMinutes', NULL,
    'node', json_set(json(review), '$.id', 'pr-agent-re-review', '$.label', 'Re-review')
));

UPDATE workflows SET definition_json = d.definition
FROM m0025_definitions d WHERE d.kind = 'workflow' AND d.owner = workflows.id;

UPDATE workflow_approvals SET definition_json = d.definition
FROM m0025_definitions d WHERE d.kind = 'approval' AND d.owner = workflow_approvals.workflow_id;

UPDATE stream_runs SET run_json = json_set(run_json, '$.definition', json(d.definition))
FROM m0025_definitions d WHERE d.kind = 'run' AND d.owner = stream_runs.id;

UPDATE stream_runs SET run_json = json_set(run_json, '$.switchTo.definition', json(d.definition))
FROM m0025_definitions d WHERE d.kind = 'switch' AND d.owner = stream_runs.id;

DROP TABLE m0025_definitions;
