-- Exact unread tracking checks final output once per finished turn.
CREATE INDEX session_items_final_answer ON session_items (session_id, turn_id)
WHERE json_extract(item_json, '$.type') = 'agent_message'
  AND json_extract(item_json, '$.finalAnswer') = 1;
