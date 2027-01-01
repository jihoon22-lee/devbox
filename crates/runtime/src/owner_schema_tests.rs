use crate::{owner_schema::MIGRATION_7, service_tests::Fixture, store, *};
use devbox_core::{Db, Hub, Migration};
use devbox_projects::{ProjectsService, RemoveProject};
use devbox_protocol::Fail;
use rusqlite::{Connection, Transaction, params_from_iter, types::Value as Sql};
use serde_json::{Map, Value, json};
use std::{
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

const RECORDS: &str = include_str!("../tests/fixtures/schema5-records.json");
const ANSWERS: &str = include_str!("../tests/fixtures/schema5-answers.json");
/// In an order the foreign keys accept.
const TABLES: [&str; 9] = [
    "projects_projects",
    "projects_command_trust",
    "runtime_definitions",
    "runtime_runs",
    "runtime_schedule_state",
    "runtime_schedule_claims",
    "runtime_windows_copies",
    "runtime_windows_readers",
    "runtime_windows_attempts",
];
const OWNED: [&str; 4] = [
    "runtime_definitions",
    "runtime_runs",
    "runtime_schedule_state",
    "runtime_schedule_claims",
];
const KILL_DIR: &str = "DEVBOX_UPGRADE_DIR";

pub(crate) type Rows = Vec<Vec<Sql>>;

pub(crate) fn migrations(runtime: &[Migration]) -> Vec<Migration> {
    [devbox_projects::MIGRATIONS, runtime].concat()
}

/// The 1.0.5 and 1.1.0 restore fixtures predate workspaces and workflows.
pub(crate) fn legacy_schema(runtime: usize) -> Vec<Migration> {
    [&devbox_projects::MIGRATIONS[..3], &MIGRATIONS[..runtime]].concat()
}

/// Schema 6, then `sql` in place of migration 7.
fn with_seven(sql: String) -> Vec<Migration> {
    let mut all = legacy_schema(6);
    all.push(Migration {
        domain: "runtime",
        version: 7,
        sql: Box::leak(sql.into_boxed_str()),
    });
    all
}

pub(crate) fn open(dir: &Path, migrations: &[Migration]) -> Result<Db, devbox_core::CoreError> {
    Db::open(&dir.join("db"), &dir.join("backups"), "1.1.0", migrations)
}

fn replace_root(value: &mut Value, root: &str) {
    match value {
        Value::String(text) => *text = text.replace("{ROOT}", root),
        Value::Array(items) => items.iter_mut().for_each(|v| replace_root(v, root)),
        Value::Object(map) => map.values_mut().for_each(|v| replace_root(v, root)),
        _ => {}
    }
}

fn insert(tx: &Transaction<'_>, table: &str, row: &Map<String, Value>) -> rusqlite::Result<()> {
    let columns: Vec<_> = row.keys().map(String::as_str).collect();
    let marks = vec!["?"; columns.len()].join(",");
    let values = row.values().map(|value| match value {
        Value::Null => Sql::Null,
        Value::Number(n) => Sql::Integer(n.as_i64().expect("integer column")),
        Value::String(s) => Sql::Text(s.clone()),
        other => panic!("unexpected column value {other}"),
    });
    tx.execute(
        &format!("INSERT INTO {table}({}) VALUES({marks})", columns.join(",")),
        params_from_iter(values),
    )?;
    Ok(())
}

/// The records of 1.0.5 in a schema 5 database of their own, and the folders they name.
pub(crate) struct Records {
    pub(crate) dir: tempfile::TempDir,
    root: String,
    pub(crate) records: Value,
}

impl Records {
    pub(crate) async fn load() -> Self {
        let dir = tempfile::tempdir().expect("owned fixture");
        let root = std::fs::canonicalize(dir.path())
            .expect("owned root")
            .display()
            .to_string();
        let mut records: Value = serde_json::from_str(RECORDS).expect("records");
        replace_root(&mut records, &root);
        for project in records["projects_projects"].as_array().expect("projects") {
            let folder = PathBuf::from(project["path"].as_str().expect("path")).join(".devbox");
            std::fs::create_dir_all(&folder).expect("owned project");
            let id = project["id"].as_str().expect("id");
            let toml = records["files"][id].as_str().expect("devbox.toml");
            std::fs::write(folder.join("devbox.toml"), toml).expect("owned devbox.toml");
        }
        let old = open(dir.path(), &legacy_schema(5)).expect("schema 5");
        let rows = records.clone();
        old.write(move |tx| {
            for table in TABLES {
                for row in rows[table].as_array().expect(table) {
                    insert(tx, table, row.as_object().expect("row"))?;
                }
            }
            Ok(())
        })
        .await
        .expect("records");
        // The stamp of each approval depends on the folder the project is in now.
        let projects = Arc::new(ProjectsService::new(
            old.clone(),
            Arc::new(Hub::new()),
            dir.path().into(),
            vec![],
        ));
        for project in records["projects_projects"].as_array().expect("projects") {
            let id = project["id"].as_str().expect("id").to_owned();
            let state = projects.run_config_status(&id).await.expect("config");
            let stamp = state.approval_stamp.expect("approval stamp");
            old.write(move |tx| {
                tx.execute(
                    "UPDATE runtime_schedule_state SET approval_stamp=?1
                     WHERE project_id=?2 AND approval_stamp='{STAMP}'",
                    [stamp, id],
                )
            })
            .await
            .expect("stamps");
        }
        Self { dir, root, records }
    }

    /// The columns 1.0.5 had, `rowid` with them.
    fn columns(&self, table: &str) -> String {
        let row = self.records[table][0].as_object().expect(table);
        row.keys().cloned().collect::<Vec<_>>().join(",")
    }

    /// Every row of every table, read through a connection of its own.
    pub(crate) fn rows(&self) -> Vec<Rows> {
        self.rows_of(&self.dir.path().join("db"))
    }

    pub(crate) fn rows_of(&self, file: &Path) -> Vec<Rows> {
        let connection = Connection::open(file).expect("database");
        TABLES
            .iter()
            .map(|table| dump(&connection, table, &self.columns(table)))
            .collect()
    }
}

fn dump(connection: &Connection, table: &str, columns: &str) -> Rows {
    let mut statement = connection
        .prepare(&format!("SELECT {columns} FROM {table} ORDER BY rowid"))
        .expect(table);
    let count = statement.column_count();
    statement
        .query_map([], |row| (0..count).map(|n| row.get(n)).collect())
        .expect(table)
        .collect::<Result<_, _>>()
        .expect(table)
}

pub(crate) fn number(connection: &Connection, sql: &str) -> i64 {
    connection
        .query_row(sql, [], |row| row.get(0))
        .expect("count")
}

pub(crate) const VERSION: &str = "SELECT version FROM schema_versions WHERE domain='runtime'";
const LEFTOVERS: &str = r"SELECT count(*) FROM sqlite_master WHERE name LIKE '%\_7' ESCAPE '\'";

#[tokio::test]
async fn schema_seven_keeps_every_record_of_1_0_5() {
    let records = Records::load().await;
    let before = records.rows();
    assert!(before.iter().all(|rows| !rows.is_empty()));
    open(records.dir.path(), &legacy_schema(7)).expect("upgrade");
    assert_eq!(records.rows(), before);
    let db = Connection::open(records.dir.path().join("db")).expect("database");
    assert_eq!(number(&db, VERSION), 7);
    assert_eq!(number(&db, LEFTOVERS), 0);
    for table in OWNED {
        let wrong =
            format!("SELECT count(*) FROM {table} WHERE owner IS NOT 'project:' || project_id");
        assert_eq!(number(&db, &wrong), 0, "{table}");
    }
    let confirmed = "SELECT count(confirmed_digest) FROM runtime_schedule_state";
    assert_eq!(number(&db, confirmed), 0);
    assert_eq!(dump(&db, "pragma_foreign_key_check", "\"table\"").len(), 0);
    let integrity: String = db
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .expect("integrity");
    assert_eq!(integrity, "ok");
}

#[tokio::test]
async fn answers_after_the_upgrade_match_1_0_5() {
    let records = Records::load().await;
    let db = open(records.dir.path(), &migrations(MIGRATIONS)).expect("upgrade");
    let hub = Arc::new(Hub::new());
    let projects = Arc::new(ProjectsService::new(
        db.clone(),
        hub.clone(),
        records.dir.path().into(),
        vec![],
    ));
    let runs = RuntimeService::new(db, hub, projects);
    let mut answers: Value = serde_json::from_str(ANSWERS).expect("answers");
    replace_root(&mut answers, &records.root);
    let mut notices = 0;
    for call in answers.as_array().expect("calls") {
        let method = call["method"].as_str().expect("method");
        let params = call["params"].clone();
        let mut got = match method {
            "runtime.list" => {
                let params = serde_json::from_value(params).expect("list params");
                serde_json::to_value(runs.list(params).await.expect(method))
            }
            "runtime.runs" => {
                let params = serde_json::from_value(params).expect("runs params");
                serde_json::to_value(runs.runs(params).await.expect(method))
            }
            "runtime.schedules" => {
                let params = serde_json::from_value(params).expect("schedules params");
                serde_json::to_value(runs.schedules(params).await.expect(method))
            }
            "runtime.pending_schedule_notices" => {
                serde_json::to_value(runs.pending_schedule_notices().await.expect(method))
            }
            other => panic!("unexpected method {other}"),
        }
        .expect("answer json");
        let mut expected = call["result"].clone();
        for answer in [&mut got, &mut expected] {
            answer.as_object_mut().expect("answer").remove("rev");
            if method == "runtime.schedules" {
                // Counted from the present time.
                for item in answer["items"].as_array_mut().expect("schedules") {
                    item.as_object_mut().expect("schedule").remove("next");
                }
            }
        }
        if method == "runtime.pending_schedule_notices" {
            notices = got["items"].as_array().expect("notices").len();
        }
        assert_eq!(got, expected, "{method} {}", call["params"]);
    }
    assert_eq!(
        notices, 2,
        "the notice with a legacy range and the one without"
    );
}

/// The database is at schema 6 with every row, and nothing half made.
fn assert_stopped_at_six(records: &Records, before: &[Rows]) {
    let db = Connection::open(records.dir.path().join("db")).expect("database");
    assert_eq!(number(&db, VERSION), 6);
    assert_eq!(number(&db, LEFTOVERS), 0);
    drop(db);
    assert_eq!(records.rows(), before);
}

/// The next start finishes, and keeps the backup of the schema 5 file as it was.
fn assert_resumes(records: &Records, before: &[Rows]) {
    let backup = records.dir.path().join("backups/devbox-pre-1.1.0.db");
    let bytes = std::fs::read(&backup).expect("backup");
    open(records.dir.path(), &legacy_schema(7)).expect("resumed upgrade");
    let db = Connection::open(records.dir.path().join("db")).expect("database");
    assert_eq!(number(&db, VERSION), 7);
    assert_eq!(records.rows(), before);
    assert_eq!(std::fs::read(&backup).expect("backup"), bytes);
    let kept = Connection::open(&backup).expect("backup database");
    assert_eq!(number(&kept, VERSION), 5);
}

/// The child that is killed. It is only reached with the variable its parent sets.
#[test]
#[ignore = "run by a_failed_upgrade_leaves_schema_six_and_resumes"]
fn upgrade_until_killed() {
    let Some(dir) = std::env::var_os(KILL_DIR) else {
        return;
    };
    // The whole of migration 7, then a statement that outlasts the parent's patience but
    // ends by itself should the parent be gone.
    let slow = format!(
        "{MIGRATION_7}
         WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n LIMIT 300000000)
         SELECT count(*) FROM n;"
    );
    let _ = open(Path::new(&dir), &with_seven(slow));
}

struct OwnedChild(Child);
impl Drop for OwnedChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Waits until the child has committed migration 6 and is writing.
fn wait_until_inside_seven(file: &Path) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        assert!(Instant::now() < deadline, "the child never got there");
        std::thread::sleep(Duration::from_millis(200));
        let db = Connection::open(file).expect("database");
        db.busy_timeout(Duration::ZERO).expect("no waiting");
        let version: rusqlite::Result<u32> = db.query_row(VERSION, [], |row| row.get(0));
        if version.is_ok_and(|v| v == 6) {
            std::thread::sleep(Duration::from_millis(200));
            if db.execute_batch("BEGIN IMMEDIATE; ROLLBACK;").is_err() {
                return;
            }
        }
    }
}

#[tokio::test]
async fn a_failed_upgrade_leaves_schema_six_and_resumes() {
    // An error at the last statement.
    let records = Records::load().await;
    let before = records.rows();
    let broken = format!("{MIGRATION_7}\nSELECT nothing FROM nowhere;");
    assert!(open(records.dir.path(), &with_seven(broken)).is_err());
    assert_stopped_at_six(&records, &before);
    assert_resumes(&records, &before);

    // A kill at the last statement.
    let records = Records::load().await;
    let before = records.rows();
    let child = Command::new(std::env::current_exe().expect("this test binary"))
        .args([
            "--ignored",
            "--exact",
            "owner_schema_tests::upgrade_until_killed",
        ])
        .env(KILL_DIR, records.dir.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("owned child");
    let child = OwnedChild(child);
    wait_until_inside_seven(&records.dir.path().join("db"));
    drop(child);
    assert_stopped_at_six(&records, &before);
    assert_resumes(&records, &before);
}

#[tokio::test]
async fn an_older_daemon_refuses_schema_seven() {
    let records = Records::load().await;
    drop(open(records.dir.path(), &legacy_schema(7)).expect("upgrade"));
    let file = records.dir.path().join("db");
    // The writer closes after the drop returns, so settle the file first.
    let db = Connection::open(&file).expect("database");
    db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
        .expect("checkpoint");
    drop(db);
    let bytes = std::fs::read(&file).expect("database bytes");
    for older in [5, 6] {
        let error = match open(records.dir.path(), &legacy_schema(older)) {
            Ok(_) => panic!("schema {older} opened it"),
            Err(error) => error.to_string(),
        };
        assert!(error.contains("newer than supported"), "{error}");
        assert_eq!(std::fs::read(&file).expect("database bytes"), bytes);
    }
}

#[tokio::test]
async fn an_owner_and_a_project_must_agree() {
    let dir = tempfile::tempdir().expect("owned fixture");
    let db = open(dir.path(), &migrations(MIGRATIONS)).expect("schema");
    db.write(|tx| {
        tx.execute_batch(
            "INSERT INTO projects_projects(id,name,path,added_ms) VALUES('a','a','/a',0),('b','b','/b',0)",
        )
    })
    .await
    .expect("projects");
    let inserts = [
        "INSERT INTO runtime_definitions(owner,project_id,id,body) VALUES(?1,?2,?3,'{}')",
        "INSERT INTO runtime_runs(owner,project_id,id,started_ms,body) VALUES(?1,?2,?3,0,'{}')",
        "INSERT INTO runtime_schedule_state(owner,project_id,id,definition,cursor_ms,approval_stamp) VALUES(?1,?2,?3,'{}',0,'')",
        "INSERT INTO runtime_schedule_claims(owner,project_id,schedule_id,at_ms,task,result) VALUES(?1,?2,?3,0,'t','r')",
    ];
    let wrong = [
        ("personal", Some("a")),
        ("project:a", None),
        ("project:a", Some("b")),
    ];
    let right = [("personal", None), ("project:a", Some("a"))];
    for sql in inserts {
        for (n, (owner, project)) in wrong.into_iter().enumerate() {
            let error = db
                .write(move |tx| tx.execute(sql, (owner, project, format!("wrong-{n}"))))
                .await
                .expect_err(sql);
            assert!(error.to_string().contains("CHECK constraint"), "{error}");
        }
        for (n, (owner, project)) in right.into_iter().enumerate() {
            db.write(move |tx| tx.execute(sql, (owner, project, format!("right-{n}"))))
                .await
                .expect(sql);
        }
    }
}

#[tokio::test]
async fn removing_a_project_leaves_personal_rows() {
    let f = Fixture::new().await;
    let id = f.project.clone();
    let def: RunDef = serde_json::from_value(json!({"kind":"task","id":"build","command":"true"}))
        .expect("definition");
    f.db.write(move |tx| {
        for owner in [RunOwner::Personal, RunOwner::Project { id: id.clone() }] {
            store::define(tx, &owner, &def)?;
            let (owner, project) = (owner.key(), owner.project_id());
            tx.execute(
                "INSERT INTO runtime_schedule_state(owner,project_id,id,definition,cursor_ms,approval_stamp) VALUES(?1,?2,'nightly','{}',0,'')",
                (&owner, &project),
            )?;
            tx.execute(
                "INSERT INTO runtime_schedule_claims(owner,project_id,schedule_id,at_ms,task,result) VALUES(?1,?2,'nightly',1,'build','\"running\"')",
                (&owner, &project),
            )?;
            for n in 0..300 {
                // A personal run that is still going, in the folder of nobody's project.
                let state = if project.is_none() && n == 0 { "running" } else { "exited" };
                let body = json!({"run":{"state":state,"defId":"build"}}).to_string();
                tx.execute(
                    "INSERT INTO runtime_runs(owner,project_id,id,started_ms,body) VALUES(?1,?2,?3,?4,?5)",
                    (&owner, &project, format!("{owner}-{n}"), n, body),
                )?;
            }
        }
        Ok(())
    })
    .await
    .expect("rows of both owners");
    let remove = || {
        f.projects.remove(RemoveProject {
            id: f.project.clone(),
        })
    };
    // Its own definitions still hold a project, as before.
    assert!(matches!(remove().await, Err(Fail::Domain(_))));
    let owner = RunOwner::of(Some(&f.project));
    f.db.write(move |tx| store::undefine(tx, &owner, "build"))
        .await
        .expect("undefine");
    let file = f.root.path().join("index.db");
    let personal = |connection: &Connection| {
        OWNED.map(|table| {
            let sql = format!("SELECT rowid,* FROM {table} WHERE owner='personal' ORDER BY rowid");
            let mut statement = connection.prepare(&sql).expect(table);
            let count = statement.column_count();
            statement
                .query_map([], |row| (0..count).map(|n| row.get(n)).collect())
                .expect(table)
                .collect::<Result<Vec<Vec<Sql>>, _>>()
                .expect(table)
        })
    };
    let db = Connection::open(file).expect("database");
    let before = personal(&db);
    assert_eq!(before.each_ref().map(Vec::len), [1, 300, 1, 1]);
    remove().await.expect("remove the project");
    assert_eq!(personal(&db), before);
    for table in OWNED {
        let others = format!("SELECT count(*) FROM {table} WHERE owner!='personal'");
        assert_eq!(number(&db, &others), 0, "{table}");
    }
}

/// The first start on a large history: `DEVBOX_MEASURE=1`, with `TMPDIR` on a disk that has
/// about 1.5 GB to spare.
#[tokio::test]
#[ignore = "writes a large database; run by hand"]
async fn measure_schema_seven() {
    if std::env::var_os("DEVBOX_MEASURE").is_none() {
        return;
    }
    let dir = tempfile::tempdir().expect("owned fixture");
    let old = open(dir.path(), &legacy_schema(5)).expect("schema 5");
    old.write(|tx| {
        tx.execute_batch(
            "INSERT INTO projects_projects(id,name,path,added_ms) VALUES('p','p','/p',0)",
        )?;
        let pad = "x".repeat(760);
        let mut run = tx.prepare(
            "INSERT INTO runtime_runs(id,project_id,started_ms,body) VALUES(?1,'p',?2,?3)",
        )?;
        for n in 0..200_000 {
            let body = json!({"run":{"state":"exited","defId":format!("task-{}", n % 20)},"pad":pad});
            run.execute((format!("run-{n:08}"), n, body.to_string()))?;
        }
        let mut claim = tx.prepare(
            "INSERT INTO runtime_schedule_claims(project_id,schedule_id,at_ms,task,result) VALUES('p',?1,?2,'task','\"succeeded\"')",
        )?;
        for n in 0..85_000 {
            claim.execute((format!("schedule-{}", n % 20), n))?;
        }
        Ok(())
    })
    .await
    .expect("history");
    drop(old);
    let file = dir.path().join("db");
    let settle = Connection::open(&file).expect("database");
    settle
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
        .expect("checkpoint");
    drop(settle);
    let size = |path: PathBuf| std::fs::metadata(path).map_or(0, |m| m.len() / 1024 / 1024);
    println!("schema 5 file: {} MiB", size(file.clone()));
    let started = Instant::now();
    let db = open(dir.path(), &legacy_schema(7)).expect("upgrade");
    println!("Db::open, backup and 5 to 7: {:?}", started.elapsed());
    println!(
        "file {} MiB, WAL {} MiB, backup {} MiB",
        size(file),
        size(dir.path().join("db-wal")),
        size(dir.path().join("backups/devbox-pre-1.1.0.db"))
    );
    drop(db);
}
