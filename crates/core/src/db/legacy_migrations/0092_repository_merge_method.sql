-- The merge method last picked for the repository's pull requests: merge, squash or rebase.
ALTER TABLE repositories ADD COLUMN merge_method TEXT;
