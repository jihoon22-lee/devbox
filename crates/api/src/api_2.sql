CREATE TABLE api_agent_connections (
  id TEXT NOT NULL PRIMARY KEY, version INTEGER NOT NULL, body TEXT NOT NULL
);
CREATE TABLE api_external_tasks (
  connection TEXT NOT NULL REFERENCES api_agent_connections(id) ON DELETE CASCADE,
  task TEXT NOT NULL, updated_ms INTEGER NOT NULL, body TEXT NOT NULL,
  PRIMARY KEY (connection, task)
);
