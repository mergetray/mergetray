CREATE INDEX oracle_tool_results_history ON oracle_tool_results(oracle_id, recorded_at, item_id);
CREATE INDEX oracle_batches_history ON oracle_batches(oracle_id, id);
CREATE INDEX oracle_batches_state ON oracle_batches(oracle_id, json_extract(data_json, '$.state'));
ALTER TABLE oracle_batches ADD COLUMN recovery_pending INTEGER NOT NULL DEFAULT 0 CHECK(recovery_pending IN (0, 1));
UPDATE oracle_batches SET recovery_pending = 1
WHERE json_extract(data_json, '$.state') = 'running'
   OR (json_extract(data_json, '$.state') = 'cancelled' AND EXISTS (
       SELECT 1 FROM json_each(data_json, '$.steps')
       WHERE json_extract(value, '$.action') IS NOT NULL
         AND json_extract(value, '$.outcome') IS NULL
         AND json_extract(value, '$.error') IS NULL
   ));
CREATE INDEX oracle_batches_recovery ON oracle_batches(id) WHERE recovery_pending = 1;
