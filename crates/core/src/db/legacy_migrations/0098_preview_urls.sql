ALTER TABLE repositories ADD COLUMN preview_url TEXT NOT NULL DEFAULT '';
ALTER TABLE stream_previews ADD COLUMN url TEXT NOT NULL DEFAULT '';
CREATE INDEX stream_previews_terminal ON stream_previews(terminal_id);
