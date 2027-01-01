-- Default local agent reviews to staying local unless enabled per repository.
ALTER TABLE repositories
    ADD COLUMN post_agent_reviews_to_github INTEGER NOT NULL DEFAULT 0
    CHECK (post_agent_reviews_to_github IN (0, 1));
