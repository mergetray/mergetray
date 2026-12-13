-- The command that serves a stream's worktree as a web page for the Design tab.
ALTER TABLE repositories ADD COLUMN preview_command TEXT NOT NULL DEFAULT '';
