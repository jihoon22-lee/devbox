CREATE TABLE runtime_evidence (
  run_id TEXT NOT NULL PRIMARY KEY REFERENCES runtime_runs(id) ON DELETE CASCADE,
  body TEXT NOT NULL
);
-- A previous run may have expired before this one.
CREATE TABLE runtime_lineage (
  run_id TEXT NOT NULL PRIMARY KEY REFERENCES runtime_runs(id) ON DELETE CASCADE,
  previous TEXT, body TEXT NOT NULL
);
CREATE INDEX runtime_lineage_previous ON runtime_lineage(previous);
