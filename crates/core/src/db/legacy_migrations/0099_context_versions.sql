-- The context doc keeps every applied change as a version. `streams.intent`
-- stays the current text; `context_revision` is its latest version.
ALTER TABLE streams ADD COLUMN context_revision INTEGER NOT NULL DEFAULT 0;

CREATE TABLE context_versions (
    stream_id     TEXT NOT NULL REFERENCES streams (id) ON DELETE CASCADE,
    revision      INTEGER NOT NULL CHECK (revision > 0),
    markdown      TEXT NOT NULL,
    -- Who wrote the text: an actor kind, and the session for an agent.
    actor         TEXT NOT NULL,
    session_id    TEXT,
    -- The proposal a person accepted to write it, if any.
    proposal_id   TEXT,
    -- NULL for versions recorded before history was kept.
    action_id     TEXT,
    action        TEXT NOT NULL,
    -- JSON array of the headings whose text changed.
    sections      TEXT NOT NULL DEFAULT '[]',
    reason        TEXT NOT NULL DEFAULT '',
    restored_from INTEGER,
    created_at    INTEGER NOT NULL,
    PRIMARY KEY (stream_id, revision)
) STRICT;

CREATE TABLE context_proposals (
    id            TEXT PRIMARY KEY,
    stream_id     TEXT NOT NULL REFERENCES streams (id) ON DELETE CASCADE,
    session_id    TEXT NOT NULL,
    -- The issue doc (`owner/repo#12`), or NULL for the stream's own.
    doc           TEXT,
    -- The heading it changes, or NULL for the whole doc.
    section       TEXT,
    -- The section's text when proposed; NULL when it adds the section.
    before        TEXT,
    after         TEXT NOT NULL,
    reason        TEXT NOT NULL,
    base_revision INTEGER NOT NULL,
    status        TEXT NOT NULL DEFAULT 'pending'
                  CHECK (status IN ('pending', 'accepted', 'rejected', 'superseded')),
    -- The version accepting it wrote.
    revision      INTEGER,
    created_at    INTEGER NOT NULL,
    decided_at    INTEGER
) STRICT;

CREATE INDEX context_proposals_pending ON context_proposals (stream_id) WHERE status = 'pending';

-- What streams already hold becomes their first version.
INSERT INTO context_versions (stream_id, revision, markdown, actor, action, created_at)
SELECT id, 1, intent, 'human', 'edit_stream', updated_at FROM streams WHERE trim(intent) <> '';
UPDATE streams SET context_revision = 1 WHERE trim(intent) <> '';
