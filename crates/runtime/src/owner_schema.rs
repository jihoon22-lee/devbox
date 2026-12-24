//! Schema 7: every run table row has an owner, a project or this PC.
use crate::run_index::{def_id_column, live_column};

/// The `owner` column of a project's rows.
pub(crate) fn project_owner(project: &str) -> String {
    format!("project:{project}")
}

/// The `project_id` column of an owner's rows; this PC has none.
pub(crate) fn project_of(owner: &str) -> Option<&str> {
    owner.strip_prefix("project:")
}

macro_rules! owner_columns {
    () => {
        "owner TEXT NOT NULL, project_id TEXT REFERENCES projects_projects(id) ON DELETE CASCADE"
    };
}
macro_rules! owner_check {
    () => {
        "CHECK (owner = CASE WHEN project_id IS NULL THEN 'personal' ELSE 'project:' || project_id END)"
    };
}

/// Each table is rebuilt, `rowid` and every byte with it. `Db::open` runs this in one
/// transaction with foreign keys on; no foreign key, view or trigger names these tables,
/// so dropping one touches no other row.
pub const MIGRATION_7: &str = concat!(
    "
CREATE TABLE runtime_definitions_7 (
 ",
    owner_columns!(),
    ",
 id TEXT NOT NULL, body TEXT NOT NULL, PRIMARY KEY(owner,id),
 ",
    owner_check!(),
    ");
INSERT INTO runtime_definitions_7(rowid,owner,project_id,id,body)
 SELECT rowid,'project:'||project_id,project_id,id,body FROM runtime_definitions;
DROP TABLE runtime_definitions;
ALTER TABLE runtime_definitions_7 RENAME TO runtime_definitions;

CREATE TABLE runtime_runs_7 (
 id TEXT PRIMARY KEY, ",
    owner_columns!(),
    ",
 started_ms INTEGER NOT NULL, body TEXT NOT NULL,
 ",
    def_id_column!(),
    ",
 ",
    live_column!(),
    ",
 ",
    owner_check!(),
    ");
INSERT INTO runtime_runs_7(rowid,id,owner,project_id,started_ms,body)
 SELECT rowid,id,'project:'||project_id,project_id,started_ms,body FROM runtime_runs;
DROP TABLE runtime_runs;
ALTER TABLE runtime_runs_7 RENAME TO runtime_runs;
CREATE INDEX runtime_runs_owner ON runtime_runs(owner, started_ms DESC, id);
CREATE INDEX runtime_runs_definition ON runtime_runs(owner, def_id, started_ms DESC, id);
CREATE INDEX runtime_runs_started ON runtime_runs(started_ms DESC, id);
CREATE INDEX runtime_runs_live ON runtime_runs(started_ms DESC, id) WHERE live=1;
-- Only removing a project and `has_dependents` read by project.
CREATE INDEX runtime_runs_project ON runtime_runs(project_id);

CREATE TABLE runtime_schedule_state_7 (
 ",
    owner_columns!(),
    ",
 id TEXT NOT NULL, definition TEXT NOT NULL, cursor_ms INTEGER NOT NULL, approval_stamp TEXT NOT NULL,
 trust_notice_at_ms INTEGER, legacy_notice_until_ms INTEGER, confirmed_digest TEXT, PRIMARY KEY(owner,id),
 ",
    owner_check!(),
    ");
INSERT INTO runtime_schedule_state_7(rowid,owner,project_id,id,definition,cursor_ms,approval_stamp,trust_notice_at_ms,legacy_notice_until_ms)
 SELECT rowid,'project:'||project_id,project_id,id,definition,cursor_ms,approval_stamp,trust_notice_at_ms,legacy_notice_until_ms FROM runtime_schedule_state;
DROP TABLE runtime_schedule_state;
ALTER TABLE runtime_schedule_state_7 RENAME TO runtime_schedule_state;
CREATE INDEX runtime_schedule_pending ON runtime_schedule_state(owner,id) WHERE trust_notice_at_ms IS NOT NULL;

CREATE TABLE runtime_schedule_claims_7 (
 ",
    owner_columns!(),
    ",
 schedule_id TEXT NOT NULL, at_ms INTEGER NOT NULL, task TEXT NOT NULL, result TEXT NOT NULL,
 run_id TEXT, notified INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(owner,schedule_id,at_ms),
 ",
    owner_check!(),
    ");
INSERT INTO runtime_schedule_claims_7(rowid,owner,project_id,schedule_id,at_ms,task,result,run_id,notified)
 SELECT rowid,'project:'||project_id,project_id,schedule_id,at_ms,task,result,run_id,notified FROM runtime_schedule_claims;
DROP TABLE runtime_schedule_claims;
ALTER TABLE runtime_schedule_claims_7 RENAME TO runtime_schedule_claims;
"
);
