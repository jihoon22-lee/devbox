use crate::{
    run_store::{self, StoredRun},
    *,
};
#[tokio::test]
async fn live_unit_lookup_keeps_runs_older_than_the_history_page() {
    let f = crate::personal_run_tests::fixture().await;
    let paths = f.runs.execution().expect("config").paths.clone();
    let project = f.project.clone();
    f.db.write(move |tx| {
        for i in 0..300 {
            run_store::put(
                tx,
                &StoredRun {
                    source_cwd: None,
                    secret_definition: None,
                    windows: None,
                    run: Run {
                        id: format!("run-{i}"),
                        project_id: Some(project.clone()),
                        def_id: "task".into(),
                        kind: RunKind::Task,
                        state: if i == 0 {
                            RunState::Running
                        } else {
                            RunState::Exited
                        },
                        exit: None,
                        started_ms: i,
                        ended_ms: None,
                        restarts: 0,
                        unit: launch::unit_name(&format!("run-{i}"), &paths),
                        ready: true,
                        pid: None,
                        port: None,
                        attempt_id: None,
                        graph_fingerprint: None,
                        agent_id: None,
                        windows: None,
                    },
                    schedule: None,
                    restart: RestartPolicy::No,
                    start_limit: None,
                    worktree: None,
                    start_limit_notified: false,
                },
            )?;
        }
        Ok(())
    })
    .await
    .expect("fixture result");
    let rows = f.runs.live_unit_runs().await.expect("fixture result");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].run_id, "run-0");
    assert_eq!(rows[0].project_id, Some(f.project.clone()));
    assert_eq!(rows[0].def_id, "task");
}
