ALTER TABLE repositories ADD COLUMN preview_teardown_command TEXT NOT NULL DEFAULT '';

-- Written before launching a preview. A launcher may exit while its resources
-- remain, so ownership lasts until explicit cleanup succeeds, including restart.
CREATE TABLE stream_previews (
    stream_id TEXT PRIMARY KEY REFERENCES streams(id),
    terminal_id TEXT NOT NULL,
    cwd TEXT NOT NULL,
    branch TEXT NOT NULL,
    teardown_command TEXT NOT NULL,
    cleanup_error TEXT NOT NULL DEFAULT ''
);
