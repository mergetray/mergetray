-- Why the preview setup agent found no way to serve the repository as a web
-- page. Empty until it says so, and cleared when a preview command is saved.
ALTER TABLE repositories ADD COLUMN preview_unavailable TEXT NOT NULL DEFAULT '';
