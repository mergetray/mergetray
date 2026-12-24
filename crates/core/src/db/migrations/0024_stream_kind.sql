-- What a stream is for: Delivery builds and ships a change, Issue plans.
-- Every stream before this was Delivery.
ALTER TABLE streams ADD COLUMN kind TEXT NOT NULL DEFAULT 'delivery'
    CHECK (kind IN ('issue', 'delivery'));
