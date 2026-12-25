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
