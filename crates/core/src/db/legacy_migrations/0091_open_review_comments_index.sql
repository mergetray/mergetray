-- Summary refreshes count open comments without scanning resolved history.
CREATE INDEX review_comments_open ON review_comments (stream_id) WHERE status = 'open';
