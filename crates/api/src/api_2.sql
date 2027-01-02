CREATE TABLE api_agent_connections (
  id TEXT NOT NULL PRIMARY KEY, version INTEGER NOT NULL, archived INTEGER NOT NULL, body TEXT NOT NULL
);
CREATE INDEX api_agent_archives ON api_agent_connections(archived,id);
CREATE TABLE api_external_tasks (
  connection TEXT NOT NULL REFERENCES api_agent_connections(id) ON DELETE CASCADE,
  task TEXT NOT NULL, updated_ms INTEGER NOT NULL, body TEXT NOT NULL,
  header TEXT NOT NULL, receipt TEXT NOT NULL, pending INTEGER NOT NULL,
  cause TEXT, origin TEXT,
  PRIMARY KEY (connection, task)
);
CREATE INDEX api_external_history ON api_external_tasks(connection, updated_ms DESC, task DESC);
CREATE INDEX api_external_pending ON api_external_tasks(connection, task) WHERE pending = 1;
CREATE UNIQUE INDEX api_external_followup ON api_external_tasks(connection, cause)
  WHERE cause IS NOT NULL;
