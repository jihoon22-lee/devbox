-- An old task has no new result until Devbox records one.
CREATE TABLE agents_attention (
  task TEXT NOT NULL PRIMARY KEY REFERENCES agents_tasks(id) ON DELETE CASCADE,
  seen TEXT, failure_seen TEXT, snooze_mark TEXT, until_ms INTEGER, result_mark TEXT, result_ms INTEGER, outcome TEXT
);
CREATE TABLE agents_plans (
  task TEXT NOT NULL REFERENCES agents_tasks(id) ON DELETE CASCADE,
  source TEXT NOT NULL, version INTEGER NOT NULL, at_ms INTEGER NOT NULL, body TEXT NOT NULL,
  PRIMARY KEY (task, source, version)
);
CREATE TABLE agents_criteria (
  task TEXT NOT NULL PRIMARY KEY REFERENCES agents_tasks(id) ON DELETE CASCADE,
  version INTEGER NOT NULL, body TEXT NOT NULL
);
CREATE TABLE agents_bundles (
  id TEXT NOT NULL PRIMARY KEY, project_id TEXT, version INTEGER NOT NULL,
  name TEXT NOT NULL, body TEXT NOT NULL, updated_ms INTEGER NOT NULL
);
CREATE TABLE agents_links (
  task TEXT NOT NULL PRIMARY KEY REFERENCES agents_tasks(id) ON DELETE CASCADE,
  origin TEXT NOT NULL REFERENCES agents_tasks(id) ON DELETE CASCADE, kind TEXT NOT NULL
);
CREATE INDEX agents_links_origin ON agents_links(origin);
CREATE TABLE agents_pins (
  kind TEXT NOT NULL, target TEXT NOT NULL, seen_ms INTEGER NOT NULL, body TEXT NOT NULL,
  PRIMARY KEY (kind, target)
);
CREATE INDEX agents_tasks_project_latest ON agents_tasks(project_id,updated_ms DESC,id);
-- Read a bounded page of landmarks without walking every command in a long session.
CREATE INDEX agents_items_outline ON agents_items(chat,position)
 WHERE kind IN ('user','answer','plan','files','request');
-- Only genuine turn events can prove completion. No inference from pre-upgrade
-- transcripts, whose rows may have been closed by process cleanup.
CREATE TABLE agents_replay_turns (
  chat TEXT NOT NULL REFERENCES agents_chats(id) ON DELETE CASCADE,
  generation INTEGER NOT NULL, turn TEXT NOT NULL,
  opened_change INTEGER NOT NULL, through_change INTEGER, row_count INTEGER, outcome TEXT,
  quota_reached INTEGER NOT NULL DEFAULT 0, reset_ms INTEGER, ended_ms INTEGER,
  PRIMARY KEY (chat, generation, turn)
) WITHOUT ROWID;
-- Only matched times can authorize an instruction. Never store account
-- information, credits, balances, or the original notification here.
CREATE INDEX agents_replay_quota ON agents_replay_turns(chat,generation)
 WHERE quota_reached=1 OR reset_ms IS NOT NULL;
CREATE INDEX agents_replay_recent ON agents_replay_turns(chat,generation,opened_change)
 WHERE outcome IS NOT NULL;
CREATE INDEX agents_news_workflow ON agents_news(parent,task,id DESC);
-- A queue position is mutable, so look up the last request by insertion order.
CREATE INDEX agents_instructions_by_chat ON agents_instructions(chat) WHERE id IS NOT NULL;
-- A workflow send is admitted once. Returning it to an ordinary queue after
-- reconnect would detach it from the state the user approved.
CREATE TABLE agents_workflow_receipts (
  instruction TEXT PRIMARY KEY REFERENCES agents_instructions(id) ON DELETE CASCADE,
  generation INTEGER NOT NULL, content_hash TEXT NOT NULL
) WITHOUT ROWID;
