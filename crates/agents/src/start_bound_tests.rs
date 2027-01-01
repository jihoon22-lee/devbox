//! Only the fixture's own CLI, shell, project, checkout and tmux socket.
use super::{
    Fixture, git,
    start_task_tests::{counts, start, worktree},
};
use std::path::Path;

#[tokio::test]
async fn an_approved_worktree_uses_one_request_and_exactly_the_reviewed_commit() {
    let f = Fixture::new().await;
    let input = start("prepared", worktree(&f.project));
    let guard = f.svc.bind_start(&input).await.expect("snapshot");
    assert_eq!(counts(&f).await, (0, 0));
    let task = f
        .svc
        .start_bound(input.clone(), guard.clone())
        .await
        .expect("reservation");
    let repeat = f
        .svc
        .start_bound(input.clone(), guard.clone())
        .await
        .expect("same reservation");
    assert_eq!(repeat.id, task.id);
    let result = f
        .svc
        .started(input)
        .await
        .expect("lookup")
        .expect("receipt");
    assert!(result.same);
    assert_eq!(task.id, result.id);
    f.drain().await;
    assert_eq!(counts(&f).await.0, 1);
    let folder = Path::new(&task.workdir);
    assert_ne!(folder, f.repo);
    assert!(folder.join(".git").is_file());
    let actual =
        devbox_git::checked_out::branch_commit(folder, task.branch.as_deref().expect("branch"))
            .await
            .expect("revision");
    assert_eq!(actual, guard.base());
}

#[tokio::test]
async fn input_profile_and_branch_drift_are_refused_before_the_reservation() {
    let f = Fixture::new().await;
    let input = start("drift", worktree(&f.project));
    let guard = f.svc.bind_start(&input).await.expect("snapshot");
    let mut changed = input.clone();
    changed.prompt = "different".into();
    assert!(f.svc.start_bound(changed, guard.clone()).await.is_err());
    let mut changed = input.clone();
    changed.profile = "codex".into();
    assert!(f.svc.start_bound(changed, guard.clone()).await.is_err());
    git(&f.repo, &["commit", "--allow-empty", "-m", "next"]);
    assert!(f.svc.start_bound(input.clone(), guard).await.is_err());
    assert_eq!(counts(&f).await, (0, 0));
    assert!(f.svc.started(input).await.expect("lookup").is_none());
    f.drain().await;
}

#[tokio::test]
async fn a_configuration_change_after_checkout_stops_before_copy_or_terminal_and_keeps_files() {
    use crate::chat::fault::Fault;
    let f = Fixture::new().await;
    let conf = f.repo.join(".devbox");
    std::fs::create_dir_all(&conf).expect("config folder");
    std::fs::write(conf.join("devbox.toml"), "[agent]\ncopy=['local.txt']\n").expect("copy list");
    std::fs::write(f.repo.join("local.txt"), "read only").expect("input");
    let input = start("changed-after-add", worktree(&f.project));
    let guard = f.svc.bind_start(&input).await.expect("preview");
    let hold = f.svc.gate.stop(Fault::BoundCheckout);
    let task = f.svc.start_bound(input, guard).await.expect("reserved");
    hold.reached().await;
    let path = Path::new(&task.workdir);
    std::fs::write(path.join("keep"), "kept").expect("user change");
    std::fs::write(conf.join("devbox.toml"), "[agent]\nsetup=['false']\n")
        .expect("no longer authorized");
    hold.release();
    f.drain().await;
    let failed = f.svc.get(&task.id).await.expect("preserved task");
    assert_eq!(failed.state, crate::state::AgentState::Failed);
    assert_eq!(counts(&f).await, (1, 0));
    assert!(!path.join("local.txt").exists());
    assert_eq!(
        std::fs::read_to_string(path.join("keep")).expect("owned file"),
        "kept"
    );
}

#[tokio::test]
async fn same_git_root_cannot_hide_a_replaced_registered_subdirectory() {
    let f = Fixture::new().await;
    let inner = f.repo.join("package");
    std::fs::create_dir(&inner).expect("package");
    let project = f
        .svc
        .projects
        .add(devbox_projects::AddProject {
            path: inner.display().to_string(),
        })
        .await
        .expect("registered");
    let p = start("moved-project", worktree(&project.id));
    let preview = f.svc.bind_start(&p).await.expect("preview");
    std::fs::rename(&inner, f.repo.join("previous")).expect("moved aside");
    std::fs::create_dir(&inner).expect("replaced");
    assert!(!preview.agrees(&f.svc, &p).await);
    assert!(f.svc.start_bound(p, preview).await.is_err());
    assert_eq!(counts(&f).await, (0, 0));
    f.drain().await;
}

#[tokio::test]
async fn workflow_start_requires_the_matching_claim_at_reservation_even_after_resume() {
    let f = Fixture::new().await;
    let permit = crate::chat::workflow_tests::claim(
        &f.svc,
        devbox_workflows::WorkflowAction::Agent {
            project_id: f.project.clone(),
            base_branch: Some("main".into()),
            profile: "claude".into(),
            instruction: "fixed".into(),
            share: vec![],
        },
    )
    .await;
    let mut input = start(&permit.request().to_string(), worktree(&f.project));
    input.mode = crate::AgentMode::Chat;
    input.prompt = "fixed".into();
    let initial = f.svc.bind_start(&input).await.expect("review");
    let bound = initial.clone().with_delivery(permit);
    assert!(bound.agrees(&f.svc, &input).await);
    assert_eq!(
        bound.marker().expect("bound"),
        initial.marker().expect("initial")
    );
    let mut other = input.clone();
    other.request_id = uuid::Uuid::new_v4().to_string();
    assert!(f.svc.start_bound(other, bound.clone()).await.is_err());
    f.svc
        .db
        .write(|tx| {
            tx.execute_batch(
                "UPDATE workflow_runs SET state='paused',epoch=epoch+1;
        UPDATE workflow_runs SET state='active';",
            )
        })
        .await
        .expect("pause and resume");
    assert!(f.svc.start_bound(input.clone(), bound).await.is_err());
    f.drain().await;
    assert!(f.svc.started(input).await.expect("lookup").is_none());
    assert_eq!(counts(&f).await, (0, 0));
}
