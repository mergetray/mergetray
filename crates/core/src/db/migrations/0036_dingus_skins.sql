-- Looks for Dingus that a person made by describing them, or imported from a
-- file. `source` is the skin's JavaScript module and `picture` the PNG data URL
-- shown while it loads or where it can't draw. At most one is in use; none
-- means the built-in wizard.
CREATE TABLE IF NOT EXISTS dingus_skins (
    id          TEXT PRIMARY KEY NOT NULL,
    name        TEXT NOT NULL,
    description TEXT NOT NULL,
    source      TEXT NOT NULL,
    picture     TEXT NOT NULL,
    in_use      INTEGER NOT NULL DEFAULT 0 CHECK (in_use IN (0, 1)),
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
) STRICT;

CREATE UNIQUE INDEX IF NOT EXISTS dingus_skins_one_in_use ON dingus_skins (in_use) WHERE in_use = 1;
