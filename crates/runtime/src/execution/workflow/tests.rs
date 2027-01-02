use crate::{
    evidence_model::RunOrigin, fake_manager_test_support::in_a_fake_manager,
    personal_run_tests::fixture, *,
};
use devbox_workflows::{DeliveryPermit, WorkflowRun, WorkflowState, WorkflowStore};
use uuid::Uuid;

mod review;

fn git(repo: &std::path::Path, args: &[&str]) {
    assert!(
        std::process::Command::new("git")
            .env_clear()
            .env("PATH", std::env::var_os("PATH").expect("path"))
            .env("HOME", repo.parent().expect("owned home"))
            .current_dir(repo)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "user.name=Tester",
                "-c",
                "user.email=test@example.invalid"
            ])
            .args(args)
            .status()
            .expect("git")
            .success()
    );
}
async fn checkout() -> crate::service_tests::Fixture {
    // An unrelated .git entry in an ancestor of TMPDIR cannot prove this is a plain folder.
    let f = fixture().await;
    let repo = f.root.path().join("repo");
    git(&repo, &["init", "-q", "--template=", "-b", "main"]);
    git(&repo, &["commit", "-qm", "fixture", "--allow-empty"]);
    f
}

async fn claim(f: &crate::service_tests::Fixture) -> (WorkflowStore, WorkflowRun, DeliveryPermit) {
    use devbox_workflows::{
        StepState, WorkflowAction, WorkflowBinding, WorkflowDefinition, WorkflowStep, new_run,
    };
    let store = WorkflowStore::new(f.db.clone(), f.hub.clone());
    let saved = store
        .save(WorkflowDefinition {
            id: Uuid::new_v4().to_string(),
            version: 0,
            name: "검사".into(),
            steps: vec![WorkflowStep {
                id: "step".into(),
                label: "검사".into(),
                needs: vec![],
                action: WorkflowAction::Check {
                    project_id: f.project.clone(),
                    definition: "check".into(),
                    agent_step: None,
                },
            }],
        })
        .await
        .expect("workflow");
    let binding = WorkflowBinding {
        step: "step".into(),
        marker: "a".repeat(64),
        project_id: Some(f.project.clone()),
        path: None,
        branch: None,
        profile: None,
        model: None,
        permission: None,
        detail: "검사".into(),
    };
    let mut run = store
        .create(new_run(Uuid::new_v4().to_string(), saved, vec![binding], 1))
        .await
        .expect("start");
    run.steps[0].state = StepState::Dispatching;
    run.steps[0].request_id = Some(Uuid::new_v4().to_string());
    run.steps[0].cause = Some("user".into());
    let accepted = store.update(run, 2).await.expect("claim");
    let guard = DeliveryPermit::for_claim(&accepted, 0).expect("proof");
    (store, accepted, guard)
}

#[tokio::test]
async fn workflow_dispatch_uses_the_claim_id_and_never_replaces_a_recorded_attempt() {
    if !in_a_fake_manager(
        module_path!(),
        "workflow_dispatch_uses_the_claim_id_and_never_replaces_a_recorded_attempt",
    ) {
        return;
    }
    let f = checkout().await;
    f.define("check", "true", SaveTo::ThisPc).await;
    let (_, _, delivery) = claim(&f).await;
    let request = delivery.request();
    let check = f
        .runs
        .prepare_workflow_check(&f.project, "check")
        .await
        .expect("prepare");
    let marker = check.marker().to_owned();
    assert_eq!(check.definitions(), vec!["check"]);
    let launched = f
        .runs
        .start_workflow_check(check, delivery.clone())
        .await
        .expect("started");
    let id = request.simple().to_string();
    assert_eq!(launched.id, id);
    assert_eq!(
        f.runs
            .lineage(RunId { run_id: id.clone() })
            .await
            .expect("lineage")
            .origin,
        RunOrigin::Workflow
    );
    let next = f
        .runs
        .prepare_workflow_check(&f.project, "check")
        .await
        .expect("prepare");
    assert_eq!(next.marker(), marker);
    assert!(f.runs.start_workflow_check(next, delivery).await.is_err());
    assert_eq!(f.runs.stored(&id).await.expect("preserved").run, launched);
}

#[tokio::test]
async fn workflow_check_refuses_a_replaced_checkout_and_never_runs_a_raw_instruction() {
    let f = checkout().await;
    f.define("check", "true", SaveTo::ThisPc).await;
    assert!(
        f.runs
            .prepare_workflow_check(&f.project, "echo arbitrary")
            .await
            .is_err()
    );
    let check = f
        .runs
        .prepare_workflow_check(&f.project, "check")
        .await
        .expect("bound");
    let (_, _, delivery) = claim(&f).await;
    let request = delivery.request();
    let repo = f.root.path().join("repo");
    std::fs::rename(&repo, f.root.path().join("saved")).expect("move original");
    std::fs::create_dir(&repo).expect("replacement");
    assert!(f.runs.start_workflow_check(check, delivery).await.is_err());
    assert!(f.runs.stored(&request.simple().to_string()).await.is_err());
}

#[tokio::test]
async fn a_pause_during_preflight_cannot_be_undone_by_a_late_start_even_after_resume() {
    if !in_a_fake_manager(
        module_path!(),
        "a_pause_during_preflight_cannot_be_undone_by_a_late_start_even_after_resume",
    ) {
        return;
    }
    let f = checkout().await;
    f.define("check", "true", SaveTo::ThisPc).await;
    let (store, mut run, delivery) = claim(&f).await;
    let id = delivery.request().simple().to_string();
    let check = f
        .runs
        .prepare_workflow_check(&f.project, "check")
        .await
        .expect("check");
    run.state = WorkflowState::Paused;
    let mut paused = store.update(run, 3).await.expect("pause");
    paused.state = WorkflowState::Active;
    store.update(paused, 4).await.expect("resume");
    assert!(matches!(
        f.runs.start_workflow_check(check, delivery).await,
        Err(devbox_protocol::Fail::Domain(RuntimeError::StateChanged))
    ));
    assert!(f.runs.stored(&id).await.is_err());
    let dir = std::env::var_os(crate::fake_manager_test_support::FAKE_MANAGER).expect("manager");
    assert!(!std::path::Path::new(&dir).join("submissions").exists());
}

#[tokio::test]
async fn a_branch_change_after_preparing_the_graph_blocks_the_next_node_in_the_same_folder() {
    if !in_a_fake_manager(
        module_path!(),
        "a_branch_change_after_preparing_the_graph_blocks_the_next_node_in_the_same_folder",
    ) {
        return;
    }
    let f = checkout().await;
    let repo = f.root.path().join("repo");
    f.define("check", "true", SaveTo::ThisPc).await;
    let (_, _, delivery) = claim(&f).await;
    let (check, graph) = f
        .runs
        .workflow_graph(&f.project, "check")
        .await
        .expect("prepared");
    git(&repo, &["switch", "-qc", "other"]);
    assert!(matches!(
        f.runs
            .submit_workflow_graph(graph, delivery, check.review, None)
            .await,
        Err(devbox_protocol::Fail::Domain(RuntimeError::StateChanged))
    ));
}
