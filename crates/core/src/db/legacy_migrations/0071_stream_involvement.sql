ALTER TABLE streams ADD COLUMN involvement_override TEXT CHECK (involvement_override IN ('yours', 'team'));
ALTER TABLE streams ADD COLUMN involvement_engaged INTEGER NOT NULL DEFAULT 0 CHECK (involvement_engaged IN (0, 1));
UPDATE streams SET involvement_engaged = 1 WHERE id IN (
    SELECT stream_id FROM pull_requests WHERE json_extract(snapshot_json, '$.viewerReview') IS NOT NULL
       OR json_extract(snapshot_json, '$.viewerMentioned') = 1
);
