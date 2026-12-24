-- The iOS Simulator a running server named with MERGETRAY_PREVIEW_SIMULATOR=<udid>.
ALTER TABLE stream_previews ADD COLUMN simulator TEXT NOT NULL DEFAULT '';
