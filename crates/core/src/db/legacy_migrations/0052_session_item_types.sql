-- Summary and readiness queries should not scan command output and reasoning.
CREATE INDEX session_items_type ON session_items (session_id, json_extract(item_json, '$.type'), seq);
