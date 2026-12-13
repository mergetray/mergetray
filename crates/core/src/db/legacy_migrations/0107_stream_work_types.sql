-- An optional label for what kind of work a stream is, such as Epic or
-- Issue. It names the stream; it doesn't change what the stream can do.
ALTER TABLE streams ADD COLUMN work_type TEXT;
