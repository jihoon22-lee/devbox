CREATE TABLE projects_workspaces (
  id TEXT NOT NULL PRIMARY KEY, version INTEGER NOT NULL, name TEXT NOT NULL, updated_ms INTEGER NOT NULL,
  plan TEXT NOT NULL DEFAULT '[]'
);
-- Keep membership when a project is disconnected.
CREATE TABLE projects_workspace_members (
  workspace TEXT NOT NULL REFERENCES projects_workspaces(id) ON DELETE CASCADE,
  project_id TEXT NOT NULL, ordinal INTEGER NOT NULL, body TEXT NOT NULL,
  PRIMARY KEY (workspace, project_id)
);
