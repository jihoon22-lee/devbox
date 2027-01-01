//! Records written under schema 3, kept as the rows that build wrote, for the upgrade tests.
use crate::store::{self, IdleCursor};
use devbox_core::{Db, Hub, Migration};
use devbox_protocol::Fail;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;

const RECORDS: &str = include_str!("../tests/fixtures/schema3-records.json");

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Records {
    agents_tasks: Vec<TaskRow>,
    agents_runtime: Vec<BodyRow>,
    agents_closed_reviews: Vec<BodyRow>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskRow {
    rowid: i64,
    id: String,
    project_id: String,
    state: String,
    updated_ms: i64,
    closed_ms: Option<i64>,
    body: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BodyRow {
    rowid: i64,
    id: String,
    body: String,
}

fn body_rows(db: &Connection, table: &str) -> Vec<BodyRow> {
    db.prepare(&format!("SELECT rowid,id,body FROM {table} ORDER BY rowid"))
        .expect("query")
        .query_map([], |row| {
            Ok(BodyRow {
                rowid: row.get(0)?,
                id: row.get(1)?,
                body: row.get(2)?,
            })
        })
        .expect("rows")
        .collect::<rusqlite::Result<_>>()
        .expect("columns")
}

fn dump(db: &Connection) -> Records {
    let tasks = db
        .prepare("SELECT rowid,id,project_id,state,updated_ms,closed_ms,body FROM agents_tasks ORDER BY rowid")
        .expect("query")
        .query_map([], |row| {
            Ok(TaskRow {
                rowid: row.get(0)?,
                id: row.get(1)?,
                project_id: row.get(2)?,
                state: row.get(3)?,
                updated_ms: row.get(4)?,
                closed_ms: row.get(5)?,
                body: row.get(6)?,
            })
        })
        .expect("rows")
        .collect::<rusqlite::Result<_>>()
        .expect("columns");
    Records {
        agents_tasks: tasks,
        agents_runtime: body_rows(db, "agents_runtime"),
        agents_closed_reviews: body_rows(db, "agents_closed_reviews"),
    }
}

fn load(db: &Connection, records: &Records) {
    // One commit: there are more than a thousand rows.
    let db = db.unchecked_transaction().expect("load transaction");
    for r in &records.agents_tasks {
        db.execute(
            "INSERT INTO agents_tasks(rowid,id,project_id,state,updated_ms,closed_ms,body) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![r.rowid, r.id, r.project_id, r.state, r.updated_ms, r.closed_ms, r.body],
        )
        .expect("task row");
    }
    for (table, rows) in [
        ("agents_runtime", &records.agents_runtime),
        ("agents_closed_reviews", &records.agents_closed_reviews),
    ] {
        for r in rows {
            db.execute(
                &format!("INSERT INTO {table}(rowid,id,body) VALUES(?1,?2,?3)"),
                params![r.rowid, r.id, r.body],
            )
            .expect("body row");
        }
    }
    db.commit().expect("load commit");
}

/// The migrations of the last build that wrote schema 3.
fn schema_three() -> &'static [Migration] {
    &crate::MIGRATIONS[..3]
}

/// A database file as the daemon leaves it, opened by the real migration runner.
struct OwnedDb {
    root: tempfile::TempDir,
}
impl OwnedDb {
    fn schema_three(records: &Records) -> Self {
        let owned = Self {
            root: tempfile::tempdir().expect("owned folder"),
        };
        owned.open(schema_three()).expect("schema 3");
        load(&owned.connect(), records);
        owned
    }
    fn backups(&self) -> PathBuf {
        self.root.path().join("backups")
    }
    fn open(&self, migrations: &[Migration]) -> Result<Db, devbox_core::CoreError> {
        Db::open(
            &self.root.path().join("devbox.db"),
            &self.backups(),
            "test",
            migrations,
        )
    }
    fn upgrade(&self) -> Connection {
        self.open(crate::MIGRATIONS).expect("upgrade");
        self.connect()
    }
    fn connect(&self) -> Connection {
        let db = Connection::open(self.root.path().join("devbox.db")).expect("owned database");
        db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA busy_timeout=5000;")
            .expect("pragmas");
        db
    }
}

fn fixture() -> Records {
    let records: Records = serde_json::from_str(RECORDS).expect("fixture");
    let ids: Vec<_> = records.agents_tasks.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["a-worktree", "a-project", "a-merged", "a-archived"]);
    let reviews: Vec<_> = records
        .agents_closed_reviews
        .iter()
        .map(|r| r.id.as_str())
        .collect();
    assert_eq!(reviews, ["a-merged"]);
    records
}

/// Many copies of the two open fixture tasks, each with its runtime row and a gap before it,
/// and one task as large as a start or a send admits.
fn add_many(records: &mut Records) {
    let base = records.clone();
    for n in 0..1000 {
        let from = n % 2;
        let mut task = base.agents_tasks[from].clone();
        let mut runtime = base.agents_runtime[from].clone();
        let id = format!("many-{n:04}");
        task.body = task.body.replace(
            &format!(r#""id":"{}""#, task.id),
            &format!(r#""id":"{id}""#),
        );
        task.id.clone_from(&id);
        task.rowid = 100 + 3 * n as i64;
        runtime.id = id;
        runtime.rowid = 100 + 2 * n as i64;
        records.agents_tasks.push(task);
        records.agents_runtime.push(runtime);
    }
    let mut large = base.agents_tasks[1].clone();
    large.rowid = 5000;
    large.id = "large".into();
    large.body = large.body.replace(r#""id":"a-project""#, r#""id":"large""#);
    let padding = "x".repeat(crate::limits::TASK_BYTES - large.body.len());
    large.body = large.body.replace(
        r#""prompt":"시험용 지시"#,
        &format!(r#""prompt":"시험용 지시{padding}"#),
    );
    assert_eq!(large.body.len(), crate::limits::TASK_BYTES);
    records.agents_tasks.push(large);
}

/// The fixture plus rows it lacks: gaps in the rowids, idle tasks, keys left out when unset,
/// partial resources, text that JSON escapes, and many tasks.
fn extended() -> Records {
    let mut records = fixture();
    let task = |rowid, id: &str, body: &str| TaskRow {
        rowid,
        id: id.into(),
        project_id: "p-sample".into(),
        state: "idle".into(),
        updated_ms: 5000,
        closed_ms: None,
        body: body.into(),
    };
    records.agents_tasks.push(task(
        10,
        "x-worktree",
        r#"{"id":"x-worktree","projectId":"p-sample","title":"따옴표 \"제목\" 🚀","profile":"antigravity","baseBranch":"main","branch":"agent/x","worktreePath":"/home/tester/x","workdir":"/home/tester/x","sessionId":null,"terminalId":"t-x","toolExited":false,"state":"idle","reason":null,"attention":{"kind":"idle","message":"대기","atMs":1,"seq":2,"previousIdle":{"notice":{"message":"앞 알림","atMs":1}}},"port":20040,"prompt":"첫 줄\n\t\"둘\" \\ 끝 \u0001 /","followUps":[],"tokens":{"input":18446744073709551615,"output":0,"cacheRead":0,"cacheWrite":0},"tokensTruncated":false,"activitySeq":2,"prUrl":null,"closedHow":null,"createdMs":1000,"updatedMs":5000,"closedMs":null,"closedCommits":null,"closedHeadOid":null,"closedMergeOid":null,"cleanupError":null,"startingSinceMs":null,"firstInstruction":{"delivery":"queued","atMs":1000}}"#,
    ));
    records.agents_tasks.push(task(
        17,
        "x-project",
        r#"{"id":"x-project","projectId":"p-sample","title":"폴더","profile":"claude","baseBranch":"main","branch":null,"worktreePath":null,"workdir":"/home/tester/projects/sample","sessionId":null,"terminalId":null,"toolExited":true,"state":"idle","reason":null,"attention":{"kind":"idle","message":"대기","atMs":1,"previousIdle":"absent"},"port":20050,"prompt":"","followUps":[],"tokens":null,"tokensTruncated":false,"activitySeq":0,"prUrl":null,"closedHow":null,"createdMs":1000,"updatedMs":5000,"closedMs":null,"closedCommits":null,"closedHeadOid":null,"closedMergeOid":null,"cleanupError":null,"startingSinceMs":null}"#,
    ));
    records.agents_runtime.push(BodyRow {
        rowid: 12,
        id: "x-worktree".into(),
        body: r#"{"launch_ms":1000,"launch_id":"launch-x","owned_rebase":false,"resources":{"Partial":{"path_exists":true,"branch_exists":null,"worktree_registered":false}},"resumed_session":false,"thread_id":"thread","turn_id":"turn","rollout":null,"turn_started_ms":1,"turn_offset":42,"handled_turns":[["thread","turn"]],"transcript":null,"claude_transcript":null,"unconfirmed_session":false}"#.into(),
    });
    let review = records.agents_closed_reviews[0].body.clone();
    records.agents_closed_reviews.push(BodyRow {
        rowid: 9,
        id: "x-worktree".into(),
        body: review,
    });
    add_many(&mut records);
    records
}

/// The body with `location` added as its last key and nothing else changed.
fn located(body: &str) -> String {
    let location = if body.contains(r#""worktreePath":null"#) {
        "project"
    } else {
        "worktree"
    };
    let open = body.strip_suffix('}').expect("object");
    format!(r#"{open},"location":"{location}"}}"#)
}

fn upgraded(records: &Records) -> Records {
    let mut expected = records.clone();
    for row in &mut expected.agents_tasks {
        row.body = located(&row.body);
    }
    expected
}

fn count(db: &Connection, sql: &str) -> i64 {
    db.query_row(sql, [], |row| row.get(0)).expect("count")
}

#[path = "schema_eight_tests.rs"]
mod eight;
#[path = "schema_six_tests.rs"]
mod six;

const AGENTS_VERSION: &str = "SELECT version FROM schema_versions WHERE domain='agents'";
const CURRENT_VERSION: i64 = 9;

#[test]
fn schema_four_keeps_every_task_runtime_and_closed_review() {
    let records = extended();
    let owned = OwnedDb::schema_three(&records);
    let db = owned.upgrade();
    assert_eq!(dump(&db), upgraded(&records));
    assert_eq!(count(&db, AGENTS_VERSION), CURRENT_VERSION);
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM agents_tasks WHERE request_id IS NOT NULL OR request_hash IS NOT NULL"
        ),
        0
    );
    assert_eq!(
        count(&db, "SELECT count(*) FROM pragma_foreign_key_check"),
        0
    );
    for child in ["agents_runtime", "agents_closed_reviews"] {
        let parent: String = db
            .query_row(
                "SELECT \"table\" FROM pragma_foreign_key_list(?1)",
                [child],
                |row| row.get(0),
            )
            .expect("foreign key");
        assert_eq!(parent, "agents_tasks", "{child}");
    }
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM sqlite_master WHERE name LIKE '%\\_4%' ESCAPE '\\' OR sql LIKE '%\\_4%' ESCAPE '\\'"
        ),
        0
    );
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM sqlite_master WHERE type='index' AND name IN ('agents_tasks_project','agents_tasks_state')"
        ),
        2
    );
}

#[test]
fn a_broken_body_does_not_stop_the_upgrade() {
    let mut records = fixture();
    for (rowid, id, body) in [(8, "cut", r#"{"id":"cut","#), (9, "array", "[1, 2]")] {
        records.agents_tasks.push(TaskRow {
            rowid,
            id: id.into(),
            project_id: "p-sample".into(),
            state: "failed".into(),
            updated_ms: 1,
            closed_ms: None,
            body: body.into(),
        });
    }
    let owned = OwnedDb::schema_three(&records);
    let db = owned.upgrade();
    let mut expected = records.clone();
    for row in expected.agents_tasks.iter_mut().take(4) {
        row.body = located(&row.body);
    }
    assert_eq!(dump(&db), expected);
}

#[test]
fn records_written_before_schema_four_read_back_unchanged() {
    // The rows are written again in this order, so their rowids are not compared here.
    fn unnumbered(mut records: Records) -> Records {
        records.agents_tasks.iter_mut().for_each(|r| r.rowid = 0);
        records.agents_runtime.iter_mut().for_each(|r| r.rowid = 0);
        records
            .agents_closed_reviews
            .iter_mut()
            .for_each(|r| r.rowid = 0);
        records
    }
    let records = extended();
    let owned = OwnedDb::schema_three(&records);
    let mut old = owned.upgrade();
    let new = OwnedDb {
        root: tempfile::tempdir().expect("owned folder"),
    };
    let mut rewritten = new.upgrade();
    let from = old.transaction().expect("read transaction");
    let to = rewritten.transaction().expect("write transaction");
    for row in &records.agents_tasks {
        let task = store::get(&from, &row.id).expect("read").expect("task");
        store::put(&to, &task).expect("write");
    }
    for row in &records.agents_runtime {
        let binding = store::binding(&from, &row.id)
            .expect("read")
            .expect("binding");
        store::put_binding(&to, &row.id, &binding).expect("write");
    }
    for row in &records.agents_closed_reviews {
        let review = store::closed_review(&from, &row.id)
            .expect("read")
            .expect("review");
        store::put_closed_review(&to, &row.id, &review).expect("write");
    }
    to.commit().expect("commit");
    let mut expected = upgraded(&records);
    for row in &mut expected.agents_tasks {
        row.body = row
            .body
            .replace(r#","location":"#, r#","mode":"cli","location":"#);
    }
    for row in &mut expected.agents_closed_reviews {
        row.body = row.body.replace(r#","files":"#, r#","prefix":"","files":"#);
    }
    assert_eq!(unnumbered(dump(&rewritten)), unnumbered(expected));
}

#[test]
fn a_failed_upgrade_leaves_schema_three() {
    let records = extended();
    let owned = OwnedDb::schema_three(&records);
    let schema = "SELECT group_concat(sql, ';') FROM (SELECT sql FROM sqlite_master WHERE name LIKE 'agents%' ORDER BY name)";
    let before: String = owned
        .connect()
        .query_row(schema, [], |row| row.get(0))
        .expect("schema");
    let mut migrations = crate::MIGRATIONS.to_vec();
    migrations[3].sql = Box::leak(
        format!(
            "{}\nINSERT INTO agents_absent VALUES(1);",
            migrations[3].sql
        )
        .into_boxed_str(),
    );
    let failed = owned.open(&migrations).err().expect("the upgrade fails");
    assert!(failed.to_string().contains("agents_absent"), "{failed}");
    let db = owned.connect();
    assert_eq!(dump(&db), records);
    let after: String = db.query_row(schema, [], |row| row.get(0)).expect("schema");
    assert_eq!(after, before);
    assert_eq!(count(&db, AGENTS_VERSION), 3);
}

#[test]
fn an_older_daemon_refuses_the_new_schema() {
    let records = fixture();
    let owned = OwnedDb::schema_three(&records);
    drop(owned.upgrade());
    let refused = owned.open(schema_three()).err().expect("refused");
    assert!(
        refused.to_string().contains("newer than supported"),
        "{refused}"
    );
    let backup =
        Connection::open(owned.backups().join("devbox-pre-test.db")).expect("backup database");
    assert_eq!(count(&backup, AGENTS_VERSION), 3);
    assert_eq!(dump(&backup), records);
}

/// The way back of the guide. A copy would leave the backup in its place, and the next update would
/// keep that one instead of what the older daemon has written since.
#[test]
fn a_backup_moved_into_place_is_made_anew_at_the_next_upgrade() {
    let records = fixture();
    let owned = OwnedDb::schema_three(&records);
    drop(owned.upgrade());
    let database = owned.root.path().join("devbox.db");
    let backup = owned.backups().join("devbox-pre-test.db");
    // The last connection takes the log away: left here, it would be read into the moved file.
    let log = owned.root.path().join("devbox.db-wal");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while log.exists() {
        assert!(std::time::Instant::now() < deadline, "the database closes");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    std::fs::rename(&backup, &database).expect("moved into place");
    drop(
        owned
            .open(schema_three())
            .expect("the older daemon opens it"),
    );
    let later = "UPDATE agents_tasks SET updated_ms=updated_ms+1";
    owned.connect().execute(later, []).expect("later work");
    let since = dump(&owned.connect());
    drop(owned.upgrade());
    assert_eq!(dump(&Connection::open(backup).expect("backup")), since);
}

#[test]
fn schema_five_keeps_the_tasks_and_reads_them_as_command_line_ones() {
    let records = fixture();
    let owned = OwnedDb::schema_three(&records);
    let mut db = owned.upgrade();
    assert_eq!(dump(&db), upgraded(&records));
    assert_eq!(count(&db, AGENTS_VERSION), CURRENT_VERSION);
    assert_eq!(
        count(&db, "SELECT count(*) FROM pragma_foreign_key_check"),
        0
    );
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM sqlite_master WHERE name IN ('agents_chats','agents_items','agents_instructions','agents_folder_trust','agents_tool_worked','agents_items_change','agents_items_open','agents_instructions_place')"
        ),
        8
    );
    let tx = db.transaction().expect("transaction");
    for row in &records.agents_tasks {
        let task = store::get(&tx, &row.id).expect("read").expect("task");
        assert_eq!(task.mode, crate::model::AgentMode::Cli, "{}", row.id);
        assert_eq!(task.chat, None, "{}", row.id);
    }
}

#[test]
fn a_daemon_that_knows_schema_four_refuses_a_newer_one() {
    let records = fixture();
    let owned = OwnedDb::schema_three(&records);
    drop(owned.upgrade());
    let backup = owned.backups().join("devbox-pre-test.db");
    std::fs::remove_file(&backup).expect("owned backup");
    let refused = owned.open(&crate::MIGRATIONS[..4]).err().expect("refused");
    assert!(
        refused.to_string().contains("newer than supported"),
        "{refused}"
    );
    assert!(!backup.exists(), "nothing is written before the refusal");
    assert_eq!(dump(&owned.connect()), upgraded(&records));
}

#[test]
fn idle_tasks_keep_their_order_after_the_upgrade() {
    let mut records = fixture();
    let body = records.agents_tasks[1].body.clone();
    // Neither the ids nor the update times are in rowid order.
    for (rowid, id, updated_ms) in [(20, "z", 2), (31, "a", 3), (45, "m", 1)] {
        records.agents_tasks.push(TaskRow {
            rowid,
            id: id.into(),
            project_id: "p-sample".into(),
            state: "idle".into(),
            updated_ms,
            closed_ms: None,
            body: body.replace(r#""id":"a-project""#, &format!(r#""id":"{id}""#)),
        });
    }
    let owned = OwnedDb::schema_three(&records);
    let mut db = owned.upgrade();
    let tx = db.transaction().expect("transaction");
    let mut cursor = IdleCursor::default();
    let mut seen = Vec::new();
    for _ in 0..4 {
        let (next, task) = cursor.next(&tx).expect("query").expect("idle task");
        cursor = next;
        seen.push(task.id);
    }
    assert_eq!(seen, ["z", "a", "m", "z"]);
}

#[tokio::test]
async fn project_removal_ignores_tasks_without_a_project() {
    let owned = OwnedDb {
        root: tempfile::tempdir().expect("owned folder"),
    };
    let migrations: Vec<Migration> = crate::MIGRATIONS
        .iter()
        .chain(devbox_projects::MIGRATIONS)
        .copied()
        .collect();
    let db = owned.open(&migrations).expect("database");
    db.write(|tx| {
        tx.execute_batch(
            "INSERT INTO projects_projects(id,name,path,favorite,added_ms) VALUES('p','p','/owned/p',0,0);
             INSERT INTO agents_tasks(id,project_id,state,updated_ms,body) VALUES('free',NULL,'running',1,'{}');",
        )
    })
    .await
    .expect("seed");
    let projects = devbox_projects::ProjectsService::new(
        db.clone(),
        Arc::new(Hub::new()),
        owned.root.path().into(),
        vec![],
    );
    let remove = || devbox_projects::RemoveProject { id: "p".into() };
    db.write(|tx| tx.execute("UPDATE agents_tasks SET project_id='p'", []))
        .await
        .expect("link");
    let refused = projects.remove(remove()).await;
    assert!(
        matches!(
            refused,
            Err(Fail::Domain(devbox_projects::ProjectsError::InUse { .. }))
        ),
        "an open task of the project blocks its removal"
    );
    db.write(|tx| tx.execute("UPDATE agents_tasks SET project_id=NULL", []))
        .await
        .expect("unlink");
    projects.remove(remove()).await.expect("removal");
}

#[path = "delegation/store_tests.rs"]
mod store_tests;
