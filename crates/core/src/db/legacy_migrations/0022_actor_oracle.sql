ALTER TABLE actions ADD COLUMN actor_oracle_id TEXT REFERENCES oracles (id);
