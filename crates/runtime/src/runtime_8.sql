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
-- Pin summaries look up the recent checks of just the selected task.
CREATE INDEX runtime_runs_agent ON runtime_runs(
  CASE WHEN json_valid(body) THEN CASE WHEN json_extract(body,'$.run.kind')='agentTest' THEN COALESCE(json_extract(body,'$.run.agentId'),json_extract(body,'$.worktree')) END END,
  started_ms DESC,id
);
-- A rejected start has no run of its own. Retain one mark per scope and definition.
CREATE TABLE runtime_blocked (
  scope TEXT NOT NULL, requested TEXT NOT NULL, at_ms INTEGER NOT NULL, run_id TEXT NOT NULL,
  PRIMARY KEY(scope, requested)
);
