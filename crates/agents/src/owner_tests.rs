//! What each reader does for a task with no project rights or no base branch.
use super::*;
use crate::{CleanupCandidates, GetAgentPatch};
use devbox_protocol::Fail;
use serde_json::{Value, json};

/// No RPC makes these records yet, so they go into the store as they would be written.
async fn put(f: &Fixture, mut record: Value) -> AgentTask {
    let base = json!({
        "title":"Folder","profile":"claude","branch":null,"worktreePath":null,"sessionId":null,
        "terminalId":"t-owner","state":"idle","reason":null,"attention":null,"port":20300,
        "prompt":"","followUps":[],"tokens":null,"prUrl":null,"closedHow":null,"createdMs":0,
        "updatedMs":0,"closedMs":null
    });
    for (key, value) in base.as_object().expect("base record") {
        record
            .as_object_mut()
            .expect("record")
            .entry(key.clone())
            .or_insert_with(|| value.clone());
    }
    let task: AgentTask = serde_json::from_value(record).expect("task record");
    let row = task.clone();
    f.svc
        .db
        .write(move |tx| {
            crate::store::put(tx, &row)?;
            crate::store::put_binding(tx, &row.id, &Binding::new(0))
        })
        .await
        .expect("stored task");
    task
}

/// A folder task that is only linked to the fixture's project.
async fn folder_task(f: &Fixture, id: &str, location: &str) -> AgentTask {
    let folder = f.root.path().join(id);
    fs::create_dir(&folder).expect("task folder");
    // A directory task keeps a base here, so the location alone must refuse.
    let base = (location == "directory").then_some("main");
    put(
        f,
        json!({"id":id,"projectId":f.project,"location":location,"baseBranch":base,"workdir":folder}),
    )
    .await
}

async fn project_task_without_a_base(f: &Fixture) -> AgentTask {
    put(
        f,
        json!({"id":"no-base","projectId":f.project,"location":"project","baseBranch":null,"workdir":f.repo}),
    )
    .await
}

fn code<T: std::fmt::Debug>(result: crate::service::Result<T>) -> String {
    match result {
        Err(Fail::Domain(error)) => devbox_protocol::to_wire(&error).code,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// The codes of the actions that compare against the base branch.
async fn git_actions(f: &Fixture, id: &str) -> Vec<(&'static str, String)> {
    let expect = || ReviewExpect {
        head_oid: "0".repeat(40),
        base_oid: Some("0".repeat(40)),
        unmerged_commits: Some(0),
        discard_fingerprint: None,
    };
    vec![
        (
            "rebase",
            code(
                f.svc
                    .rebase(RebaseAgent {
                        id: id.into(),
                        stop_running: false,
                        confirmed: None,
                    })
                    .await,
            ),
        ),
        ("rebase_abort", code(f.svc.rebase_abort(id).await)),
        (
            "merge",
            code(
                f.svc
                    .merge(MergeAgent {
                        id: id.into(),
                        strategy: MergeKind::Merge,
                        message: None,
                        expect: expect(),
                        stop_running: false,
                        confirmed: None,
                    })
                    .await,
            ),
        ),
        (
            "pr",
            code(
                f.svc
                    .pr(PrAgent {
                        id: id.into(),
                        title: None,
                        body: None,
                        expect: expect(),
                        stop_running: false,
                        confirmed: None,
                    })
                    .await,
            ),
        ),
        (
            "discard",
            code(
                f.svc
                    .discard(DiscardAgent {
                        id: id.into(),
                        expect: expect(),
                        stop_running: false,
                        confirmed: None,
                    })
                    .await,
            ),
        ),
        ("discard_check", code(f.svc.discard_check(id).await)),
        (
            "patch",
            code(
                f.svc
                    .patch(GetAgentPatch {
                        id: id.into(),
                        path: "tracked".into(),
                    })
                    .await,
            ),
        ),
    ]
}

async fn run_test(f: &Fixture, id: &str) -> (crate::service::Result<AgentTest>, bool) {
    let mut ran = false;
    let result = f
        .svc
        .test_with_runner(id, |_| {
            ran = true;
            async {
                Ok(AgentTest {
                    run_id: "owned-run".into(),
                })
            }
        })
        .await;
    (result, ran)
}

async fn approve_test_command(f: &Fixture) {
    fs::create_dir_all(f.repo.join(".devbox")).expect("config folder");
    fs::write(
        f.repo.join(".devbox/devbox.toml"),
        "[agent]\ntest='printf test-only'\n",
    )
    .expect("config");
    let preview = f
        .svc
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
        .expect("preview");
    f.svc
        .projects
        .trust_approve(devbox_projects::TrustApprove {
            id: f.project.clone(),
            expected_canonical_path: preview.canonical_path,
            expected_digest: preview.digest.expect("digest"),
            expected_scope_version: preview.scope_version,
        })
        .await
        .expect("approval");
}

#[tokio::test]
async fn a_linked_folder_task_has_no_project_rights() {
    let (f, _, _) = action_fixture().await;
    approve_test_command(&f).await;
    for location in ["managed", "directory"] {
        let task = folder_task(&f, location, location).await;
        for (action, refused) in git_actions(&f, &task.id).await {
            assert_eq!(refused, "agents.not_in_project", "{location} {action}");
        }
        let (result, ran) = run_test(&f, &task.id).await;
        assert_eq!(code(result), "agents.not_in_project", "{location} test");
        assert!(!ran, "no run starts");
        assert_eq!(
            code(f.svc.run_worktree(&f.project, &task.id).await),
            "agents.not_in_project"
        );
        assert!(f.svc.changes(&task.id).await.expect("changes").is_none());
        assert!(
            f.svc
                .commits(&task.id)
                .await
                .expect("commits")
                .items
                .is_empty()
        );
        assert!(!f.svc.rebase_status(&task.id).await.expect("status").owned);
        assert_eq!(f.svc.get(&task.id).await.expect("row"), task);
    }
    // Even a closed one that names a work folder and branch is none of the project's to clean.
    let folder = f.root.path().join("ended-with-worktree");
    fs::create_dir(&folder).expect("task folder");
    put(
        &f,
        json!({"id":"chosen","projectId":f.project,"location":"directory","baseBranch":"main",
            "workdir":folder,"worktreePath":folder,"branch":"agent/chosen","state":"closed",
            "closedHow":"ended","closedMs":1}),
    )
    .await;
    let candidates = f
        .svc
        .cleanup_candidates(CleanupCandidates {
            project_id: f.project.clone(),
        })
        .await
        .expect("candidates");
    assert!(candidates.worktrees.is_empty() && candidates.branches.is_empty());
}

#[tokio::test]
async fn a_project_task_without_a_base_refuses_only_git_work() {
    let (f, _, _) = action_fixture().await;
    approve_test_command(&f).await;
    let task = project_task_without_a_base(&f).await;
    for (action, refused) in git_actions(&f, &task.id).await {
        assert_eq!(refused, "agents.no_base_branch", "{action}");
    }
    assert_eq!(f.svc.get(&task.id).await.expect("row"), task);
    assert_eq!(
        code(f.svc.run_worktree(&f.project, &task.id).await),
        "agents.unsafe_worktree"
    );
    assert!(f.svc.changes(&task.id).await.expect("changes").is_none());
    assert!(
        f.svc
            .commits(&task.id)
            .await
            .expect("commits")
            .items
            .is_empty()
    );
    assert!(!f.svc.rebase_status(&task.id).await.expect("status").owned);
    let (result, ran) = run_test(&f, &task.id).await;
    result.expect("the test needs trust, not a base branch");
    assert!(ran);
}

#[tokio::test]
async fn git_stats_skips_tasks_without_a_base() {
    let (f, normal, _) = action_fixture().await;
    project_task_without_a_base(&f).await;
    folder_task(&f, "folder", "managed").await;
    let stats = f.svc.git_stats().await.expect("stats");
    let ids: Vec<_> = stats.items.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(ids, [normal.id.as_str()]);
    assert!(stats.failures.is_empty(), "{:?}", stats.failures);
}

#[tokio::test]
async fn an_ended_folder_task_still_answers_changes() {
    let f = Fixture::new().await;
    let folder = f.root.path().join("ended");
    fs::create_dir(&folder).expect("task folder");
    let task = put(
        &f,
        json!({"id":"ended","projectId":null,"location":"managed","baseBranch":null,"workdir":folder,
            "state":"closed","closedHow":"discarded","closedMs":1}),
    )
    .await;
    assert!(f.svc.changes(&task.id).await.expect("changes").is_none());
    assert!(
        f.svc
            .commits(&task.id)
            .await
            .expect("commits")
            .items
            .is_empty()
    );
}
