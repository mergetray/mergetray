-- A planned stream that's waiting for someone to build it. Only applies while
-- the stream is in Planning.
ALTER TABLE stream_workflows ADD COLUMN held INTEGER NOT NULL DEFAULT 0;
