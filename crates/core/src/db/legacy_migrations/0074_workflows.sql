-- Workflows: one trigger, a typed graph of steps, and one or more ends. The
-- definition is what a person draws; the core reads it as a whole, so it is
-- kept as JSON like an automation's. `id` is the definition's own id.
CREATE TABLE workflows (
    id              TEXT PRIMARY KEY NOT NULL,
    definition_json TEXT NOT NULL,
    revision        INTEGER NOT NULL,
    state           TEXT NOT NULL CHECK (state IN ('draft', 'enabled', 'paused', 'archived')),
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
) STRICT;
