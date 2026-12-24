-- An agent's answer used to count as handled once it was read. It now counts
-- as handled only through sessions.reviewed_turn_id. Carry the old meaning
-- over once: an open session whose answers since its review cursor were all
-- read is reviewed up to its latest finished turn, so upgrading doesn't move
-- it into Needs you. Answers still unread stay unhandled, as they were.
UPDATE sessions AS s
SET reviewed_turn_id = (
    SELECT t.turn_id FROM session_turns t
    WHERE t.session_id = s.id AND t.status != 'in_progress'
    ORDER BY t.status = 'completed' DESC, t.completed_at DESC, t.rowid DESC LIMIT 1)
WHERE s.ended_at IS NULL
AND EXISTS (SELECT 1 FROM session_turns t WHERE t.session_id = s.id AND t.status != 'in_progress')
AND NOT EXISTS (
    SELECT 1 FROM session_turns t
    WHERE t.session_id = s.id AND t.status != 'in_progress'
    AND t.rowid > COALESCE((SELECT r.rowid FROM session_turns r
        WHERE r.session_id = s.id AND r.turn_id = s.reviewed_turn_id), 0)
    AND EXISTS (SELECT 1 FROM session_items i WHERE i.session_id = t.session_id AND i.turn_id = t.turn_id
        AND json_extract(i.item_json, '$.type') = 'agent_message'
        AND json_extract(i.item_json, '$.finalAnswer') = 1
        -- Turns a workflow run still owns aren't the person's to review.
        AND NOT EXISTS (SELECT 1 FROM workflow_run_session_steps step
            JOIN workflow_runs wr ON wr.id = step.run_id
            JOIN streams st ON st.id = s.stream_id
            WHERE step.stream_id = s.stream_id AND step.session_id = i.session_id AND step.turn_id = i.turn_id
            AND (wr.status != 'succeeded'
                 OR json_extract(wr.run_json, '$.needsAttention') = 1
                 OR json_extract(wr.run_json, '$.reviewedAt') IS NOT NULL
                 OR st.attention = 'done')))
    AND NOT EXISTS (SELECT 1 FROM read_marks m WHERE m.stream_id = s.stream_id
        AND m.source = json_object('type', 'session_output', 'sessionId', t.session_id, 'turnId', t.turn_id)));
