-- A person's own text for a part of Dingus's prompt. Only the persona can be
-- overridden; base_default_hash is the bundled default it was written
-- against, so Settings can say when that default has changed since.
CREATE TABLE IF NOT EXISTS oracle_prompt_overrides (
    part              TEXT PRIMARY KEY NOT NULL CHECK (part IN ('persona')),
    text              TEXT NOT NULL,
    base_default_hash TEXT NOT NULL,
    updated_at        INTEGER NOT NULL
) STRICT;
