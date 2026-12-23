//! Records written under schema 3, kept as the rows that build wrote, for the upgrade tests.
use crate::store;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

const RECORDS: &str = include_str!("../tests/fixtures/schema3-records.json");

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Records {
    agents_tasks: Vec<TaskRow>,
    agents_runtime: Vec<BodyRow>,
    agents_closed_reviews: Vec<BodyRow>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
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

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BodyRow {
    rowid: i64,
    id: String,
    body: String,
}

fn database() -> Connection {
    let db = Connection::open_in_memory().expect("owned database");
    for migration in crate::MIGRATIONS {
        db.execute_batch(migration.sql).expect("migration");
    }
    db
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
}

#[test]
fn records_written_before_schema_four_read_back_unchanged() {
    let records: Records = serde_json::from_str(RECORDS).expect("fixture");
    let mut old = database();
    load(&old, &records);
    let mut rewritten = database();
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
    assert_eq!(dump(&rewritten), records);
}
