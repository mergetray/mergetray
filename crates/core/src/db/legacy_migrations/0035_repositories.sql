-- Rename rewrites foreign keys only with the modern behavior.
PRAGMA legacy_alter_table = OFF;
-- Projects are now called repositories, in the schema and in stored JSON.
ALTER TABLE projects RENAME TO repositories;
DROP INDEX projects_repo;
CREATE UNIQUE INDEX repositories_repo ON repositories (lower(github_owner), lower(github_name));

ALTER TABLE streams RENAME COLUMN project_id TO repository_id;
DROP INDEX streams_project;
CREATE INDEX streams_repository ON streams (repository_id);
ALTER TABLE events RENAME COLUMN project_id TO repository_id;
ALTER TABLE environments RENAME COLUMN project_id TO repository_id;
ALTER TABLE actions RENAME COLUMN project_id TO repository_id;
ALTER TABLE automations RENAME COLUMN project_id TO repository_id;

UPDATE events SET kind = 'repository_commands_updated' WHERE kind = 'project_commands_updated';
UPDATE events SET kind = 'repository_registered' WHERE kind = 'project_registered';
UPDATE events SET kind = 'register_repository' WHERE kind = 'register_project';
UPDATE events SET kind = 'run_repository_command' WHERE kind = 'run_project_command';
UPDATE events SET kind = 'set_repository_commands' WHERE kind = 'set_project_commands';
UPDATE actions SET kind = 'repository_commands_updated' WHERE kind = 'project_commands_updated';
UPDATE actions SET kind = 'repository_registered' WHERE kind = 'project_registered';
UPDATE actions SET kind = 'register_repository' WHERE kind = 'register_project';
UPDATE actions SET kind = 'run_repository_command' WHERE kind = 'run_project_command';
UPDATE actions SET kind = 'set_repository_commands' WHERE kind = 'set_project_commands';

-- Our own serialized records use the new names: `projectId` keys, a stored
-- repository under `project`, the `project` event-filter scope, and renamed
-- action, outcome, and event tags. JSON copied verbatim from elsewhere (task
-- schemas and results, tool descriptors, permissions, provider requests and
-- items) is left as observed, and a monitor's deployment `project` is read
-- through a serde alias rather than rewritten.
UPDATE events SET payload_json = (
    WITH RECURSIVE
        edit(n, fullkey, path, key, atom) AS (
            SELECT row_number() OVER (ORDER BY id DESC), fullkey, path, key, atom FROM json_tree(events.payload_json)
            WHERE (key = 'projectId'
                    OR (key = 'project' AND type = 'object')
                    OR (key = 'scope' AND atom = 'project')
                    OR (key = 'type' AND atom IN ('register_project', 'set_project_commands', 'run_project_command',
                        'project_registered', 'project_commands_updated', 'project_commands_saved')))
                AND NOT (fullkey GLOB '*.resultSchema[.[]*' OR fullkey GLOB '*.descriptor[.[]*'
                    OR fullkey GLOB '*.permissions[.[]*' OR fullkey GLOB '*.request[.[]*'
                    OR fullkey GLOB '*.item[.[]*' OR fullkey GLOB '*.value[.[]*')
        ),
        fold(n, doc) AS (
            SELECT 0, events.payload_json
            UNION ALL
            SELECT fold.n + 1, CASE edit.key
                WHEN 'projectId' THEN json_set(json_remove(fold.doc, edit.fullkey), edit.path || '.repositoryId', fold.doc -> edit.fullkey)
                WHEN 'project' THEN json_set(json_remove(fold.doc, edit.fullkey), edit.path || '.repository', fold.doc -> edit.fullkey)
                ELSE json_set(fold.doc, edit.fullkey, replace(edit.atom, 'project', 'repository'))
            END
            FROM fold JOIN edit ON edit.n = fold.n + 1
        )
    SELECT doc FROM fold ORDER BY n DESC LIMIT 1
) WHERE payload_json LIKE '%project%';

UPDATE actions SET arguments_json = (
    WITH RECURSIVE
        edit(n, fullkey, path, key, atom) AS (
            SELECT row_number() OVER (ORDER BY id DESC), fullkey, path, key, atom FROM json_tree(actions.arguments_json)
            WHERE (key = 'projectId'
                    OR (key = 'project' AND type = 'object')
                    OR (key = 'scope' AND atom = 'project')
                    OR (key = 'type' AND atom IN ('register_project', 'set_project_commands', 'run_project_command',
                        'project_registered', 'project_commands_updated', 'project_commands_saved')))
                AND NOT (fullkey GLOB '*.resultSchema[.[]*' OR fullkey GLOB '*.descriptor[.[]*'
                    OR fullkey GLOB '*.permissions[.[]*' OR fullkey GLOB '*.request[.[]*'
                    OR fullkey GLOB '*.item[.[]*' OR fullkey GLOB '*.value[.[]*')
        ),
        fold(n, doc) AS (
            SELECT 0, actions.arguments_json
            UNION ALL
            SELECT fold.n + 1, CASE edit.key
                WHEN 'projectId' THEN json_set(json_remove(fold.doc, edit.fullkey), edit.path || '.repositoryId', fold.doc -> edit.fullkey)
                WHEN 'project' THEN json_set(json_remove(fold.doc, edit.fullkey), edit.path || '.repository', fold.doc -> edit.fullkey)
                ELSE json_set(fold.doc, edit.fullkey, replace(edit.atom, 'project', 'repository'))
            END
            FROM fold JOIN edit ON edit.n = fold.n + 1
        )
    SELECT doc FROM fold ORDER BY n DESC LIMIT 1
) WHERE arguments_json LIKE '%project%';

UPDATE actions SET outcome_json = (
    WITH RECURSIVE
        edit(n, fullkey, path, key, atom) AS (
            SELECT row_number() OVER (ORDER BY id DESC), fullkey, path, key, atom FROM json_tree(actions.outcome_json)
            WHERE (key = 'projectId'
                    OR (key = 'project' AND type = 'object')
                    OR (key = 'scope' AND atom = 'project')
                    OR (key = 'type' AND atom IN ('register_project', 'set_project_commands', 'run_project_command',
                        'project_registered', 'project_commands_updated', 'project_commands_saved')))
                AND NOT (fullkey GLOB '*.resultSchema[.[]*' OR fullkey GLOB '*.descriptor[.[]*'
                    OR fullkey GLOB '*.permissions[.[]*' OR fullkey GLOB '*.request[.[]*'
                    OR fullkey GLOB '*.item[.[]*' OR fullkey GLOB '*.value[.[]*')
        ),
        fold(n, doc) AS (
            SELECT 0, actions.outcome_json
            UNION ALL
            SELECT fold.n + 1, CASE edit.key
                WHEN 'projectId' THEN json_set(json_remove(fold.doc, edit.fullkey), edit.path || '.repositoryId', fold.doc -> edit.fullkey)
                WHEN 'project' THEN json_set(json_remove(fold.doc, edit.fullkey), edit.path || '.repository', fold.doc -> edit.fullkey)
                ELSE json_set(fold.doc, edit.fullkey, replace(edit.atom, 'project', 'repository'))
            END
            FROM fold JOIN edit ON edit.n = fold.n + 1
        )
    SELECT doc FROM fold ORDER BY n DESC LIMIT 1
) WHERE outcome_json LIKE '%project%';

UPDATE automations SET definition_json = (
    WITH RECURSIVE
        edit(n, fullkey, path, key, atom) AS (
            SELECT row_number() OVER (ORDER BY id DESC), fullkey, path, key, atom FROM json_tree(automations.definition_json)
            WHERE (key = 'projectId'
                    OR (key = 'project' AND type = 'object')
                    OR (key = 'scope' AND atom = 'project')
                    OR (key = 'type' AND atom IN ('register_project', 'set_project_commands', 'run_project_command',
                        'project_registered', 'project_commands_updated', 'project_commands_saved')))
                AND NOT (fullkey GLOB '*.resultSchema[.[]*' OR fullkey GLOB '*.descriptor[.[]*'
                    OR fullkey GLOB '*.permissions[.[]*' OR fullkey GLOB '*.request[.[]*'
                    OR fullkey GLOB '*.item[.[]*' OR fullkey GLOB '*.value[.[]*')
        ),
        fold(n, doc) AS (
            SELECT 0, automations.definition_json
            UNION ALL
            SELECT fold.n + 1, CASE edit.key
                WHEN 'projectId' THEN json_set(json_remove(fold.doc, edit.fullkey), edit.path || '.repositoryId', fold.doc -> edit.fullkey)
                WHEN 'project' THEN json_set(json_remove(fold.doc, edit.fullkey), edit.path || '.repository', fold.doc -> edit.fullkey)
                ELSE json_set(fold.doc, edit.fullkey, replace(edit.atom, 'project', 'repository'))
            END
            FROM fold JOIN edit ON edit.n = fold.n + 1
        )
    SELECT doc FROM fold ORDER BY n DESC LIMIT 1
) WHERE definition_json LIKE '%project%';

UPDATE automation_runs SET definition_json = (
    WITH RECURSIVE
        edit(n, fullkey, path, key, atom) AS (
            SELECT row_number() OVER (ORDER BY id DESC), fullkey, path, key, atom FROM json_tree(automation_runs.definition_json)
            WHERE (key = 'projectId'
                    OR (key = 'project' AND type = 'object')
                    OR (key = 'scope' AND atom = 'project')
                    OR (key = 'type' AND atom IN ('register_project', 'set_project_commands', 'run_project_command',
                        'project_registered', 'project_commands_updated', 'project_commands_saved')))
                AND NOT (fullkey GLOB '*.resultSchema[.[]*' OR fullkey GLOB '*.descriptor[.[]*'
                    OR fullkey GLOB '*.permissions[.[]*' OR fullkey GLOB '*.request[.[]*'
                    OR fullkey GLOB '*.item[.[]*' OR fullkey GLOB '*.value[.[]*')
        ),
        fold(n, doc) AS (
            SELECT 0, automation_runs.definition_json
            UNION ALL
            SELECT fold.n + 1, CASE edit.key
                WHEN 'projectId' THEN json_set(json_remove(fold.doc, edit.fullkey), edit.path || '.repositoryId', fold.doc -> edit.fullkey)
                WHEN 'project' THEN json_set(json_remove(fold.doc, edit.fullkey), edit.path || '.repository', fold.doc -> edit.fullkey)
                ELSE json_set(fold.doc, edit.fullkey, replace(edit.atom, 'project', 'repository'))
            END
            FROM fold JOIN edit ON edit.n = fold.n + 1
        )
    SELECT doc FROM fold ORDER BY n DESC LIMIT 1
) WHERE definition_json LIKE '%project%';

UPDATE automation_runs SET event_json = (
    WITH RECURSIVE
        edit(n, fullkey, path, key, atom) AS (
            SELECT row_number() OVER (ORDER BY id DESC), fullkey, path, key, atom FROM json_tree(automation_runs.event_json)
            WHERE (key = 'projectId'
                    OR (key = 'project' AND type = 'object')
                    OR (key = 'scope' AND atom = 'project')
                    OR (key = 'type' AND atom IN ('register_project', 'set_project_commands', 'run_project_command',
                        'project_registered', 'project_commands_updated', 'project_commands_saved')))
                AND NOT (fullkey GLOB '*.resultSchema[.[]*' OR fullkey GLOB '*.descriptor[.[]*'
                    OR fullkey GLOB '*.permissions[.[]*' OR fullkey GLOB '*.request[.[]*'
                    OR fullkey GLOB '*.item[.[]*' OR fullkey GLOB '*.value[.[]*')
        ),
        fold(n, doc) AS (
            SELECT 0, automation_runs.event_json
            UNION ALL
            SELECT fold.n + 1, CASE edit.key
                WHEN 'projectId' THEN json_set(json_remove(fold.doc, edit.fullkey), edit.path || '.repositoryId', fold.doc -> edit.fullkey)
                WHEN 'project' THEN json_set(json_remove(fold.doc, edit.fullkey), edit.path || '.repository', fold.doc -> edit.fullkey)
                ELSE json_set(fold.doc, edit.fullkey, replace(edit.atom, 'project', 'repository'))
            END
            FROM fold JOIN edit ON edit.n = fold.n + 1
        )
    SELECT doc FROM fold ORDER BY n DESC LIMIT 1
) WHERE event_json LIKE '%project%';

UPDATE oracle_batches SET data_json = (
    WITH RECURSIVE
        edit(n, fullkey, path, key, atom) AS (
            SELECT row_number() OVER (ORDER BY id DESC), fullkey, path, key, atom FROM json_tree(oracle_batches.data_json)
            WHERE (key = 'projectId'
                    OR (key = 'project' AND type = 'object')
                    OR (key = 'scope' AND atom = 'project')
                    OR (key = 'type' AND atom IN ('register_project', 'set_project_commands', 'run_project_command',
                        'project_registered', 'project_commands_updated', 'project_commands_saved')))
                AND NOT (fullkey GLOB '*.resultSchema[.[]*' OR fullkey GLOB '*.descriptor[.[]*'
                    OR fullkey GLOB '*.permissions[.[]*' OR fullkey GLOB '*.request[.[]*'
                    OR fullkey GLOB '*.item[.[]*' OR fullkey GLOB '*.value[.[]*')
        ),
        fold(n, doc) AS (
            SELECT 0, oracle_batches.data_json
            UNION ALL
            SELECT fold.n + 1, CASE edit.key
                WHEN 'projectId' THEN json_set(json_remove(fold.doc, edit.fullkey), edit.path || '.repositoryId', fold.doc -> edit.fullkey)
                WHEN 'project' THEN json_set(json_remove(fold.doc, edit.fullkey), edit.path || '.repository', fold.doc -> edit.fullkey)
                ELSE json_set(fold.doc, edit.fullkey, replace(edit.atom, 'project', 'repository'))
            END
            FROM fold JOIN edit ON edit.n = fold.n + 1
        )
    SELECT doc FROM fold ORDER BY n DESC LIMIT 1
) WHERE data_json LIKE '%project%';
