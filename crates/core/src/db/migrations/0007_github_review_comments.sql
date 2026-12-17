-- Link unified review comments and replies to GitHub PR review threads.

ALTER TABLE review_comments ADD COLUMN author_github_login TEXT;
ALTER TABLE review_comments ADD COLUMN author_github_bot INTEGER NOT NULL DEFAULT 0
    CHECK (author_github_bot IN (0, 1));
ALTER TABLE review_comments ADD COLUMN github_thread_id TEXT;
ALTER TABLE review_comments ADD COLUMN github_comment_id TEXT;
ALTER TABLE review_comments ADD COLUMN github_url TEXT;
ALTER TABLE review_comments ADD COLUMN github_resolved INTEGER
    CHECK (github_resolved IN (0, 1));
ALTER TABLE review_comments ADD COLUMN github_outdated INTEGER NOT NULL DEFAULT 0
    CHECK (github_outdated IN (0, 1));
ALTER TABLE review_comments ADD COLUMN github_defer_resolution INTEGER NOT NULL DEFAULT 0
    CHECK (github_defer_resolution IN (0, 1));
ALTER TABLE review_comments ADD COLUMN github_wont_fix_replied INTEGER NOT NULL DEFAULT 0
    CHECK (github_wont_fix_replied IN (0, 1));

CREATE UNIQUE INDEX idx_review_comments_stream_github_thread
    ON review_comments (stream_id, github_thread_id)
    WHERE github_thread_id IS NOT NULL;

ALTER TABLE review_comment_replies ADD COLUMN author_github_login TEXT;
ALTER TABLE review_comment_replies ADD COLUMN author_github_bot INTEGER NOT NULL DEFAULT 0
    CHECK (author_github_bot IN (0, 1));
ALTER TABLE review_comment_replies ADD COLUMN github_comment_id TEXT;
ALTER TABLE review_comment_replies ADD COLUMN github_url TEXT;
ALTER TABLE review_comment_replies ADD COLUMN local_only INTEGER NOT NULL DEFAULT 0
    CHECK (local_only IN (0, 1));

CREATE UNIQUE INDEX idx_review_comment_replies_github_comment
    ON review_comment_replies (comment_id, github_comment_id)
    WHERE github_comment_id IS NOT NULL;
