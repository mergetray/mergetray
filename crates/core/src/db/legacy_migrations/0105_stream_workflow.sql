CREATE TABLE stream_workflows (
    stream_id TEXT PRIMARY KEY NOT NULL REFERENCES streams(id) ON DELETE CASCADE,
    template TEXT NOT NULL,
    stage TEXT NOT NULL,
    head TEXT
) STRICT;
