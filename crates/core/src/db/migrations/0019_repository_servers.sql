-- A repository can serve several web pages (an app and its docs, say). Each
-- is a named server with its own command, teardown, and optional fixed URL, and
-- a stream can run any of them at once. The old repository columns stay but
-- are no longer read.
CREATE TABLE repository_servers (
    id               TEXT PRIMARY KEY NOT NULL,
    repository_id    TEXT NOT NULL REFERENCES repositories (id) ON DELETE CASCADE,
    name             TEXT NOT NULL,
    command          TEXT NOT NULL,
    teardown_command TEXT NOT NULL DEFAULT '',
    url              TEXT NOT NULL DEFAULT '',
    position         INTEGER NOT NULL,
    -- Removed from the repository while a stream still owned it running.
    archived_at      INTEGER
) STRICT;

CREATE UNIQUE INDEX repository_servers_name
    ON repository_servers (repository_id, name) WHERE archived_at IS NULL;

-- One "Preview" server per repository with a command, or with a stream that
-- still owns a running preview (archived when the command was since cleared).
INSERT INTO repository_servers (id, repository_id, name, command, teardown_command, url, position, archived_at)
SELECT
    lower(substr(h, 1, 8) || '-' || substr(h, 9, 4) || '-7' || substr(h, 14, 3) || '-8'
        || substr(h, 18, 3) || '-' || substr(h, 21, 12)),
    id, 'Preview', preview_command, preview_teardown_command, preview_url, 0,
    CASE WHEN preview_command = '' THEN unixepoch() * 1000 END
FROM (
    SELECT hex(randomblob(16)) AS h, r.*
    FROM repositories r
    WHERE r.preview_command <> ''
       OR EXISTS (
           SELECT 1 FROM stream_previews p JOIN streams s ON s.id = p.stream_id
           WHERE s.repository_id = r.id
       )
);

CREATE TABLE stream_previews_by_server (
    stream_id        TEXT NOT NULL REFERENCES streams (id),
    server_id        TEXT NOT NULL,
    terminal_id      TEXT NOT NULL,
    cwd              TEXT NOT NULL,
    branch           TEXT NOT NULL,
    teardown_command TEXT NOT NULL,
    cleanup_error    TEXT NOT NULL DEFAULT '',
    url              TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (stream_id, server_id)
) STRICT;

INSERT INTO stream_previews_by_server
    (stream_id, server_id, terminal_id, cwd, branch, teardown_command, cleanup_error, url)
SELECT p.stream_id, rs.id, p.terminal_id, p.cwd, p.branch, p.teardown_command, p.cleanup_error, p.url
FROM stream_previews p
JOIN streams s ON s.id = p.stream_id
JOIN repository_servers rs ON rs.repository_id = s.repository_id;

DROP TABLE stream_previews;
ALTER TABLE stream_previews_by_server RENAME TO stream_previews;
CREATE INDEX stream_previews_terminal ON stream_previews (terminal_id);
