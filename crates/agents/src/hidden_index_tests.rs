use super::teardown_harness::{close, has_branch, listed, set_cleanup};
use super::*;

fn discard_request(task: &AgentTask, check: DiscardCheck) -> DiscardAgent {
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

#[tokio::test]
async fn hidden_index_entries_keep_the_folder_out_of_ordinary_cleanup() {
    let (mut f, task, wt) = action_fixture().await;
    set_cleanup(&mut f, false);
    close(&f, &task, MergeKind::Merge).await;
    let initial = listed(&f).await;
    assert_eq!(initial.branches, ["agent/review"]);

    for flag in ["assume-unchanged", "skip-worktree"] {
        git(&wt, &["update-index", &format!("--{flag}"), "tracked"]);
        fs::write(wt.join("tracked"), "owned local change\n").expect("fixture edit");
        assert!(devbox_git::status(&wt).await.expect("status").clean);
        let options = listed(&f).await;
        assert!(
            options.worktrees.is_empty() && options.branches.is_empty(),
            "{flag}: {options:?}"
        );
        assert!(
            f.svc
                .cleanup(teardown_harness::offered(&f, &initial))
                .await
                .is_err()
        );
        f.svc.cleanup_closed_after_quiesce(&task.id, &None).await;
        let closed = f.svc.get(&task.id).await.expect("closed task");
        assert_eq!(
            teardown_harness::note_of(&closed)["code"],
            "agents.worktree_changes_hidden"
        );
        assert_eq!(
            fs::read_to_string(wt.join("tracked")).expect("kept file"),
            "owned local change\n"
        );
        assert!(has_branch(&f).await);
        git(&wt, &["update-index", &format!("--no-{flag}"), "tracked"]);
        git(&wt, &["restore", "--", "tracked"]);
    }
}

#[tokio::test]
async fn hidden_index_entries_block_discard_confirmation_and_an_older_request() {
    let (f, task, wt) = action_fixture().await;
    let check = f
        .svc
        .discard_check(&task.id)
        .await
        .expect("original review");
    let request = discard_request(&task, check);
    for flag in ["assume-unchanged", "skip-worktree"] {
        git(&wt, &["update-index", &format!("--{flag}"), "tracked"]);
        fs::write(wt.join("tracked"), "owned local change\n").expect("fixture edit");
        assert!(
            matches!(
                f.svc.discard_check(&task.id).await,
                Err(Fail::Domain(AgentsError::WorktreeChangesHidden))
            ),
            "{flag}: discard offered"
        );
        assert!(matches!(
            f.svc.discard(request.clone()).await,
            Err(Fail::Domain(AgentsError::WorktreeChangesHidden))
        ));
        assert_ne!(
            f.svc.get(&task.id).await.expect("open task").state,
            AgentState::Closed
        );
        assert_eq!(
            fs::read_to_string(wt.join("tracked")).expect("kept file"),
            "owned local change\n"
        );
        assert!(has_branch(&f).await);
        git(&wt, &["update-index", &format!("--no-{flag}"), "tracked"]);
        git(&wt, &["restore", "--", "tracked"]);
    }
}

#[tokio::test]
async fn discard_allows_a_sparse_worktree_with_only_absent_entries() {
    let (f, task, wt) = action_fixture().await;
    git(
        &wt,
        &["sparse-checkout", "set", "--no-cone", "/nothing-matches"],
    );
    assert!(!wt.join("tracked").exists());
    assert_eq!(
        devbox_git::mutate::index_undo(&wt)
            .await
            .expect("sparse index"),
        devbox_git::mutate::IndexUndo::NoPlainEntry
    );
    let check = f.svc.discard_check(&task.id).await.expect("sparse review");
    assert_eq!(check.dirty_files, 0);
    let closed = f
        .svc
        .discard(discard_request(&task, check))
        .await
        .expect("sparse discard");
    assert_eq!(closed.cleanup_error, None);
    assert!(!wt.exists() && !has_branch(&f).await);
}

#[test]
fn discard_rechecks_index_flags_after_approved_teardown() {
    teardown_harness::cases(
        "hidden_index_tests::discard_rechecks_index_flags_after_approved_teardown",
        &["late-index-flag"],
        |_| async {
            let (f, task, wt) = action_fixture().await;
            let marker = teardown_harness::approve_teardown(
                &f,
                &task,
                &wt,
                &["git update-index --assume-unchanged tracked"],
            )
            .await;
            let check = f.svc.discard_check(&task.id).await.expect("review");
            let result = f.svc.discard(discard_request(&task, check)).await;
            assert!(marker.is_file());
            assert!(matches!(
                result,
                Err(Fail::Domain(AgentsError::WorktreeChangesHidden))
            ));
            assert_ne!(
                f.svc.get(&task.id).await.expect("open task").state,
                AgentState::Closed
            );
            assert!(wt.is_dir() && has_branch(&f).await);
            assert!(teardown_harness::receipt("remove").is_empty());
        },
    );
}
