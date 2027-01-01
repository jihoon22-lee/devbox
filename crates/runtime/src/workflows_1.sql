CREATE TABLE workflow_definitions (
  id TEXT NOT NULL PRIMARY KEY, version INTEGER NOT NULL, body TEXT NOT NULL
);
CREATE TABLE workflow_runs (
  id TEXT NOT NULL PRIMARY KEY, definition TEXT NOT NULL, version INTEGER NOT NULL,
  updated_ms INTEGER NOT NULL, state TEXT NOT NULL, body TEXT NOT NULL
);
CREATE TABLE workflow_steps (
  run_id TEXT NOT NULL REFERENCES workflow_runs(id) ON DELETE CASCADE,
  step TEXT NOT NULL, state TEXT NOT NULL, body TEXT NOT NULL,
  PRIMARY KEY (run_id, step)
);
CREATE TABLE workflow_grants (
  run_id TEXT NOT NULL PRIMARY KEY REFERENCES workflow_runs(id) ON DELETE CASCADE,
  expires_ms INTEGER NOT NULL, body TEXT NOT NULL
);
CREATE TABLE workflow_deliveries (
  run_id TEXT NOT NULL REFERENCES workflow_runs(id) ON DELETE CASCADE,
  step TEXT NOT NULL, cause TEXT NOT NULL, request TEXT NOT NULL UNIQUE,
  state TEXT NOT NULL, body TEXT NOT NULL,
  PRIMARY KEY (run_id, step, cause)
);
