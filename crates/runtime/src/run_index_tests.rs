use crate::{
    run_index,
    run_store::{self, StoredRun},
    service_tests::Fixture,
    *,
};
use devbox_core::{Db, Hub};
use devbox_protocol::Fail;
use serde_json::{Value, json};
use std::sync::Arc;

fn stored(id: &str, project: &str, definition: &str, started_ms: u64) -> StoredRun {
    StoredRun {
        source_cwd: None,
        secret_definition: None,
        windows: None,
        run: Run {
            id: id.into(),
            project_id: Some(project.into()),
            def_id: definition.into(),
            kind: RunKind::Task,
            state: RunState::Exited,
            exit: None,
            started_ms,
            ended_ms: None,
            restarts: 0,
            unit: format!("devbox-{id}.service"),
            ready: false,
            pid: None,
            port: None,
            attempt_id: None,
            agent_id: None,
            windows: None,
        },
        schedule: None,
        restart: RestartPolicy::No,
        start_limit: None,
        worktree: None,
        start_limit_notified: false,
    }
}

async fn put(db: &Db, rows: Vec<StoredRun>) {
    db.write(move |tx| {
        for row in &rows {
            run_store::put(tx, row)?;
        }
        Ok(())
    })
    .await
    .expect("stored runs");
}

async fn call(runs: &RuntimeService, query: Value) -> Result<Value, Fail<RuntimeError>> {
    let query: RunsQuery = serde_json::from_value(query).expect("query");
    let result = runs.runs(query).await?;
    Ok(serde_json::to_value(result).expect("result json"))
}

fn ids(result: &Value) -> Vec<String> {
    result["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|run| run["id"].as_str().expect("id").to_owned())
        .collect()
}

async fn other_project(f: &Fixture) -> String {
    let path = f.root.path().join("other");
    std::fs::create_dir(&path).expect("owned project");
    f.projects
        .add(devbox_projects::AddProject {
            path: path.display().to_string(),
        })
        .await
        .expect("register")
        .id
}

#[tokio::test]
async fn a_call_without_the_new_fields_answers_as_before() {
    let f = Fixture::new().await;
    let other = other_project(&f).await;
    let mut rows: Vec<_> = (0..101)
        .map(|n| stored(&format!("run-{n:03}"), &f.project, "task", 100 + n))
        .collect();
    for id in ["tie-b", "tie-a"] {
        let mut row = stored(id, &other, "test", 1_000);
        row.run.kind = RunKind::AgentTest;
        row.run.agent_id = Some("agent".into());
        rows.push(row);
    }
    put(&f.db, rows).await;
    let newest: Vec<_> = (0..101).rev().map(|n| format!("run-{n:03}")).collect();

    let all = call(&f.runs, json!({})).await.expect("all");
    let expected: Vec<_> = ["tie-a".to_owned(), "tie-b".to_owned()]
        .into_iter()
        .chain(newest.iter().take(98).cloned())
        .collect();
    assert_eq!(ids(&all), expected, "a missing limit is 100");

    let project = call(&f.runs, json!({"projectId": f.project, "limit": 3}))
        .await
        .expect("project");
    assert_eq!(ids(&project), newest[..3]);

    let agent = call(
        &f.runs,
        json!({"projectId": other, "agentId": "agent", "limit": 1}),
    )
    .await
    .expect("agent");
    assert_eq!(ids(&agent), ["tie-a"]);

    for answer in [all, project, agent] {
        let keys: Vec<_> = answer.as_object().expect("object").keys().collect();
        assert_eq!(keys, ["items", "rev"]);
    }
    let query = serde_json::to_value(RunsQuery::default()).expect("query json");
    assert_eq!(
        query,
        json!({"projectId": null, "agentId": null, "limit": 100})
    );
}

#[tokio::test]
async fn equal_start_times_page_without_gaps_or_repeats() {
    let f = Fixture::new().await;
    put(
        &f.db,
        (0..257)
            .map(|n| stored(&format!("run-{n:03}"), &f.project, "task", 5))
            .collect(),
    )
    .await;
    let first = call(&f.runs, json!({"cursor": {"at": "newest"}, "limit": 256}))
        .await
        .expect("first page");
    assert_eq!(ids(&first).len(), 256);
    assert_eq!(first["nextCursor"]["at"], "after");
    assert_eq!(first["nextCursor"]["startedMs"], 5);
    assert_eq!(first["nextCursor"]["id"], "run-255");
    let second = call(
        &f.runs,
        json!({"cursor": first["nextCursor"], "limit": 256}),
    )
    .await
    .expect("second page");
    assert_eq!(ids(&second), ["run-256"]);
    assert!(second.get("nextCursor").is_none());
    let mut every = [ids(&first), ids(&second)].concat();
    every.sort();
    every.dedup();
    assert_eq!(every.len(), 257);

    f.db.write(|tx| tx.execute("DELETE FROM runtime_runs WHERE id='run-256'", []))
        .await
        .expect("256 rows");
    let full = call(&f.runs, json!({"cursor": {"at": "newest"}, "limit": 256}))
        .await
        .expect("exactly one page");
    assert_eq!(ids(&full).len(), 256);
    assert!(full.get("nextCursor").is_none());
}

#[tokio::test]
async fn a_cursor_belongs_to_its_filters() {
    let f = Fixture::new().await;
    let other = other_project(&f).await;
    put(
        &f.db,
        vec![
            stored("a-1", &f.project, "task", 1),
            stored("a-2", &f.project, "task", 2),
        ],
    )
    .await;
    let first = call(
        &f.runs,
        json!({"projectId": f.project, "defId": "task", "limit": 1, "cursor": {"at": "newest"}}),
    )
    .await
    .expect("first page");
    let cursor = first["nextCursor"].clone();
    let second = call(
        &f.runs,
        json!({"projectId": f.project, "defId": "task", "limit": 1, "cursor": cursor}),
    )
    .await
    .expect("same filters");
    assert_eq!(ids(&second), ["a-1"]);
    let mut malformed = cursor.clone();
    malformed["id"] = json!("");
    for query in [
        json!({"projectId": other, "defId": "task", "cursor": cursor}),
        json!({"projectId": f.project, "defId": "other", "cursor": cursor}),
        json!({"projectId": f.project, "defId": "task", "agentId": "agent", "cursor": cursor}),
        json!({"projectId": f.project, "cursor": cursor}),
        json!({"projectId": f.project, "defId": "task", "cursor": malformed}),
    ] {
        let error = call(&f.runs, query.clone()).await.expect_err("foreign");
        assert!(
            matches!(error, Fail::Domain(RuntimeError::InvalidCursor)),
            "{query}"
        );
    }
}

#[tokio::test]
async fn a_definition_needs_its_project() {
    let f = Fixture::new().await;
    let other = other_project(&f).await;
    put(
        &f.db,
        vec![
            stored("mine", &f.project, "task", 1),
            stored("another-definition", &f.project, "build", 2),
            stored("another-project", &other, "task", 3),
        ],
    )
    .await;
    let error = call(&f.runs, json!({"defId": "task"}))
        .await
        .expect_err("no owner");
    assert!(matches!(error, Fail::Domain(RuntimeError::OwnerRequired)));
    let found = call(&f.runs, json!({"projectId": f.project, "defId": "task"}))
        .await
        .expect("definition");
    assert_eq!(ids(&found), ["mine"]);
}

#[tokio::test]
async fn a_restarted_run_moves_up_and_keeps_its_id() {
    let f = Fixture::new().await;
    put(
        &f.db,
        (1..=3)
            .map(|n| stored(&format!("run-{n}"), &f.project, "task", n))
            .collect(),
    )
    .await;
    let first = call(&f.runs, json!({"cursor": {"at": "newest"}, "limit": 1}))
        .await
        .expect("first page");
    assert_eq!(ids(&first), ["run-3"]);
    put(&f.db, vec![stored("run-1", &f.project, "task", 9)]).await;
    let rest = call(&f.runs, json!({"cursor": first["nextCursor"]}))
        .await
        .expect("later page");
    assert_eq!(ids(&rest), ["run-2"]);
    let again = call(&f.runs, json!({"cursor": {"at": "newest"}}))
        .await
        .expect("first page again");
    assert_eq!(ids(&again), ["run-1", "run-3", "run-2"]);
}

#[tokio::test]
async fn an_unreadable_row_is_skipped_and_the_older_pages_still_come() {
    let f = Fixture::new().await;
    let project = f.project.clone();
    f.db.write(move |tx| {
        let insert = |id: &str, column: i64, body: String| {
            tx.execute(
                "INSERT INTO runtime_runs(id,owner,project_id,started_ms,body) VALUES(?1,'project:'||?2,?2,?3,?4)",
                rusqlite::params![id, project, column, body],
            )
        };
        for n in [1, 2, 4] {
            let id = format!("run-{n}");
            let run = json!({"id": id, "projectId": project, "defId": "task", "kind": "task",
                "state": "exited", "exit": null, "startedMs": n, "endedMs": n, "restarts": 0,
                "unit": "fixture.service", "ready": false, "pid": null, "port": null});
            // The body of `run-4` disagrees with its column, which decides the order.
            let mut run = run;
            if n == 4 {
                run["startedMs"] = json!(1);
            }
            let body = json!({"run": run, "restart": "no", "start_limit": null,
                "worktree": null, "start_limit_notified": false});
            insert(&id, n, body.to_string())?;
        }
        insert("broken", 3, "{".into())?;
        Ok(())
    })
    .await
    .expect("rows");
    // Pages of one row: the unreadable one does not take the place of the one after it.
    let mut page = call(&f.runs, json!({"cursor": {"at": "newest"}, "limit": 1}))
        .await
        .expect("first page");
    let mut seen = ids(&page);
    for _ in 0..5 {
        let Some(cursor) = page["nextCursor"].as_object() else {
            break;
        };
        page = call(&f.runs, json!({"cursor": cursor, "limit": 1}))
            .await
            .expect("next page");
        seen.extend(ids(&page));
    }
    assert_eq!(seen, ["run-4", "run-2", "run-1"]);
}

/// As the bottom log asks: the latest run alone, when the newest record of its owner cannot be read.
#[tokio::test]
async fn a_page_of_one_finds_the_latest_run_past_an_unreadable_one() {
    let f = Fixture::new().await;
    let project = f.project.clone();
    f.db.write(move |tx| {
        // The personal rows are the newer ones: a page that forgets its owner shows them.
        let owners = [
            (format!("project:{project}"), Some(project), "older", 1),
            ("personal".to_owned(), None, "own", 3),
        ];
        for (owner, project, id, started) in owners {
            let run = json!({"id": id, "projectId": project, "defId": "task", "kind": "task",
                "state": "exited", "exit": null, "startedMs": started, "endedMs": started,
                "restarts": 0, "unit": "fixture.service", "ready": false, "pid": null, "port": null});
            let body = json!({"run": run, "restart": "no", "start_limit": null,
                "worktree": null, "start_limit_notified": false});
            let broken = format!("{id}-broken");
            for (id, started, body) in [
                (id, started, body.to_string()),
                (broken.as_str(), started + 1, "{".into()),
            ] {
                tx.execute(
                    "INSERT INTO runtime_runs(id,owner,project_id,started_ms,body) VALUES(?1,?2,?3,?4,?5)",
                    rusqlite::params![id, owner, project, started, body],
                )?;
            }
        }
        Ok(())
    })
    .await
    .expect("rows");
    for (whose, latest) in [
        (json!({"projectId": f.project}), "older"),
        (
            json!({"owner": {"kind": "project", "id": f.project}}),
            "older",
        ),
        (json!({"owner": {"kind": "personal"}}), "own"),
    ] {
        for cursor in [Value::Null, json!({"at": "newest"})] {
            let mut params = whose.clone();
            params["limit"] = json!(1);
            if !cursor.is_null() {
                params["cursor"] = cursor;
            }
            let page = call(&f.runs, params).await.expect("page");
            assert_eq!(ids(&page), [latest], "{whose}");
            assert!(page["nextCursor"].is_null(), "nothing older: {whose}");
        }
    }
    // Everybody's runs: the page ends at the personal run, and the next one passes the project's
    // unreadable row.
    let page = call(&f.runs, json!({"limit": 1, "cursor": {"at": "newest"}}))
        .await
        .expect("first page");
    assert_eq!(ids(&page), ["own"]);
    let page = call(&f.runs, json!({"limit": 1, "cursor": page["nextCursor"]}))
        .await
        .expect("second page");
    assert_eq!(ids(&page), ["older"]);
    assert!(page["nextCursor"].is_null(), "nothing older");
}

#[tokio::test]
async fn every_run_query_uses_its_index() {
    let f = Fixture::new().await;
    let mut queries = vec![
        (run_index::PROBLEM_HISTORY, "runtime_runs_owner"),
        (run_index::LIVE_SERVICES, "runtime_runs_live"),
        (run_index::HAS_LIVE_SERVICES, "runtime_runs_live"),
        (run_index::LIVE_SERVICE_IDS, "runtime_runs_live"),
        (run_index::LIVE_RUNS, "runtime_runs_live"),
        (run_index::LIVE_UNIT_RUNS, "runtime_runs_live"),
        (run_index::SUMMARY, "runtime_runs_live"),
        (run_index::REPRESENTATIVE_LIVE, "runtime_runs_live"),
        (run_index::REPRESENTATIVE_NEWEST, "runtime_runs_definition"),
    ]
    .into_iter()
    .map(|(sql, index)| (sql.to_owned(), index))
    .collect::<Vec<_>>();
    for after in [false, true] {
        queries.push((
            run_index::list_sql(false, false, after),
            "runtime_runs_started",
        ));
        queries.push((
            run_index::list_sql(true, false, after),
            "runtime_runs_owner",
        ));
        queries.push((
            run_index::list_sql(true, true, after),
            "runtime_runs_definition (owner=? AND def_id=?",
        ));
    }
    for (sql, index) in queries {
        let explain = format!("EXPLAIN QUERY PLAN {sql}");
        let plan =
            f.db.read(move |tx| {
                let mut statement = tx.prepare(&explain)?;
                let mut rows = statement.raw_query();
                let mut plan = Vec::new();
                while let Some(row) = rows.next()? {
                    plan.push(row.get::<_, String>(3)?);
                }
                Ok(plan.join("\n"))
            })
            .await
            .expect("query plan");
        assert!(plan.contains(index), "{sql}\n{plan}");
        // A later page must seek to its place, not walk the index up to it.
        assert!(
            !sql.contains(":started") || plan.contains("started_ms<?"),
            "{sql}\n{plan}"
        );
        assert!(
            !plan.contains("USE TEMP B-TREE FOR ORDER BY") || sql == run_index::LIVE_SERVICES,
            "{sql}\n{plan}"
        );
    }
}

type RunColumns = (String, String, i64, String);

fn run_columns(connection: &rusqlite::Connection) -> Vec<RunColumns> {
    connection
        .prepare("SELECT id,project_id,started_ms,body FROM runtime_runs ORDER BY id")
        .expect("columns")
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("rows")
}

#[tokio::test]
async fn schema_5_keeps_every_run_and_an_older_daemon_refuses() {
    let old_schema = [devbox_projects::MIGRATIONS, &MIGRATIONS[..5]].concat();
    let new_schema = [devbox_projects::MIGRATIONS, MIGRATIONS].concat();
    for filled in [false, true] {
        let root = tempfile::tempdir().expect("owned fixture");
        let file = root.path().join("db");
        let backups = root.path().join("backups");
        let old = Db::open(&file, &backups, "1.0.4", &old_schema).expect("old schema");
        old.write(move |tx| {
            tx.execute(
                "INSERT INTO projects_projects(id,name,path,added_ms) VALUES('p','fixture','/fixture',0)",
                [],
            )?;
            if !filled {
                return Ok(());
            }
            let states = [
                "starting",
                "running",
                "restarting",
                "exited",
                "failed",
                "stopped",
            ];
            for (n, state) in states.into_iter().enumerate() {
                let body = json!({"run": {"state": state, "defId": "task"}}).to_string();
                tx.execute(
                    "INSERT INTO runtime_runs(id,project_id,started_ms,body) VALUES(?1,'p',?2,?3)",
                    rusqlite::params![state, n, body],
                )?;
            }
            tx.execute(
                "INSERT INTO runtime_runs(id,project_id,started_ms,body) VALUES('broken','p',9,?1)",
                ["{\"run\":{\"state\":\"running\""],
            )?;
            Ok(())
        })
        .await
        .expect("legacy rows");
        let before = old.read(|tx| Ok(run_columns(tx))).await.expect("old rows");
        assert_eq!(before.len(), if filled { 7 } else { 0 });
        drop(old);

        let db = Db::open(&file, &backups, "1.0.5", &new_schema).expect("upgrade");
        let (after, computed, foreign_keys) = db
            .read(|tx| {
                let computed = tx
                    .prepare("SELECT id,live,def_id FROM runtime_runs ORDER BY id")?
                    .query_map([], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, Option<i64>>(1)?,
                            row.get::<_, Option<String>>(2)?,
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                let foreign_keys = tx
                    .prepare("PRAGMA foreign_key_check")?
                    .query_map([], |_| Ok(()))?
                    .count();
                Ok((run_columns(tx), computed, foreign_keys))
            })
            .await
            .expect("new rows");
        assert_eq!(after, before);
        assert_eq!(foreign_keys, 0);
        for (id, live, definition) in computed {
            let expected = ["starting", "running", "restarting"].contains(&id.as_str());
            assert_eq!(live, Some(i64::from(expected)), "{id}");
            assert_eq!(
                definition.as_deref(),
                (id != "broken").then_some("task"),
                "{id}"
            );
        }
        let hub = Arc::new(Hub::new());
        let projects = Arc::new(devbox_projects::ProjectsService::new(
            db.clone(),
            hub.clone(),
            root.path().into(),
            vec![],
        ));
        let summary = RuntimeService::new(db.clone(), hub, projects)
            .summary(RunSummaryQuery {})
            .await
            .expect("summary over a broken body");
        assert_eq!(summary.active, if filled { 3 } else { 0 });
        if filled {
            db.write(|tx| {
                let mut valid = stored("good", "p", "task", 10);
                valid.run.state = RunState::Running;
                run_store::put(tx, &valid)?;
                crate::schedule_store::establish(tx, "p", "nightly", "{}", 10, "stamp", false)?;
                Ok(())
            })
            .await
            .expect("unrelated run and schedule");
            db.read(|tx| {
                assert_eq!(
                    run_store::reconcile_candidate_ids(tx, &Default::default())?,
                    ["good"]
                );
                assert!(crate::schedule_store::state(tx, "p", "nightly")?.is_some());
                assert_eq!(run_store::live_runs(tx)?.len(), 1);
                assert!(run_store::problem_history(tx, "p")?.is_empty());
                Ok(())
            })
            .await
            .expect("reconcile after migration");
        }
        drop(db);

        let backup =
            rusqlite::Connection::open(backups.join("devbox-pre-1.0.5.db")).expect("backup");
        assert_eq!(run_columns(&backup), before);
        let version: u32 = backup
            .query_row(
                "SELECT version FROM schema_versions WHERE domain='runtime'",
                [],
                |row| row.get(0),
            )
            .expect("backup version");
        assert_eq!(version, 5);
        assert!(backup.prepare("SELECT live FROM runtime_runs").is_err());
        assert!(Db::open(&file, &backups, "1.0.4", &old_schema).is_err());
    }
}

#[tokio::test]
async fn review_history_skips_consecutive_bad_rows_and_reports_a_scan_limit() {
    let f = Fixture::new().await;
    let mut row = stored("older", &f.project, "check", 1);
    row.run.kind = RunKind::AgentTest;
    row.run.agent_id = Some("agent".into());
    put(&f.db, vec![row]).await;
    let project = f.project.clone();
    f.db.write(move |tx| {
        for (id, body) in [
            ("bad", "{"),
            ("bad2", r#"{"run":{"kind":"agentTest","agentId":"agent"}}"#),
            ("bad3", "{}"),
        ] {
            tx.execute(
                "INSERT INTO runtime_runs VALUES(?1,?2,2,?3)",
                (id, &project, body),
            )?;
        }
        Ok(())
    })
    .await
    .expect("rows");
    for query in [json!({"limit":1}), json!({"limit":1,"agentId":"agent"})] {
        assert_eq!(ids(&call(&f.runs, query).await.expect("page")), ["older"]);
    }
    let project = f.project.clone();
    f.db.write(move |tx| {
        tx.execute("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<1024) INSERT INTO runtime_runs SELECT 'bad-'||i,?1,3,'{' FROM n",[project])
    }).await.expect("bad rows");
    assert!(call(&f.runs, json!({"limit":1})).await.is_err());
}
