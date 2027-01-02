CREATE TABLE workflow_definitions (
  id TEXT NOT NULL PRIMARY KEY, version INTEGER NOT NULL, body TEXT NOT NULL,
  name TEXT NOT NULL DEFAULT ''
);
CREATE TABLE workflow_revisions (
  id TEXT NOT NULL, version INTEGER NOT NULL, name TEXT NOT NULL, body TEXT NOT NULL,
  PRIMARY KEY (id, version)
);
CREATE TABLE workflow_runs (
  id TEXT NOT NULL PRIMARY KEY, definition TEXT NOT NULL, version INTEGER NOT NULL,
  updated_ms INTEGER NOT NULL, state TEXT NOT NULL, body TEXT NOT NULL,
  created_ms INTEGER NOT NULL DEFAULT 0, sequence INTEGER NOT NULL DEFAULT 0,
  awaiting INTEGER NOT NULL DEFAULT 0, bindings TEXT NOT NULL DEFAULT '[]',
  epoch INTEGER NOT NULL DEFAULT 0, synthetic INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX workflow_runs_recent ON workflow_runs(updated_ms DESC, id DESC);
CREATE INDEX workflow_runs_live ON workflow_runs(state, id);
CREATE TABLE workflow_steps (
  run_id TEXT NOT NULL REFERENCES workflow_runs(id) ON DELETE CASCADE,
  step TEXT NOT NULL, state TEXT NOT NULL, body TEXT NOT NULL, task TEXT,
  PRIMARY KEY (run_id, step)
);
CREATE INDEX workflow_steps_related ON workflow_steps(task, run_id) WHERE task IS NOT NULL;
CREATE INDEX workflow_pending_steps ON workflow_steps(state, run_id);
CREATE TABLE workflow_grants (
  run_id TEXT NOT NULL PRIMARY KEY REFERENCES workflow_runs(id) ON DELETE CASCADE,
  expires_ms INTEGER NOT NULL, body TEXT NOT NULL,
  grant_id TEXT UNIQUE, task TEXT, accepted_ms INTEGER NOT NULL DEFAULT 0,
  version INTEGER NOT NULL DEFAULT 0, phase TEXT NOT NULL DEFAULT '',
  approval TEXT NOT NULL DEFAULT ''
);
CREATE UNIQUE INDEX workflow_armed_target ON workflow_grants(task)
  WHERE phase='armed' AND task IS NOT NULL;
CREATE INDEX workflow_approval_history ON workflow_grants(accepted_ms DESC, grant_id DESC);
CREATE INDEX workflow_approval_phase ON workflow_grants(phase, run_id);
CREATE TABLE workflow_deliveries (
  run_id TEXT NOT NULL REFERENCES workflow_runs(id) ON DELETE CASCADE,
  step TEXT NOT NULL, cause TEXT NOT NULL, request TEXT NOT NULL UNIQUE,
  state TEXT NOT NULL, body TEXT NOT NULL, epoch INTEGER NOT NULL DEFAULT 0,
  grant_id TEXT, at_ms INTEGER, model_call INTEGER,
  PRIMARY KEY (run_id, step, cause)
);
CREATE INDEX workflow_pending_deliveries ON workflow_deliveries(state,run_id);
CREATE UNIQUE INDEX workflow_once_automatic ON workflow_deliveries(cause)
  WHERE cause GLOB 'auto-*';
CREATE TRIGGER workflow_suspend AFTER UPDATE OF state ON workflow_runs
WHEN OLD.state='active' AND NEW.state<>'active'
BEGIN
  UPDATE workflow_runs SET epoch=epoch+1 WHERE id=NEW.id;
END;
CREATE TRIGGER workflow_issue AFTER INSERT ON workflow_deliveries
BEGIN
  UPDATE workflow_deliveries SET epoch=(SELECT epoch FROM workflow_runs WHERE id=NEW.run_id)
    WHERE request=NEW.request;
END;
