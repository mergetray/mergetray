-- Transform each saved graph in place, including pinned run and switch graphs.
CREATE TEMP TABLE m0140_definitions AS
WITH definitions (kind, id, definition) AS (
    SELECT 'workflow', id, definition_json FROM workflows
    UNION ALL SELECT 'approval', workflow_id, definition_json FROM workflow_approvals
    UNION ALL SELECT 'run', id, run_json -> '$.definition' FROM stream_runs WHERE active = 1
    UNION ALL SELECT 'switch', id, run_json -> '$.switchTo.definition' FROM stream_runs WHERE active = 1
)
SELECT *
FROM definitions d
WHERE json_type(d.definition, '$.attached') = 'object'
  AND EXISTS (
      SELECT 1 FROM json_each(d.definition, '$.edges') e
      JOIN json_each(d.definition, '$.nodes') n ON n.value ->> '$.id' = e.value ->> '$.from'
      WHERE e.value ->> '$.port' = 'address'
        AND n.value ->> '$.body.kind' = 'your_turn'
        AND n.value ->> '$.body.task' = 'respond_to_pull_request'
  );

CREATE TEMP TABLE m0140_edges AS
SELECT d.rowid AS graph, e.key AS position, e.value AS edge,
       e.value ->> '$.id' AS id, e.value ->> '$.from' AS source, e.value ->> '$.to' AS target,
       l.value ->> '$.onStop' AS on_stop,
       e.value ->> '$.port' = 'address' AND EXISTS (
           SELECT 1 FROM json_each(d.definition, '$.nodes') n
           WHERE n.value ->> '$.id' = e.value ->> '$.from'
             AND n.value ->> '$.body.kind' = 'your_turn'
             AND n.value ->> '$.body.task' = 'respond_to_pull_request'
       ) AS obsolete
FROM m0140_definitions d, json_each(d.definition, '$.edges') e
LEFT JOIN json_each(d.definition, '$.attached.loops') l ON l.key = e.value ->> '$.id';

CREATE INDEX m0140_edges_graph ON m0140_edges(graph, source);

-- Reuse the exact node links from 0138's Semi-automatic rules.
CREATE TEMP TABLE m0140_rules AS
SELECT r.key AS position, r.value AS rule, r.value ->> '$.id' AS id
FROM workflows w, json_each(w.definition_json, '$.attached.stateActions') r
WHERE w.id = '00000000-0000-7002-8000-000000000002'
  AND r.value ->> '$.id' IN (
      'pr-conflicts', 'pr-failing-checks', 'pr-changes-requested',
      'pr-review-comments', 'pr-merge-base', 'pr-rebase-branch'
  )
  AND (r.value ->> '$.node.shared.nodeId' IS NULL OR EXISTS (
      SELECT 1 FROM shared_nodes s WHERE s.id = r.value ->> '$.node.shared.nodeId'
  ));

-- A legacy graph with no rules gets the shipped PR actions. The fix actions
-- continue at the first step after its old Address step when one exists.
WITH handoffs AS (
    SELECT d.rowid AS graph, (
        SELECT next.target
        FROM m0140_edges removed
        JOIN m0140_edges next ON next.graph = removed.graph AND next.source = removed.target
        WHERE removed.graph = d.rowid AND removed.obsolete AND NOT next.obsolete
          AND next.target <> next.source AND next.target IS NOT d.definition ->> '$.attached.start'
        ORDER BY removed.position, next.position
        LIMIT 1
    ) AS target
    FROM m0140_definitions d
    WHERE coalesce(json_array_length(d.definition, '$.attached.stateActions'), 0) = 0
)
UPDATE m0140_definitions AS d
SET definition = json_set(d.definition, '$.attached.stateActions', json((
    SELECT json_group_array(json_set(r.rule, '$.automatic', json('false'), '$.timeLimitMinutes', NULL,
        '$.thenNode', CASE WHEN r.id IN ('pr-failing-checks', 'pr-changes-requested', 'pr-review-comments')
                          THEN h.target END) ORDER BY r.position)
    FROM m0140_rules r
    WHERE NOT EXISTS (SELECT 1 FROM json_each(d.definition, '$.nodes') n WHERE n.value ->> '$.id' = r.id)
)))
FROM handoffs h
WHERE d.rowid = h.graph;

-- Prune descendants of the removed route that have no remaining path from
-- Planning or a state action. Stage entry steps can also be entered directly.
CREATE TEMP TABLE m0140_pruned AS
WITH RECURSIVE
routes (graph, source, target) AS (
    SELECT graph, source, target FROM m0140_edges WHERE NOT obsolete
    UNION ALL
    SELECT graph, source, on_stop FROM m0140_edges WHERE NOT obsolete AND on_stop IS NOT NULL
),
reachable (graph, node) AS (
    SELECT rowid, definition ->> '$.attached.start' FROM m0140_definitions
    UNION
    SELECT d.rowid, r.value ->> '$.thenNode'
    FROM m0140_definitions d, json_each(d.definition, '$.attached.stateActions') r
    WHERE r.value ->> '$.thenNode' IS NOT NULL
    UNION
    SELECT r.graph, r.target FROM routes r JOIN reachable p ON p.graph = r.graph AND p.node = r.source
),
from_address (graph, node) AS (
    SELECT graph, target FROM m0140_edges WHERE obsolete
    UNION
    SELECT r.graph, r.target FROM routes r JOIN from_address p ON p.graph = r.graph AND p.node = r.source
)
SELECT p.graph, p.node
FROM from_address p
JOIN m0140_definitions d ON d.rowid = p.graph
WHERE NOT EXISTS (SELECT 1 FROM reachable r WHERE r.graph = p.graph AND r.node = p.node)
  AND NOT EXISTS (
      SELECT 1 FROM json_each(d.definition, '$.attached.nodes') n
      WHERE n.key = p.node AND n.value ->> '$.startsStage' = 1
  );

CREATE INDEX m0140_pruned_graph ON m0140_pruned(graph, node);

DELETE FROM m0140_edges AS e
WHERE e.obsolete OR EXISTS (
    SELECT 1 FROM m0140_pruned p WHERE p.graph = e.graph AND p.node IN (e.source, e.target)
);

UPDATE m0140_definitions AS d
SET definition = json_set(d.definition,
    '$.nodes', json((
        SELECT json_group_array(json(CASE WHEN n.value ->> '$.body.sessionFrom' IN (
            SELECT p.node FROM m0140_pruned p WHERE p.graph = d.rowid
        ) THEN json_remove(n.value, '$.body.sessionFrom') ELSE n.value END) ORDER BY n.key)
        FROM json_each(d.definition, '$.nodes') n
        WHERE n.value ->> '$.id' NOT IN (SELECT p.node FROM m0140_pruned p WHERE p.graph = d.rowid)
    )),
    '$.edges', json((
        SELECT json_group_array(json(e.edge) ORDER BY e.position) FROM m0140_edges e WHERE e.graph = d.rowid
    )),
    '$.attached.nodes', json((
        SELECT json_group_object(n.key, json(n.value))
        FROM json_each(d.definition, '$.attached.nodes') n
        WHERE n.key NOT IN (SELECT p.node FROM m0140_pruned p WHERE p.graph = d.rowid)
    )),
    '$.attached.loops', json((
        SELECT json_group_object(l.key, json(CASE WHEN l.value ->> '$.onStop' IN (
            SELECT p.node FROM m0140_pruned p WHERE p.graph = d.rowid
        ) THEN json_remove(l.value, '$.onStop') ELSE l.value END))
        FROM json_each(d.definition, '$.attached.loops') l
        WHERE EXISTS (SELECT 1 FROM m0140_edges e WHERE e.graph = d.rowid AND e.id = l.key)
    )),
    '$.attached.stateActions', json((
        SELECT json_group_array(json(CASE WHEN r.value ->> '$.node.body.sessionFrom' IN (
            SELECT p.node FROM m0140_pruned p WHERE p.graph = d.rowid
        ) THEN json_remove(r.value, '$.node.body.sessionFrom') ELSE r.value END) ORDER BY r.key)
        FROM json_each(d.definition, '$.attached.stateActions') r
    ))
);

CREATE INDEX m0140_definitions_kind_id ON m0140_definitions(kind, id);

UPDATE workflows AS w SET definition_json = d.definition
FROM m0140_definitions d WHERE d.kind = 'workflow' AND d.id = w.id;

UPDATE workflow_approvals AS wa SET definition_json = d.definition
FROM m0140_definitions d WHERE d.kind = 'approval' AND d.id = wa.workflow_id;

UPDATE stream_runs AS r
SET run_json = json_set(r.run_json, '$.switchTo.definition', json(d.definition), '$.switchToNode',
    (SELECT n.value ->> '$.id' FROM json_each(d.definition, '$.nodes') n
     WHERE n.value ->> '$.id' = r.run_json ->> '$.switchToNode'))
FROM m0140_definitions d WHERE d.kind = 'switch' AND d.id = r.id;

-- Only pre-state-action Manual and Semi-automatic runs can move to an
-- approved revision. An unapproved draft is never used for an active run.
CREATE TEMP TABLE m0140_run_updates AS
SELECT r.id, coalesce(wa.definition_json, d.definition) AS definition,
       coalesce(wa.revision, r.run_json ->> '$.revision') AS revision
FROM stream_runs r
LEFT JOIN m0140_definitions d ON d.kind = 'run' AND d.id = r.id
LEFT JOIN workflow_approvals wa ON wa.workflow_id = r.workflow_id
    AND r.workflow_id IN ('00000000-0000-7002-8000-000000000001', '00000000-0000-7002-8000-000000000002')
    AND coalesce(json_array_length(r.run_json, '$.definition.attached.stateActions'), 0) = 0
    AND json_array_length(wa.definition_json, '$.attached.stateActions') > 0
WHERE r.active = 1 AND (d.id IS NOT NULL OR wa.workflow_id IS NOT NULL);

-- A removed cursor returns to the PR entry step. Detach the old step's
-- session and action so a late callback cannot settle or claim the new visit.
WITH changed AS (
    SELECT r.id, json_set(r.run_json, '$.definition', json(u.definition), '$.revision', u.revision) AS run_json,
           r.run_json ->> '$.cursor' IS NOT NULL AND NOT EXISTS (
               SELECT 1 FROM json_each(u.definition, '$.nodes') n
               WHERE n.value ->> '$.id' = r.run_json ->> '$.cursor'
           ) AS reset_cursor
    FROM stream_runs r JOIN m0140_run_updates u ON u.id = r.id
)
UPDATE stream_runs AS r
SET session_id = CASE WHEN c.reset_cursor THEN NULL ELSE r.session_id END,
    action_id = CASE WHEN c.reset_cursor THEN NULL ELSE r.action_id END,
    run_json = CASE WHEN c.reset_cursor THEN json_set(
        CASE WHEN c.run_json ->> '$.steps[#-1].status' = 'running' THEN json_set(
            c.run_json, '$.steps[#-1].status', 'interrupted',
            '$.steps[#-1].finishedAt', CAST(strftime('%s', 'now') AS INTEGER) * 1000
        ) ELSE c.run_json END,
        '$.cursor', coalesce((
            SELECT p.key FROM json_each(c.run_json, '$.definition.attached.nodes') p
            WHERE p.value ->> '$.stage' = 'pull_request' AND p.value ->> '$.startsStage' = 1
            LIMIT 1
        ), c.run_json ->> '$.definition.attached.start'),
        '$.visit', min((c.run_json ->> '$.visit') + 1, 4294967295),
        '$.state', 'needs_you',
        '$.detail', NULL,
        '$.personStarted', json('false'),
        '$.agent', NULL,
        '$.activeStateAction', NULL,
        '$.switchToNode', NULL,
        '$.commentIds', json_array()
    ) ELSE c.run_json END
FROM changed c WHERE c.id = r.id;

DROP TABLE m0140_run_updates;
DROP TABLE m0140_pruned;
DROP TABLE m0140_rules;
DROP TABLE m0140_edges;
DROP TABLE m0140_definitions;
