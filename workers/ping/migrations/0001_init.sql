CREATE TABLE IF NOT EXISTS daily_installs (
  day TEXT NOT NULL,
  install_id TEXT NOT NULL,
  version TEXT NOT NULL,
  launches INTEGER NOT NULL DEFAULT 1,
  PRIMARY KEY (day, install_id)
);

CREATE INDEX IF NOT EXISTS idx_daily_installs_day ON daily_installs(day);
