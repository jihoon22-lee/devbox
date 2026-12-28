use super::*;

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
                "INSERT INTO runtime_runs VALUES(?1,'project:'||?2,?2,2,?3)",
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
        tx.execute("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<1024) INSERT INTO runtime_runs SELECT 'bad-'||i,'project:'||?1,?1,3,'{' FROM n",[project])
    }).await.expect("bad rows");
    assert!(call(&f.runs, json!({"limit":1})).await.is_err());
}

#[tokio::test]
async fn review_legacy_project_history_precedes_the_limit() {
    let f = Fixture::new().await;
    let mut rows = vec![stored("project", &f.project, "web", 0)];
    for n in 1..=100 {
        let mut row = stored(&format!("personal-{n}"), &f.project, "web", n);
        row.run.project_id = None;
        rows.push(row);
    }
    put(&f.db, rows).await;
    let legacy = f
        .runs
        .project_runs(RunsQuery::default())
        .await
        .expect("older client");
    assert_eq!(legacy.items.len(), 1);
    assert_eq!(legacy.items[0].id, "project");
}

#[tokio::test]
async fn review_cannot_reassign_an_existing_run() {
    let f = Fixture::new().await;
    let mut row = stored("project", &f.project, "web", 0);
    put(&f.db, vec![row.clone()]).await;
    row.run.project_id = None;
    assert!(
        f.db.write(move |tx| run_store::put(tx, &row))
            .await
            .is_err()
    );
}

#[test]
fn problem_runs_use_one_snapshot_when_a_live_run_finishes() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .expect("runtime");
    runtime.block_on(async {
        let f = crate::personal_run_tests::fixture().await;
        let mut run = stored("finishing", &f.project, "build", 1);
        run.run.state = RunState::Running;
        run.run.unit = launch::unit_name(&run.run.id, &f.runs.execution().expect("config").paths);
        put(&f.db, vec![run.clone()]).await;

        // Queue the first Db::read behind a barrier on the only blocking worker.
        // Commit the exit after that read, before the caller can request another.
        let (release, wait) = std::sync::mpsc::channel();
        let barrier = tokio::task::spawn_blocking(move || wait.recv().expect("released"));
        let mut page = std::pin::pin!(f.runs.problem_runs(&f.project));
        std::future::poll_fn(|cx| {
            assert!(page.as_mut().poll(cx).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
        release.send(()).expect("release");
        barrier.await.expect("barrier");
        tokio::task::spawn_blocking(|| ())
            .await
            .expect("first read finished");
        run.run.state = RunState::Exited;
        put(&f.db, vec![run]).await;

        let page = page.await.expect("snapshot");
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].run_id, "finishing");
        assert!(page.items[0].live);
        let next = f.runs.problem_runs(&f.project).await.expect("after exit");
        assert_eq!(next.items.len(), 1);
        assert!(!next.items[0].live);
    });
}

#[tokio::test]
async fn problem_runs_limit_only_readable_history_and_keep_valid_project_units() {
    let f = crate::personal_run_tests::fixture().await;
    let other = other_project(&f).await;
    let paths = &f.runs.execution().expect("config").paths;
    let mut rows: Vec<_> = (1..=128)
        .map(|n| stored(&format!("done-{n:03}"), &f.project, "task", n))
        .collect();
    for (id, owner) in [
        ("live-b", &f.project),
        ("live-a", &f.project),
        ("live-foreign", &other),
        ("bad.unit", &f.project),
        ("wrong-unit", &f.project),
    ] {
        let mut run = stored(id, owner, "task", 0);
        run.run.state = RunState::Running;
        if id != "wrong-unit" {
            run.run.unit = launch::unit_name(id, paths);
        }
        rows.push(run);
    }
    put(&f.db, rows).await;
    f.db.write(|tx| {
        tx.execute(
            "INSERT INTO runtime_runs(id,owner,project_id,started_ms,body)
             SELECT 'broken',owner,project_id,200,'{' FROM runtime_runs WHERE id='live-a'",
            [],
        )
    })
    .await
    .expect("unreadable history");
    let page = f.runs.problem_runs(&f.project).await.expect("exact page");
    assert!(!page.truncated);
    assert_eq!(page.items.len(), 130);
    assert_eq!(page.items[0].run_id, "done-128");
    assert_eq!(page.items[127].run_id, "done-001");
    assert_eq!(page.items[128].run_id, "live-a");
    assert_eq!(page.items[129].run_id, "live-b");

    put(&f.db, vec![stored("newest", &f.project, "task", 129)]).await;
    let page = f.runs.problem_runs(&f.project).await.expect("overflow");
    assert!(page.truncated);
    assert_eq!(page.items.len(), 130);
    assert_eq!(page.items[127].run_id, "done-002");
    assert!(page.items[128..].iter().all(|run| run.live));
}
