-- Seed a shared Prepare PR node and insert an automatic `prepare-pr` step
-- before `open-pr` in the shipped Semi-automatic workflow, its approved copy,
-- active runs, and queued switches (only when the shipped `check:clean -> open-pr`
-- edge is still intact and `prepare-pr` is not already present).

INSERT OR IGNORE INTO shared_nodes (id, revision, settings_json, created_at, updated_at)
VALUES (
    '00000000-0000-7003-8000-000000000012',
    1,
    '{"name":"Prepare PR","purpose":"prepare_pull_request","provider":null,"model":null,"effort":null,"instructions":"Prepare this branch to open a pull request. Follow the repository''s instructions (such as AGENTS.md or CLAUDE.md): run any required checks, update generated files or documentation if required, and fix any issues that come up. Inspect the changes against the base branch (including uncommitted changes) and read the repository''s pull request template if one exists. Don''t push or open the pull request on GitHub. Return a JSON object with `title` (plain pull request title, no quotes or formatting) and `body` (Markdown pull request description following the repository''s template, or ## Summary, ## Changes, and ## Testing if there is no template; don''t add a line that closes an issue).","prompt":{"plainText":false,"parameters":[],"resultSchema":null},"taskDefinitionId":null,"executionPolicy":{"kind":"ordinary"},"resultSchema":"{\"type\":\"object\",\"properties\":{\"title\":{\"type\":\"string\",\"description\":\"Plain pull request title without quotes or markdown formatting.\"},\"body\":{\"type\":\"string\",\"description\":\"Markdown pull request description following the repository''s pull request template when present. Do not include a line that closes an issue.\"}},\"required\":[\"title\",\"body\"],\"additionalProperties\":false}","outputs":["title","body"]}',
    0,
    0
);

UPDATE workflows
SET definition_json = json_set(
        json_insert(
            json_insert(
                definition_json,
                '$.nodes[#]',
                json('{"id":"prepare-pr","label":"Prepare PR","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Prepare this branch to open a pull request. Follow the repository''s instructions (such as AGENTS.md or CLAUDE.md): run any required checks, update generated files or documentation if required, and fix any issues that come up. Inspect the changes against the base branch (including uncommitted changes) and read the repository''s pull request template if one exists. Don''t push or open the pull request on GitHub. Return a JSON object with `title` (plain pull request title, no quotes or formatting) and `body` (Markdown pull request description following the repository''s template, or ## Summary, ## Changes, and ## Testing if there is no template; don''t add a line that closes an issue).","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":"{\"type\":\"object\",\"properties\":{\"title\":{\"type\":\"string\",\"description\":\"Plain pull request title without quotes or markdown formatting.\"},\"body\":{\"type\":\"string\",\"description\":\"Markdown pull request description following the repository''s pull request template when present. Do not include a line that closes an issue.\"}},\"required\":[\"title\",\"body\"],\"additionalProperties\":false}","outputs":["title","body"],"purpose":"prepare_pull_request","sessionFrom":null},"shared":{"nodeId":"00000000-0000-7003-8000-000000000012","revision":1,"overrides":[]}}')
            ),
            '$.edges[#]',
            json('{"id":"prepare-pr:next","from":"prepare-pr","port":"next","to":"open-pr"}')
        ),
        '$.attached.nodes."prepare-pr"',
        json('{"stage":"local_review","startsStage":false,"automatic":true,"whileChanged":false,"timeLimitMinutes":null}'),
        '$.edges[' || (
            SELECT e.key FROM json_each(workflows.definition_json, '$.edges') e
            WHERE json_extract(e.value, '$.from') = 'check'
                AND json_extract(e.value, '$.port') = 'clean'
                AND json_extract(e.value, '$.to') = 'open-pr'
        ) || '].to',
        'prepare-pr'
    )
WHERE id = '00000000-0000-7002-8000-000000000002'
    AND json_extract(definition_json, '$.attached.nodes."prepare-pr"') IS NULL
    AND EXISTS (
        SELECT 1 FROM json_each(workflows.definition_json, '$.edges') e
        WHERE json_extract(e.value, '$.from') = 'check'
            AND json_extract(e.value, '$.port') = 'clean'
            AND json_extract(e.value, '$.to') = 'open-pr'
    );

UPDATE workflow_approvals
SET definition_json = json_set(
        json_insert(
            json_insert(
                definition_json,
                '$.nodes[#]',
                json('{"id":"prepare-pr","label":"Prepare PR","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Prepare this branch to open a pull request. Follow the repository''s instructions (such as AGENTS.md or CLAUDE.md): run any required checks, update generated files or documentation if required, and fix any issues that come up. Inspect the changes against the base branch (including uncommitted changes) and read the repository''s pull request template if one exists. Don''t push or open the pull request on GitHub. Return a JSON object with `title` (plain pull request title, no quotes or formatting) and `body` (Markdown pull request description following the repository''s template, or ## Summary, ## Changes, and ## Testing if there is no template; don''t add a line that closes an issue).","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":"{\"type\":\"object\",\"properties\":{\"title\":{\"type\":\"string\",\"description\":\"Plain pull request title without quotes or markdown formatting.\"},\"body\":{\"type\":\"string\",\"description\":\"Markdown pull request description following the repository''s pull request template when present. Do not include a line that closes an issue.\"}},\"required\":[\"title\",\"body\"],\"additionalProperties\":false}","outputs":["title","body"],"purpose":"prepare_pull_request","sessionFrom":null},"shared":{"nodeId":"00000000-0000-7003-8000-000000000012","revision":1,"overrides":[]}}')
            ),
            '$.edges[#]',
            json('{"id":"prepare-pr:next","from":"prepare-pr","port":"next","to":"open-pr"}')
        ),
        '$.attached.nodes."prepare-pr"',
        json('{"stage":"local_review","startsStage":false,"automatic":true,"whileChanged":false,"timeLimitMinutes":null}'),
        '$.edges[' || (
            SELECT e.key FROM json_each(workflow_approvals.definition_json, '$.edges') e
            WHERE json_extract(e.value, '$.from') = 'check'
                AND json_extract(e.value, '$.port') = 'clean'
                AND json_extract(e.value, '$.to') = 'open-pr'
        ) || '].to',
        'prepare-pr'
    )
WHERE workflow_id = '00000000-0000-7002-8000-000000000002'
    AND json_extract(definition_json, '$.attached.nodes."prepare-pr"') IS NULL
    AND EXISTS (
        SELECT 1 FROM json_each(workflow_approvals.definition_json, '$.edges') e
        WHERE json_extract(e.value, '$.from') = 'check'
            AND json_extract(e.value, '$.port') = 'clean'
            AND json_extract(e.value, '$.to') = 'open-pr'
    );

UPDATE stream_runs
SET run_json = json_set(
        json_insert(
            json_insert(
                run_json,
                '$.definition.nodes[#]',
                json('{"id":"prepare-pr","label":"Prepare PR","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Prepare this branch to open a pull request. Follow the repository''s instructions (such as AGENTS.md or CLAUDE.md): run any required checks, update generated files or documentation if required, and fix any issues that come up. Inspect the changes against the base branch (including uncommitted changes) and read the repository''s pull request template if one exists. Don''t push or open the pull request on GitHub. Return a JSON object with `title` (plain pull request title, no quotes or formatting) and `body` (Markdown pull request description following the repository''s template, or ## Summary, ## Changes, and ## Testing if there is no template; don''t add a line that closes an issue).","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":"{\"type\":\"object\",\"properties\":{\"title\":{\"type\":\"string\",\"description\":\"Plain pull request title without quotes or markdown formatting.\"},\"body\":{\"type\":\"string\",\"description\":\"Markdown pull request description following the repository''s pull request template when present. Do not include a line that closes an issue.\"}},\"required\":[\"title\",\"body\"],\"additionalProperties\":false}","outputs":["title","body"],"purpose":"prepare_pull_request","sessionFrom":null},"shared":{"nodeId":"00000000-0000-7003-8000-000000000012","revision":1,"overrides":[]}}')
            ),
            '$.definition.edges[#]',
            json('{"id":"prepare-pr:next","from":"prepare-pr","port":"next","to":"open-pr"}')
        ),
        '$.definition.attached.nodes."prepare-pr"',
        json('{"stage":"local_review","startsStage":false,"automatic":true,"whileChanged":false,"timeLimitMinutes":null}'),
        '$.definition.edges[' || (
            SELECT e.key FROM json_each(stream_runs.run_json, '$.definition.edges') e
            WHERE json_extract(e.value, '$.from') = 'check'
                AND json_extract(e.value, '$.port') = 'clean'
                AND json_extract(e.value, '$.to') = 'open-pr'
        ) || '].to',
        'prepare-pr'
    )
WHERE active = 1
    AND workflow_id = '00000000-0000-7002-8000-000000000002'
    AND json_extract(run_json, '$.definition.attached.nodes."prepare-pr"') IS NULL
    AND EXISTS (
        SELECT 1 FROM json_each(stream_runs.run_json, '$.definition.edges') e
        WHERE json_extract(e.value, '$.from') = 'check'
            AND json_extract(e.value, '$.port') = 'clean'
            AND json_extract(e.value, '$.to') = 'open-pr'
    );

UPDATE stream_runs
SET run_json = json_set(
        json_insert(
            json_insert(
                run_json,
                '$.switchTo.definition.nodes[#]',
                json('{"id":"prepare-pr","label":"Prepare PR","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Prepare this branch to open a pull request. Follow the repository''s instructions (such as AGENTS.md or CLAUDE.md): run any required checks, update generated files or documentation if required, and fix any issues that come up. Inspect the changes against the base branch (including uncommitted changes) and read the repository''s pull request template if one exists. Don''t push or open the pull request on GitHub. Return a JSON object with `title` (plain pull request title, no quotes or formatting) and `body` (Markdown pull request description following the repository''s template, or ## Summary, ## Changes, and ## Testing if there is no template; don''t add a line that closes an issue).","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":"{\"type\":\"object\",\"properties\":{\"title\":{\"type\":\"string\",\"description\":\"Plain pull request title without quotes or markdown formatting.\"},\"body\":{\"type\":\"string\",\"description\":\"Markdown pull request description following the repository''s pull request template when present. Do not include a line that closes an issue.\"}},\"required\":[\"title\",\"body\"],\"additionalProperties\":false}","outputs":["title","body"],"purpose":"prepare_pull_request","sessionFrom":null},"shared":{"nodeId":"00000000-0000-7003-8000-000000000012","revision":1,"overrides":[]}}')
            ),
            '$.switchTo.definition.edges[#]',
            json('{"id":"prepare-pr:next","from":"prepare-pr","port":"next","to":"open-pr"}')
        ),
        '$.switchTo.definition.attached.nodes."prepare-pr"',
        json('{"stage":"local_review","startsStage":false,"automatic":true,"whileChanged":false,"timeLimitMinutes":null}'),
        '$.switchTo.definition.edges[' || (
            SELECT e.key FROM json_each(stream_runs.run_json, '$.switchTo.definition.edges') e
            WHERE json_extract(e.value, '$.from') = 'check'
                AND json_extract(e.value, '$.port') = 'clean'
                AND json_extract(e.value, '$.to') = 'open-pr'
        ) || '].to',
        'prepare-pr'
    )
WHERE active = 1
    AND json_extract(run_json, '$.switchTo.definition.id') = '00000000-0000-7002-8000-000000000002'
    AND json_extract(run_json, '$.switchTo.definition.attached.nodes."prepare-pr"') IS NULL
    AND EXISTS (
        SELECT 1 FROM json_each(stream_runs.run_json, '$.switchTo.definition.edges') e
        WHERE json_extract(e.value, '$.from') = 'check'
            AND json_extract(e.value, '$.port') = 'clean'
            AND json_extract(e.value, '$.to') = 'open-pr'
    );
