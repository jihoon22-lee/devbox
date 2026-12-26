use crate::{service_tests::Fixture, *};
use devbox_protocol::Fail;
async fn consent(f: &Fixture) -> devbox_projects::trust::AuthorizedConfig {
    let preview = f
        .projects
        .trust_preview(
            devbox_projects::TrustPreviewParams {
                id: f.project.clone(),
                operation: devbox_projects::TrustOperation::Test,
                agent_id: None,
                worktrees: vec![],
                worktree: None,
            },
            true,
            vec![],
        )
        .await
        .expect("fixture result");
    f.projects
        .trust_approve(devbox_projects::TrustApprove {
            id: f.project.clone(),
            expected_canonical_path: preview.canonical_path,
            expected_digest: preview.digest.expect("fixture value"),
            expected_scope_version: preview.scope_version,
        })
        .await
        .expect("fixture result");
    f.projects
        .test_snapshot(&f.project)
        .await
        .expect("fixture result")
        .expect("fixture value")
}
#[tokio::test]
async fn agent_test_rejects_stale_or_reapproved_changed_snapshot_and_command_substitution_without_resources()
 {
    for mode in ["stale", "reapproved", "command", "project"] {
        let f = Fixture::new().await;
        f.write("[agent]\ntest='true'\n");
        let snapshot = consent(&f).await;
        match mode {
            "stale" | "reapproved" => {
                f.write("# whole-byte digest changed\n[agent]\ntest='true'\n");
                if mode == "reapproved" {
                    consent(&f).await;
                }
            }
            _ => {}
        }
        let result = f
            .runs
            .start_agent_test(AgentTestRequest {
                agent_id: "fixture".into(),
                project_id: if mode == "project" {
                    "foreign".into()
                } else {
                    f.project.clone()
                },
                cwd: f.root.path().join("repo"),
                command: if mode == "command" {
                    "evil".into()
                } else {
                    "true".into()
                },
                snapshot,
            })
            .await;
        assert!(
            matches!(
                result,
                Err(Fail::Domain(RuntimeError::ProjectTrustRequired { .. }))
            ),
            "{mode}: {result:?}"
        );
        assert!(
            f.runs
                .runs(RunsQuery {
                    owner: None,
                    project_id: None,
                    agent_id: None,
                    limit: 100,
                    ..Default::default()
                })
                .await
                .expect("fixture result")
                .items
                .is_empty()
        );
    }
}

#[tokio::test]
async fn runs_query_filters_agent_tests_by_agent_id_and_backfills_legacy_worktree() {
    let f = Fixture::new().await;
    let seed = |id: &str, kind: RunKind, agent_id: Option<&str>, worktree: Option<&str>| {
        crate::run_store::StoredRun {
            source_cwd: None,
            secret_definition: None,
            windows: None,
            schedule: None,
            run: Run {
                id: id.into(),
                project_id: Some(f.project.clone()),
                def_id: "[agent] test".into(),
                kind,
                state: RunState::Exited,
                exit: None,
                started_ms: 10,
                ended_ms: Some(20),
                restarts: 0,
                unit: format!("devbox-{id}.service"),
                ready: false,
                pid: None,
                port: None,
                attempt_id: None,
                graph_fingerprint: None,
                agent_id: agent_id.map(str::to_owned),
                windows: None,
            },
            restart: RestartPolicy::No,
            start_limit: None,
            worktree: worktree.map(str::to_owned),
            start_limit_notified: false,
        }
    };
    let rows = [
        seed(
            "r-new",
            RunKind::AgentTest,
            Some("agent-1"),
            Some("agent-1"),
        ),
        seed("r-legacy", RunKind::AgentTest, None, Some("agent-1")),
        seed(
            "r-other",
            RunKind::AgentTest,
            Some("agent-2"),
            Some("agent-2"),
        ),
        seed("r-task", RunKind::Task, None, Some("agent-1")),
    ];
    let mut unrelated = seed("unrelated", RunKind::Task, None, None);
    f.db.write(move |tx| {
        for i in 0..101 {
            unrelated.run.id = format!("unrelated-{i}");
            unrelated.run.started_ms = 11 + i;
            crate::run_store::put(tx, &unrelated)?;
        }
        for row in &rows {
            crate::run_store::put(tx, row)?;
        }
        Ok(())
    })
    .await
    .expect("seed runs");

    let latest = f
        .runs
        .runs(RunsQuery {
            owner: None,
            project_id: Some(f.project.clone()),
            agent_id: Some("agent-1".into()),
            limit: 1,
            ..Default::default()
        })
        .await
        .expect("latest agent test despite unrelated newer activity");
    assert_eq!(latest.items[0].id, "r-legacy");
    let filtered = f
        .runs
        .runs(RunsQuery {
            owner: None,
            project_id: Some(f.project.clone()),
            agent_id: Some("agent-1".into()),
            limit: 100,
            ..Default::default()
        })
        .await
        .expect("filtered runs");
    let ids: Vec<&str> = filtered.items.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, vec!["r-legacy", "r-new"]);
    assert!(
        filtered
            .items
            .iter()
            .all(|r| r.agent_id.as_deref() == Some("agent-1"))
    );
}
