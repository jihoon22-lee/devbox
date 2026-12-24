//! What the daemon's tests cannot set up: rows and tables it can no longer read, and a user that
//! appears between the two checks of an automatic or listed cleanup.
use super::teardown_harness::*;
use super::*;

fn refusal<T: std::fmt::Debug>(result: crate::service::Result<T>) -> String {
    match result {
        Err(Fail::Domain(error)) => serde_json::to_value(error).expect("code")["code"]
            .as_str()
            .expect("code")
            .into(),
        other => panic!("not refused: {other:?}"),
    }
}

async fn confirmed(f: &Fixture, task: &AgentTask) -> DiscardAgent {
    let check = f.svc.discard_check(&task.id).await.expect("discard check");
    DiscardAgent {
        id: task.id.clone(),
        expect: ReviewExpect {
            head_oid: check.head_oid,
            base_oid: None,
            unmerged_commits: Some(check.unmerged_commits),
            discard_fingerprint: check.fingerprint,
        },
        stop_running: false,
        confirmed: None,
    }
}

async fn execute(f: &Fixture, sql: &'static str) {
    f.svc
        .db
        .write(move |tx| tx.execute_batch(sql))
        .await
        .expect("owned rows");
}

#[tokio::test]
async fn a_broken_run_or_task_row_does_not_stop_a_discard() {
    let (f, task, wt) = action_fixture().await;
    execute(
        &f,
        "CREATE TABLE runtime_runs (id TEXT PRIMARY KEY, body TEXT NOT NULL);
         INSERT INTO runtime_runs VALUES ('cut','{\"run\":{\"state\":\"running\"');
         INSERT INTO agents_tasks(id,project_id,state,updated_ms,body)
           VALUES ('cut',NULL,'running',0,'{\"workdir\":'), ('list',NULL,'running',0,'[1]');",
    )
    .await;
    let request = confirmed(&f, &task).await;
    let closed = f.svc.discard(request).await.expect("discard");
    assert_eq!(closed.state, AgentState::Closed);
    assert!(!wt.exists(), "{closed:?}");
}

/// A `runtime_runs` table whose shape devbox does not know.
const UNKNOWN_RUNS: &str = "CREATE TABLE runtime_runs (id TEXT PRIMARY KEY);";

#[tokio::test]
async fn nothing_is_removed_when_the_users_cannot_be_read() {
    const CODE: &str = "agents.folder_use_unknown";
    let (mut f, task, wt) = action_fixture().await;
    let marker = approve_teardown(&f, &task, &wt, &[]).await;
    execute(&f, UNKNOWN_RUNS).await;
    let before = f.svc.get(&task.id).await.expect("task");
    let request = confirmed(&f, &task).await;
    assert_eq!(refusal(f.svc.discard(request).await), CODE);
    assert_eq!(f.svc.get(&task.id).await.expect("task"), before);
    assert!(wt.exists() && has_branch(&f).await && !marker.exists());

    set_cleanup(&mut f, true);
    let closed = close(&f, &task, MergeKind::Merge).await;
    assert_eq!(closed.state, AgentState::Closed);
    assert_eq!(note_of(&closed)["code"], CODE);
    assert!(wt.exists() && has_branch(&f).await && !marker.exists());

    let listing = f.svc.cleanup_candidates(CleanupCandidates {
        project_id: f.project.clone(),
    });
    assert_eq!(refusal(listing.await), CODE);
    let request = CleanupAgents {
        project_id: f.project.clone(),
        worktrees: vec![wt.to_string_lossy().into_owned()],
        branches: vec!["agent/review".into()],
    };
    assert_eq!(refusal(f.svc.cleanup(request).await), CODE);
    assert!(wt.exists() && has_branch(&f).await && !marker.exists());
}

/// The teardown says it started and waits, so a run can appear between the two checks.
#[tokio::test]
async fn a_user_that_appears_during_teardown_keeps_the_folder() {
    const CODE: &str = "agents.folder_in_use";
    for manual in [false, true] {
        let (mut f, task, wt) = action_fixture().await;
        let started = f.root.path().join("started");
        let go = f.root.path().join("go");
        let wait = format!(
            "touch {}; while [ ! -e {} ]; do sleep 0.02; done",
            crate::plan::sh_quote(started.to_str().expect("path")),
            crate::plan::sh_quote(go.to_str().expect("path")),
        );
        approve_teardown(&f, &task, &wt, &[&wait]).await;
        execute(
            &f,
            "CREATE TABLE runtime_runs (id TEXT PRIMARY KEY, body TEXT NOT NULL);",
        )
        .await;
        set_cleanup(&mut f, !manual);
        let row = serde_json::json!({
            "run": {"state": "running", "defId": "keeper"}, "source_cwd": wt,
        })
        .to_string();
        let enter = async {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while !started.exists() {
                assert!(std::time::Instant::now() < deadline, "teardown never ran");
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            f.svc
                .db
                .write(move |tx| tx.execute("INSERT INTO runtime_runs VALUES ('late',?1)", [row]))
                .await
                .expect("owned run");
            fs::write(&go, "").expect("release the teardown");
        };
        if manual {
            close(&f, &task, MergeKind::Merge).await;
            let options = listed(&f).await;
            let (result, ()) = tokio::join!(f.svc.cleanup(offered(&f, &options)), enter);
            assert_eq!(refusal(result), CODE);
        } else {
            let (closed, ()) = tokio::join!(close(&f, &task, MergeKind::Merge), enter);
            assert_eq!(note_of(&closed)["code"], CODE);
        }
        assert!(wt.exists() && has_branch(&f).await, "manual {manual}");
    }
}
