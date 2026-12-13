-- Planning offers Build it and Plan. Its "Findings only" port is gone: remove
-- it from each saved graph, including pinned run and switch graphs, along with
-- the steps only it led to (the shipped "Finish with findings").
CREATE TEMP TABLE m0142_definitions AS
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
      WHERE e.value ->> '$.port' = 'findings'
        AND n.value ->> '$.body.kind' = 'planning'
  );

CREATE TEMP TABLE m0142_edges AS
SELECT d.rowid AS graph, e.key AS position, e.value AS edge,
       e.value ->> '$.id' AS id, e.value ->> '$.from' AS source, e.value ->> '$.to' AS target,
       l.value ->> '$.onStop' AS on_stop,
       e.value ->> '$.port' = 'findings' AND EXISTS (
           SELECT 1 FROM json_each(d.definition, '$.nodes') n
           WHERE n.value ->> '$.id' = e.value ->> '$.from'
             AND n.value ->> '$.body.kind' = 'planning'
       ) AS obsolete
FROM m0142_definitions d, json_each(d.definition, '$.edges') e
LEFT JOIN json_each(d.definition, '$.attached.loops') l ON l.key = e.value ->> '$.id';

CREATE INDEX m0142_edges_graph ON m0142_edges(graph, source);

-- Prune steps after the removed port that have no other path from Planning or
-- a state action. Stage entry steps can also be entered directly, so they stay.
CREATE TEMP TABLE m0142_pruned AS
WITH RECURSIVE
routes (graph, source, target) AS (
    SELECT graph, source, target FROM m0142_edges WHERE NOT obsolete
    UNION ALL
    SELECT graph, source, on_stop FROM m0142_edges WHERE NOT obsolete AND on_stop IS NOT NULL
),
reachable (graph, node) AS (
    SELECT rowid, definition ->> '$.attached.start' FROM m0142_definitions
    UNION
    SELECT d.rowid, r.value ->> '$.thenNode'
    FROM m0142_definitions d, json_each(d.definition, '$.attached.stateActions') r
    WHERE r.value ->> '$.thenNode' IS NOT NULL
    UNION
    SELECT r.graph, r.target FROM routes r JOIN reachable p ON p.graph = r.graph AND p.node = r.source
),
from_findings (graph, node) AS (
    SELECT graph, target FROM m0142_edges WHERE obsolete
    UNION
    SELECT r.graph, r.target FROM routes r JOIN from_findings p ON p.graph = r.graph AND p.node = r.source
)
SELECT p.graph, p.node
FROM from_findings p
JOIN m0142_definitions d ON d.rowid = p.graph
WHERE NOT EXISTS (SELECT 1 FROM reachable r WHERE r.graph = p.graph AND r.node = p.node)
  AND NOT EXISTS (
      SELECT 1 FROM json_each(d.definition, '$.attached.nodes') n
      WHERE n.key = p.node AND n.value ->> '$.startsStage' = 1
  );

CREATE INDEX m0142_pruned_graph ON m0142_pruned(graph, node);

DELETE FROM m0142_edges AS e
WHERE e.obsolete OR EXISTS (
    SELECT 1 FROM m0142_pruned p WHERE p.graph = e.graph AND p.node IN (e.source, e.target)
);

UPDATE m0142_definitions AS d
SET definition = json_set(d.definition,
    '$.nodes', json((
        SELECT json_group_array(json(CASE WHEN n.value ->> '$.body.sessionFrom' IN (
            SELECT p.node FROM m0142_pruned p WHERE p.graph = d.rowid
        ) THEN json_remove(n.value, '$.body.sessionFrom') ELSE n.value END) ORDER BY n.key)
        FROM json_each(d.definition, '$.nodes') n
        WHERE n.value ->> '$.id' NOT IN (SELECT p.node FROM m0142_pruned p WHERE p.graph = d.rowid)
    )),
    '$.edges', json((
        SELECT json_group_array(json(e.edge) ORDER BY e.position) FROM m0142_edges e WHERE e.graph = d.rowid
    )),
    '$.attached.nodes', json((
        SELECT json_group_object(n.key, json(n.value))
        FROM json_each(d.definition, '$.attached.nodes') n
        WHERE n.key NOT IN (SELECT p.node FROM m0142_pruned p WHERE p.graph = d.rowid)
    )),
    '$.attached.loops', json((
        SELECT json_group_object(l.key, json(CASE WHEN l.value ->> '$.onStop' IN (
            SELECT p.node FROM m0142_pruned p WHERE p.graph = d.rowid
        ) THEN json_remove(l.value, '$.onStop') ELSE l.value END))
        FROM json_each(d.definition, '$.attached.loops') l
        WHERE EXISTS (SELECT 1 FROM m0142_edges e WHERE e.graph = d.rowid AND e.id = l.key)
    ))
);

-- A state action can reuse a pruned step's session; it starts its own instead.
UPDATE m0142_definitions AS d
SET definition = json_set(d.definition, '$.attached.stateActions', json((
    SELECT json_group_array(json(CASE WHEN r.value ->> '$.node.body.sessionFrom' IN (
        SELECT p.node FROM m0142_pruned p WHERE p.graph = d.rowid
    ) THEN json_remove(r.value, '$.node.body.sessionFrom') ELSE r.value END) ORDER BY r.key)
    FROM json_each(d.definition, '$.attached.stateActions') r
)))
WHERE json_type(d.definition, '$.attached.stateActions') = 'array';

CREATE INDEX m0142_definitions_kind_id ON m0142_definitions(kind, id);

UPDATE workflows AS w SET definition_json = d.definition
FROM m0142_definitions d WHERE d.kind = 'workflow' AND d.id = w.id;

UPDATE workflow_approvals AS wa SET definition_json = d.definition
FROM m0142_definitions d WHERE d.kind = 'approval' AND d.id = wa.workflow_id;

UPDATE stream_runs AS r
SET run_json = json_set(r.run_json, '$.switchTo.definition', json(d.definition), '$.switchToNode',
    (SELECT n.value ->> '$.id' FROM json_each(d.definition, '$.nodes') n
     WHERE n.value ->> '$.id' = r.run_json ->> '$.switchToNode'))
FROM m0142_definitions d WHERE d.kind = 'switch' AND d.id = r.id;

-- A run at a removed step goes back to Planning. Detach the old step's session
-- and action so a late callback can't settle or claim the new visit.
WITH changed AS (
    SELECT r.id, json_set(r.run_json, '$.definition', json(d.definition)) AS run_json,
           r.run_json ->> '$.cursor' IS NOT NULL AND NOT EXISTS (
               SELECT 1 FROM json_each(d.definition, '$.nodes') n
               WHERE n.value ->> '$.id' = r.run_json ->> '$.cursor'
           ) AS reset_cursor
    FROM stream_runs r JOIN m0142_definitions d ON d.kind = 'run' AND d.id = r.id
)
UPDATE stream_runs AS r
SET session_id = CASE WHEN c.reset_cursor THEN NULL ELSE r.session_id END,
    action_id = CASE WHEN c.reset_cursor THEN NULL ELSE r.action_id END,
    run_json = CASE WHEN c.reset_cursor THEN json_set(
        CASE WHEN c.run_json ->> '$.steps[#-1].status' = 'running' THEN json_set(
            c.run_json, '$.steps[#-1].status', 'interrupted',
            '$.steps[#-1].finishedAt', CAST(strftime('%s', 'now') AS INTEGER) * 1000
        ) ELSE c.run_json END,
        '$.cursor', c.run_json ->> '$.definition.attached.start',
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

DROP TABLE m0142_pruned;
DROP TABLE m0142_edges;
DROP TABLE m0142_definitions;

-- Hold is gone too. A held stream is a planning stream like any other.
UPDATE stream_workflows SET held = 0 WHERE held <> 0;
