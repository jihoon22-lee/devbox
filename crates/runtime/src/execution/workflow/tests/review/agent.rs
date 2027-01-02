use super::*;

#[tokio::test]
async fn workflow_agent_test_uses_the_reviewed_approval_without_relocking_the_owner() {
    if !in_a_fake_manager(
        module_path!(),
        "workflow_agent_test_uses_the_reviewed_approval_without_relocking_the_owner",
    ) {
        return;
    }
    for reapproved in [false, true] {
        let f = checkout().await;
        f.write("[agent]\ntest='true'\n");
        let state = f
            .projects
            .run_config_status(&f.project)
            .await
            .expect("file");
        let cwd = f.root.path().join("repo");
        f.projects
            .trust_approve(devbox_projects::TrustApprove {
                id: f.project.clone(),
                expected_canonical_path: cwd.to_string_lossy().into_owned(),
                expected_digest: state.digest,
                expected_scope_version: devbox_projects::trust::SCOPE_VERSION,
            })
            .await
            .expect("approved test");
        let (registration, _) = f
            .projects
            .reviewed_run_config(&f.project)
            .await
            .expect("review");
        let sealed =
            f.db.read(devbox_secrets::sealed_revision)
                .await
                .expect("sealed");
        let review = WorkflowReview::agent(registration, sealed);
        let (_, _, permit) = claim(&f).await;
        let id = permit.request().simple().to_string();
        if reapproved {
            // A distinct timestamp even when both approvals fit in one millisecond.
            Edit::Approval.apply(&f.runs, &f.project).await;
        }
        let snapshot = f
            .projects
            .test_snapshot(&f.project)
            .await
            .expect("snapshot")
            .expect("test");
        let test = AgentTestRequest {
            agent_id: "fixture".into(),
            project_id: f.project.clone(),
            cwd,
            command: "true".into(),
            snapshot,
        };
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            f.runs
                .workflow_agent_test(test, permit, "main".into(), review),
        )
        .await
        .expect("owner lock remains available");
        if reapproved {
            assert!(matches!(
                result,
                Err(Fail::Domain(RuntimeError::StateChanged))
            ));
            assert!(matches!(
                f.runs.stored(&id).await,
                Err(Fail::Domain(RuntimeError::RunNotFound { .. }))
            ));
        } else {
            let run = result.expect("reviewed test");
            assert_eq!(run.id, id);
            assert_eq!(run.kind, RunKind::AgentTest);
            assert_eq!(run.agent_id.as_deref(), Some("fixture"));
            assert_eq!(
                f.runs
                    .lineage(RunId { run_id: id })
                    .await
                    .expect("lineage")
                    .origin,
                RunOrigin::Workflow
            );
        }
    }
    let dir = PathBuf::from(std::env::var_os(FAKE_MANAGER).expect("manager"));
    let submitted = std::fs::read_to_string(dir.join("submissions")).expect("manager calls");
    assert_eq!(submitted.lines().count(), 1);
}
