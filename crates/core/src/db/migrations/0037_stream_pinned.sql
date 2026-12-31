-- When the stream was pinned to the top of the sidebar; NULL means unpinned.
ALTER TABLE streams ADD COLUMN pinned_at INTEGER;
