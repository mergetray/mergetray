-- Replies form a tree: each names the comment it answers. Replies written
-- before answered their thread's first comment.
ALTER TABLE context_comments ADD COLUMN parent_id TEXT;
UPDATE context_comments SET parent_id = thread_id WHERE id <> thread_id;
