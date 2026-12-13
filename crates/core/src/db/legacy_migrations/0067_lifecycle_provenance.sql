-- Why a stream sits under its parent: required work, or a PR built on the
-- parent's PR. Existing nesting stays work until a PR observation says otherwise.
ALTER TABLE streams ADD COLUMN parent_relation TEXT NOT NULL DEFAULT 'work'
    CHECK (parent_relation IN ('work', 'stack'));

-- How and when a done stream was closed. Older closures keep an unknown reason.
ALTER TABLE streams ADD COLUMN closure_reason TEXT CHECK (closure_reason IN ('resolved', 'cancelled'));
ALTER TABLE streams ADD COLUMN closed_at INTEGER;
ALTER TABLE streams ADD COLUMN closed_by TEXT;

UPDATE streams SET
    closed_at = coalesce((
        SELECT e.occurred_at FROM events e
        WHERE e.stream_id = streams.id AND e.kind = 'attention_changed'
          AND json_extract(e.payload_json, '$.to') = 'done'
        ORDER BY e.occurred_at DESC, e.rowid DESC LIMIT 1
    ), updated_at),
    closed_by = (
        SELECT a.actor FROM events e JOIN actions a ON a.id = e.action_id
        WHERE e.stream_id = streams.id AND e.kind = 'attention_changed'
          AND json_extract(e.payload_json, '$.to') = 'done'
        ORDER BY e.occurred_at DESC, e.rowid DESC LIMIT 1
    )
WHERE attention = 'done';
