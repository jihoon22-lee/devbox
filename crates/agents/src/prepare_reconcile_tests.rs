use super::*;
use crate::tracker::Resources;

/// A worktree task whose preparation stopped after it recorded `resources`: the daemon
/// restarts and finds the task `Preparing` without a terminal.
async fn interrupted(fixture: &Fixture, slug: &str, resources: Resources) -> (AgentTask, PathBuf) {
    let wt = crate::plan::worktree_dir(&fixture.repo, slug).expect("owned path");
    let branch = format!("agent/{slug}");
    let path = wt.to_str().expect("UTF-8 fixture path");
    git(
        &fixture.repo,
        &["worktree", "add", "-b", &branch, path, "main"],
    );
    let task: AgentTask = serde_json::from_value(serde_json::json!({
        "id":slug,"projectId":fixture.project,"title":"Interrupted","profile":"claude",
        "baseBranch":"main","branch":branch,"worktreePath":wt,"location":"worktree","workdir":wt,"sessionId":null,
        "terminalId":null,"state":"preparing","reason":null,"attention":null,"port":20000,
        "prompt":"","followUps":[],"tokens":null,"prUrl":null,"closedHow":null,
        "createdMs":0,"updatedMs":0,"closedMs":null
    }))
    .expect("owned task");
    let row = task.clone();
    fixture
        .svc
        .db
        .write(move |tx| {
            store::put(tx, &row)?;
            let mut binding = Binding::new(0);
            binding.launch_id = Some("interrupted".into());
            binding.resources = resources;
            store::put_binding(tx, &row.id, &binding)
        })
        .await
        .expect("interrupted preparation");
    (task, wt)
}

async fn resources(fixture: &Fixture, id: &str) -> Resources {
    let id = id.to_owned();
    fixture
        .svc
        .db
        .read(move |tx| store::binding(tx, &id))
        .await
        .expect("read binding")
        .expect("binding")
        .resources
}

#[tokio::test]
async fn reconcile_keeps_owned_resources_after_session_loss() {
    let fixture = Fixture::new().await;
    let (task, wt) = interrupted(&fixture, "owned", Resources::Owned).await;
    fixture.svc.reconcile().await.expect("restart reconcile");
    let failed = fixture.svc.get(&task.id).await.expect("task");
    assert_eq!(failed.state, AgentState::Failed);
    assert_eq!(failed.reason.as_deref(), Some("session_lost"));
    assert_eq!(resources(&fixture, &task.id).await, Resources::Owned);
    // Discarding the failed task is its cleanup: it removes the worktree and the branch.
    let check = fixture
        .svc
        .discard_check(&task.id)
        .await
        .expect("discard confirmation");
    let closed = fixture
        .svc
        .discard(DiscardAgent {
            id: task.id.clone(),
            expect: ReviewExpect {
                head_oid: check.head_oid,
                base_oid: None,
                unmerged_commits: Some(check.unmerged_commits),
                discard_fingerprint: check.fingerprint,
            },
            stop_running: false,
            confirmed: None,
        })
        .await
        .expect("discard owned resources");
    assert_eq!(closed.state, AgentState::Closed);
    assert!(closed.cleanup_error.is_none(), "{closed:?}");
    assert!(!wt.exists(), "owned worktree removed");
    assert!(
        !devbox_git::branches(&fixture.repo)
            .await
            .expect("branches")
            .contains(&"agent/owned".into()),
        "owned branch removed"
    );
    assert_eq!(resources(&fixture, &task.id).await, Resources::Planned);
}

#[tokio::test]
async fn reconcile_keeps_resources_partial_unless_all_owned_ones_match() {
    let fixture = Fixture::new().await;
    // The branch ref is gone although its worktree is still there.
    let (gone, _) = interrupted(&fixture, "gone", Resources::Owned).await;
    git(
        &fixture.repo,
        &["update-ref", "-d", "refs/heads/agent/gone"],
    );
    // The path is registered, but on another branch.
    let (moved, moved_wt) = interrupted(&fixture, "moved", Resources::Owned).await;
    git(&moved_wt, &["switch", "-c", "user-branch"]);
    // Everything is there, but preparation never recorded it as owned.
    let (planned, _) = interrupted(&fixture, "planned", Resources::Planned).await;
    // The directory and the branch are there, but Git no longer lists the worktree.
    let (unregistered, unregistered_wt) =
        interrupted(&fixture, "unregistered", Resources::Owned).await;
    let path = unregistered_wt.to_str().expect("UTF-8 fixture path");
    git(&fixture.repo, &["worktree", "remove", "--force", path]);
    fs::create_dir(&unregistered_wt).expect("owned directory");
    // Git lists the path on its branch, but the path is a link to the worktree.
    let (linked, linked_wt) = interrupted(&fixture, "linked", Resources::Owned).await;
    let real = linked_wt.with_file_name("linked-real");
    fs::rename(&linked_wt, &real).expect("owned worktree move");
    std::os::unix::fs::symlink(&real, &linked_wt).expect("owned link");
    fixture.svc.reconcile().await.expect("restart reconcile");
    let cases = [
        (&gone, false, true),
        (&moved, true, true),
        (&planned, true, true),
        (&unregistered, true, false),
        (&linked, true, true),
    ];
    let (mut observed, mut expected) = (Vec::new(), Vec::new());
    for (task, branch_exists, registered) in cases {
        observed.push((task.id.clone(), resources(&fixture, &task.id).await));
        let partial = Resources::Partial {
            path_exists: true,
            branch_exists: Some(branch_exists),
            worktree_registered: Some(registered),
        };
        expected.push((task.id.clone(), partial));
    }
    assert_eq!(observed, expected);
    for (task, ..) in cases {
        let failed = fixture.svc.get(&task.id).await.expect("task");
        assert_eq!(failed.state, AgentState::Failed);
        assert!(
            failed.worktree_path.is_some(),
            "partial resources stay recorded"
        );
    }
}

/// A worktree task whose start has reserved its folder and branch and made neither.
async fn reserved(fixture: &Fixture, slug: &str) -> AgentTask {
    let wt = crate::plan::worktree_dir(&fixture.repo, slug).expect("owned path");
    let task: AgentTask = serde_json::from_value(serde_json::json!({
        "id":slug,"projectId":fixture.project,"title":"Reserved","profile":"claude",
        "baseBranch":"main","branch":format!("agent/{slug}"),"worktreePath":wt,"workdir":wt,
        "sessionId":null,"terminalId":null,"state":"preparing","reason":null,"attention":null,
        "port":20000,"prompt":"","followUps":[],"tokens":null,"prUrl":null,"closedHow":null,
        "createdMs":0,"updatedMs":0,"closedMs":null,"location":"worktree"
    }))
    .expect("owned task");
    let row = task.clone();
    fixture
        .svc
        .db
        .write(move |tx| {
            store::put(tx, &row)?;
            let mut binding = Binding::new(0);
            binding.launch_id = Some("reserved".into());
            store::put_binding(tx, &row.id, &binding)
        })
        .await
        .expect("reserved start");
    task
}

#[tokio::test]
async fn a_start_that_fails_before_its_folder_becomes_a_project_task() {
    let fixture = Fixture::new().await;
    // The start reports its own failure.
    let failed = reserved(&fixture, "failed").await;
    fixture
        .svc
        .preparation_failed(
            &failed.id,
            &crate::prepare::PreparationFailure::Failed {
                error: Box::new(devbox_protocol::Fail::Domain(AgentsError::NotRepo)),
                launch_id: Some("reserved".into()),
            },
        )
        .await
        .expect("record failure");
    let failed = fixture.svc.get(&failed.id).await.expect("task");
    // The daemon restarts in the middle of the start.
    let restarted = reserved(&fixture, "restarted").await;
    fixture.svc.reconcile().await.expect("restart reconcile");
    let restarted = fixture.svc.get(&restarted.id).await.expect("task");
    let project = fixture
        .svc
        .projects
        .get(&fixture.project)
        .await
        .expect("project")
        .expect("registered");
    for task in [failed, restarted] {
        assert_eq!(task.state, AgentState::Failed, "{task:?}");
        assert_eq!(task.worktree_path, None, "{task:?}");
        assert_eq!(task.workdir, project.path);
        let wire = serde_json::to_value(&task).expect("json");
        assert_eq!(wire["location"], "project", "{task:?}");
    }
}
