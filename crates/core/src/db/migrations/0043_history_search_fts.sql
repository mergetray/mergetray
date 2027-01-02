-- Full-text search indexes for workspace-wide history recall:
-- - streams_fts: non-Oracle stream titles, context docs (intent), and notes
-- - sessions_fts: session titles (both Oracle past chats and regular stream sessions)
-- - session_items_fts: user messages, agent messages, and plans from transcripts
--
-- Triggers keep every FTS5 index synchronized atomically within the same SQLite
-- transaction, keyed by the source table's implicit rowid for O(log N) updates/deletes.
--
-- Invariant: `streams`, `sessions`, and `session_items` use TEXT/composite primary keys
-- rather than `INTEGER PRIMARY KEY`, so SQLite renumbers their implicit rowids on
-- `VACUUM`. MergeTray does not run `VACUUM`; if `VACUUM` is ever introduced, repopulate
-- `streams_fts`, `sessions_fts`, and `session_items_fts` immediately afterward so rowid
-- joins remain aligned.

CREATE VIRTUAL TABLE IF NOT EXISTS streams_fts USING fts5(
    title,
    intent,
    note,
    tokenize = 'porter unicode61 remove_diacritics 2'
);

CREATE TRIGGER IF NOT EXISTS streams_fts_ai
AFTER INSERT ON streams
WHEN NEW.origin != 'oracle'
BEGIN
    INSERT INTO streams_fts(rowid, title, intent, note)
    VALUES (NEW.rowid, NEW.title, NEW.intent, COALESCE(NEW.note, ''));
END;

CREATE TRIGGER IF NOT EXISTS streams_fts_au
AFTER UPDATE OF title, intent, note, origin ON streams
BEGIN
    DELETE FROM streams_fts WHERE rowid = OLD.rowid;
    INSERT INTO streams_fts(rowid, title, intent, note)
    SELECT NEW.rowid, NEW.title, NEW.intent, COALESCE(NEW.note, '')
    WHERE NEW.origin != 'oracle';
END;

CREATE TRIGGER IF NOT EXISTS streams_fts_ad
AFTER DELETE ON streams
BEGIN
    DELETE FROM streams_fts WHERE rowid = OLD.rowid;
END;

DELETE FROM streams_fts;
INSERT INTO streams_fts(rowid, title, intent, note)
SELECT rowid, title, intent, COALESCE(note, '')
FROM streams
WHERE origin != 'oracle';

CREATE VIRTUAL TABLE IF NOT EXISTS sessions_fts USING fts5(
    title,
    tokenize = 'porter unicode61 remove_diacritics 2'
);

CREATE TRIGGER IF NOT EXISTS sessions_fts_ai
AFTER INSERT ON sessions
WHEN trim(NEW.title) != ''
BEGIN
    INSERT INTO sessions_fts(rowid, title)
    VALUES (NEW.rowid, NEW.title);
END;

CREATE TRIGGER IF NOT EXISTS sessions_fts_au
AFTER UPDATE OF title ON sessions
BEGIN
    DELETE FROM sessions_fts WHERE rowid = OLD.rowid;
    INSERT INTO sessions_fts(rowid, title)
    SELECT NEW.rowid, NEW.title
    WHERE trim(NEW.title) != '';
END;

CREATE TRIGGER IF NOT EXISTS sessions_fts_ad
AFTER DELETE ON sessions
BEGIN
    DELETE FROM sessions_fts WHERE rowid = OLD.rowid;
END;

DELETE FROM sessions_fts;
INSERT INTO sessions_fts(rowid, title)
SELECT rowid, title
FROM sessions
WHERE trim(title) != '';

CREATE VIRTUAL TABLE IF NOT EXISTS session_items_fts USING fts5(
    text,
    tokenize = 'porter unicode61 remove_diacritics 2'
);

CREATE TRIGGER IF NOT EXISTS session_items_fts_ai
AFTER INSERT ON session_items
BEGIN
    INSERT INTO session_items_fts(rowid, text)
    SELECT NEW.rowid, extracted
    FROM (
        SELECT CASE json_extract(NEW.item_json, '$.type')
            WHEN 'user_message' THEN json_extract(NEW.item_json, '$.text')
            WHEN 'agent_message' THEN json_extract(NEW.item_json, '$.text')
            WHEN 'plan' THEN json_extract(NEW.item_json, '$.text')
        END AS extracted
    )
    WHERE extracted IS NOT NULL AND trim(extracted) != '';
END;

CREATE TRIGGER IF NOT EXISTS session_items_fts_au
AFTER UPDATE OF item_json ON session_items
BEGIN
    DELETE FROM session_items_fts WHERE rowid = OLD.rowid;
    INSERT INTO session_items_fts(rowid, text)
    SELECT NEW.rowid, extracted
    FROM (
        SELECT CASE json_extract(NEW.item_json, '$.type')
            WHEN 'user_message' THEN json_extract(NEW.item_json, '$.text')
            WHEN 'agent_message' THEN json_extract(NEW.item_json, '$.text')
            WHEN 'plan' THEN json_extract(NEW.item_json, '$.text')
        END AS extracted
    )
    WHERE extracted IS NOT NULL AND trim(extracted) != '';
END;

CREATE TRIGGER IF NOT EXISTS session_items_fts_ad
AFTER DELETE ON session_items
BEGIN
    DELETE FROM session_items_fts WHERE rowid = OLD.rowid;
END;

DELETE FROM session_items_fts;
INSERT INTO session_items_fts(rowid, text)
SELECT rowid, extracted
FROM (
    SELECT
        rowid,
        CASE json_extract(item_json, '$.type')
            WHEN 'user_message' THEN json_extract(item_json, '$.text')
            WHEN 'agent_message' THEN json_extract(item_json, '$.text')
            WHEN 'plan' THEN json_extract(item_json, '$.text')
        END AS extracted
    FROM session_items
)
WHERE extracted IS NOT NULL AND trim(extracted) != '';
