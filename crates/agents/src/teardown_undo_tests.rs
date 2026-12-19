//! Cleanup never undoes a change just because it appeared during an approved teardown.
//! Folders with submodules are covered in `teardown_submodule_tests`.
use super::{teardown_harness::*, *};

#[test]
fn cleanup_keeps_what_teardown_left_in_a_clean_folder() {
    cases(
        "teardown_undo_tests::cleanup_keeps_what_teardown_left_in_a_clean_folder",
        &["auto-untracked", "manual-untracked", "auto-tracked"],
        case,
    );
}

#[test]
fn cleanup_keeps_a_folder_whose_changes_it_cannot_account_for() {
    cases(
        "teardown_undo_tests::cleanup_keeps_a_folder_whose_changes_it_cannot_account_for",
        &["user-file", "nested", "head-moved", "merge-in-progress"],
        case,
    );
}

/// A teardown command that fails stops cleanup with `agents.teardown_failed`: which command of
/// `[agent] teardown` (1-based) and its exit code, none when it was killed. The command's text
/// stays out; the user reads it in the file. The folder and branch stay.
#[test]
fn a_failing_teardown_names_its_command_and_keeps_the_folder() {
    cases(
        "teardown_undo_tests::a_failing_teardown_names_its_command_and_keeps_the_folder",
        &["fails-auto", "fails-killed", "fails-manual"],
        case,
    );
}

/// Keep a failed teardown's changes until the user saves them elsewhere and fixes the command.
#[test]
fn a_failed_teardown_keeps_its_changes_and_allows_cleanup_after_they_are_saved() {
    cases(
        "teardown_undo_tests::a_failed_teardown_keeps_its_changes_and_allows_cleanup_after_they_are_saved",
        &["failed-auto", "failed-manual", "failed-head-moved"],
        case,
    );
}

/// A hidden edit stays, even if teardown also writes a visible file.
#[test]
fn cleanup_never_undoes_an_edit_git_status_does_not_show() {
    cases(
        "teardown_undo_tests::cleanup_never_undoes_an_edit_git_status_does_not_show",
        &["assume-unchanged", "skip-worktree"],
        case,
    );
}

/// A sparse checkout is removable only when it contains no persistent changes.
#[test]
fn cleanup_preserves_edits_in_sparse_checkouts() {
    cases(
        "teardown_undo_tests::cleanup_preserves_edits_in_sparse_checkouts",
        &[
            "sparse",
            "sparse-materialized",
            "sparse-materialized-shown",
            "all-skip-worktree",
        ],
        case,
    );
}

/// Commits `keep/kept.txt` and `out/outside.txt` on the task's branch, then narrows the work folder
/// to a cone of `keep` with `pattern`, as a sparse-checkout project's work folders are.
fn narrow(wt: &Path, pattern: &[&str]) {
    for name in ["keep/kept.txt", "out/outside.txt"] {
        let file = wt.join(name);
        fs::create_dir_all(file.parent().expect("owned folder")).expect("owned folder");
        fs::write(file, "base\n").expect("owned file");
    }
    git(wt, &["add", "keep", "out"]);
    git(wt, &["commit", "-qm", "sparse layout"]);
    git(wt, &[&["sparse-checkout", "set"][..], pattern].concat());
    assert!(!wt.join("out").exists());
}

async fn case(mode: String) {
    let mode = mode.as_str();
    let (mut f, task, wt) = action_fixture().await;
    match mode {
        "sparse" => {
            narrow(&wt, &["--cone", "keep"]);
            let ran = approve_teardown(&f, &task, &wt, &["touch scratch && rm scratch"]).await;
            let closed = close(&f, &task, MergeKind::Squash).await;
            assert!(ran.exists(), "the teardown ran");
            assert_eq!(closed.cleanup_error, None, "{closed:?}");
            assert!(!wt.exists());
            assert!(!has_branch(&f).await);
            assert!(receipt("clean").is_empty());
        }
        "sparse-materialized" | "sparse-materialized-shown" => {
            set_cleanup(&mut f, false);
            narrow(&wt, &["--cone", "keep"]);
            if mode == "sparse-materialized" {
                // Git then keeps the entry skip-worktree, and status shows no edit to it.
                git(
                    &wt,
                    &[
                        "config",
                        "--worktree",
                        "sparse.expectFilesOutsideOfPatterns",
                        "true",
                    ],
                );
            }
            close(&f, &task, MergeKind::Merge).await;
            let ran = approve_teardown(&f, &task, &wt, &["printf x > teardown.log"]).await;
            fs::create_dir(wt.join("out")).expect("owned folder");
            fs::write(wt.join("out/outside.txt"), "the user's copy\n").expect("user file");
            let snapshot = f
                .svc
                .projects
                .teardown_snapshot(&f.project)
                .await
                .expect("approved teardown");
            f.svc
                .cleanup_closed_after_quiesce(&task.id, &snapshot)
                .await;
            assert!(ran.exists(), "the teardown still runs");
            let note = note_of(&f.svc.get(&task.id).await.expect("task"));
            assert_eq!(note["code"], "agents.worktree_dirty", "{note}");
            // Shown, the edit made the folder dirty before cleanup, so nothing was undone either.
            let files = if mode == "sparse-materialized" {
                serde_json::json!(["teardown.log"])
            } else {
                serde_json::json!(["out/outside.txt", "teardown.log"])
            };
            assert_eq!(note["detail"]["files"], files);
            assert_eq!(
                fs::read_to_string(wt.join("out/outside.txt")).expect("kept file"),
                "the user's copy\n"
            );
            assert!(wt.join("teardown.log").exists(), "nothing was undone");
            assert!(receipt("clean").is_empty());
            assert!(has_branch(&f).await);
        }
        "all-skip-worktree" => {
            narrow(&wt, &["--no-cone", "/nothing-matches"]);
            let ran = approve_teardown(&f, &task, &wt, &["printf x > teardown.log"]).await;
            let closed = close(&f, &task, MergeKind::Squash).await;
            assert!(ran.exists(), "the teardown ran");
            // The removal's refusal, not a failed `git restore`.
            let note = note_of(&closed);
            assert_eq!(note["code"], "agents.worktree_dirty", "{note}");
            assert_eq!(note["detail"]["files"], serde_json::json!(["teardown.log"]));
            assert!(receipt("clean").is_empty(), "nothing was undone");
            assert!(has_branch(&f).await);
        }
        "auto-untracked" | "auto-tracked" | "manual-untracked" => {
            let (command, name, expected) = match mode {
                "auto-tracked" => (
                    "printf edited > tracked && git add tracked",
                    "tracked",
                    "edited",
                ),
                _ => ("printf x > teardown.log", "teardown.log", "x"),
            };
            let ran = approve_teardown(&f, &task, &wt, &[command]).await;
            let note = if mode == "manual-untracked" {
                set_cleanup(&mut f, false);
                close(&f, &task, MergeKind::Merge).await;
                let result = f.svc.cleanup(offered(&f, &listed(&f).await)).await;
                let Err(Fail::Domain(error)) = &result else {
                    panic!("expected a retained folder: {result:?}");
                };
                serde_json::to_value(error).expect("cleanup error")
            } else {
                note_of(&close(&f, &task, MergeKind::Squash).await)
            };
            assert!(ran.exists(), "the teardown ran");
            assert_eq!(note["code"], "agents.worktree_dirty", "{note}");
            assert_eq!(note["detail"]["files"], serde_json::json!([name]));
            assert_eq!(
                fs::read_to_string(wt.join(name)).expect("kept file"),
                expected
            );
            if mode == "auto-tracked" {
                assert_eq!(
                    devbox_git::run::git(&wt, &["show", ":tracked"])
                        .await
                        .expect("index"),
                    expected
                );
            }
            assert!(has_branch(&f).await);
            assert_eq!(reservation(&f, &task).await, Resources::Owned);
            assert!(receipt("clean").is_empty() && receipt("remove").is_empty());
            assert!(listed(&f).await.worktrees.is_empty());
        }
        "user-file" => {
            // The user's own file was in the folder before cleanup started: nothing is undone.
            set_cleanup(&mut f, false);
            close(&f, &task, MergeKind::Merge).await;
            let ran = approve_teardown(&f, &task, &wt, &["printf x > teardown.log"]).await;
            fs::write(wt.join("notes.txt"), "the user's notes\n").expect("user file");
            let snapshot = f
                .svc
                .projects
                .teardown_snapshot(&f.project)
                .await
                .expect("approved teardown");
            f.svc
                .cleanup_closed_after_quiesce(&task.id, &snapshot)
                .await;
            assert!(ran.exists(), "the teardown still runs");
            let note = note_of(&f.svc.get(&task.id).await.expect("task"));
            assert_eq!(note["code"], "agents.worktree_dirty", "{note}");
            assert_eq!(
                note["detail"]["files"],
                serde_json::json!(["notes.txt", "teardown.log"])
            );
            assert_eq!(
                fs::read_to_string(wt.join("notes.txt")).expect("kept file"),
                "the user's notes\n"
            );
            assert!(wt.join("teardown.log").exists(), "nothing is undone");
            assert!(has_branch(&f).await);
            assert!(receipt("clean").is_empty());
        }
        "nested" => {
            // Preserve both a nested repository and the new file alongside it.
            let ran = approve_teardown(
                &f,
                &task,
                &wt,
                &["printf x > teardown.log && mkdir -p vendor/tool && git -C vendor/tool init -q && printf data > vendor/tool/data"],
            )
            .await;
            let closed = close(&f, &task, MergeKind::Squash).await;
            assert!(ran.exists(), "the teardown ran");
            let note = note_of(&closed);
            assert_eq!(note["code"], "agents.worktree_dirty", "{note}");
            assert_eq!(
                note["detail"]["files"],
                serde_json::json!(["teardown.log", "vendor/tool/"])
            );
            assert!(wt.join("teardown.log").exists());
            assert!(wt.join("vendor/tool/.git").is_dir());
            assert_eq!(
                fs::read_to_string(wt.join("vendor/tool/data")).expect("nested file"),
                "data"
            );
            assert!(has_branch(&f).await);
        }
        "merge-in-progress" => {
            // A clean folder with no teardown, holding a merge that was started and not finished.
            // Git would remove it without force, and the merge's state with it.
            let side = devbox_git::run::git(
                &wt,
                &["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "side"],
            )
            .await
            .expect("side commit");
            git(
                &wt,
                &["merge", "--no-commit", "--no-ff", "-s", "ours", side.trim()],
            );
            let closed = close(&f, &task, MergeKind::Squash).await;
            assert_eq!(note_of(&closed)["code"], "agents.operation_in_progress");
            assert!(wt.exists());
            assert!(devbox_git::run::resolve(&wt, "MERGE_HEAD").await.is_ok());
            assert!(receipt("remove").is_empty(), "Git's removal never ran");
            assert!(has_branch(&f).await);
            let options = listed(&f).await;
            assert!(
                options.worktrees.is_empty() && options.branches.is_empty(),
                "{options:?}"
            );
            // Once the merge is aborted, not finished, the folder is listed and cleaned up.
            git(&wt, &["merge", "--abort"]);
            let options = listed(&f).await;
            assert_eq!(options.worktrees, [wt.to_string_lossy().into_owned()]);
            assert_eq!(options.branches, ["agent/review"]);
            f.svc
                .cleanup(offered(&f, &options))
                .await
                .expect("cleanup after the abort");
            assert!(!wt.exists());
            assert!(!has_branch(&f).await);
            assert_eq!(f.svc.get(&task.id).await.expect("task").cleanup_error, None);
        }
        "head-moved" => {
            let ran =
                approve_teardown(&f, &task, &wt, &["git commit --allow-empty -qm teardown"]).await;
            let closed = close(&f, &task, MergeKind::Squash).await;
            assert!(ran.exists(), "the teardown ran");
            let note = note_of(&closed);
            assert_eq!(note["code"], "agents.state_changed", "{note}");
            let head = devbox_git::run::resolve(&wt, "HEAD")
                .await
                .expect("moved head");
            assert_eq!(note["detail"]["head"], serde_json::json!(head));
            assert_ne!(Some(head), closed.closed_head_oid);
            assert!(wt.exists());
            assert!(has_branch(&f).await);
            assert!(receipt("clean").is_empty(), "nothing was undone");
            assert_eq!(reservation(&f, &task).await, Resources::Owned);
        }
        "fails-auto" | "fails-killed" => {
            // The marker command is the first; the failing one is the second.
            let (command, note) = if mode == "fails-auto" {
                (
                    "printf x > teardown.log; exit 3",
                    r#"{"code":"agents.teardown_failed","detail":{"index":2,"exit_code":3}}"#,
                )
            } else {
                (
                    "kill -KILL $$",
                    r#"{"code":"agents.teardown_failed","detail":{"index":2,"exit_code":null}}"#,
                )
            };
            let ran = approve_teardown(&f, &task, &wt, &[command]).await;
            let closed = close(&f, &task, MergeKind::Squash).await;
            assert!(ran.exists(), "the first command ran");
            // Stored as the task's note, like every other code, so its notice can name it.
            assert_eq!(closed.cleanup_error.as_deref(), Some(note));
            assert!(!note.contains(command), "the command's text stays out");
            assert!(wt.exists());
            assert!(has_branch(&f).await);
            assert_eq!(reservation(&f, &task).await, Resources::Owned);
        }
        "fails-manual" => {
            set_cleanup(&mut f, false);
            close(&f, &task, MergeKind::Merge).await;
            approve_teardown(&f, &task, &wt, &["exit 3"]).await;
            let result = f
                .svc
                .cleanup(CleanupAgents {
                    project_id: f.project.clone(),
                    worktrees: vec![wt.to_string_lossy().into_owned()],
                    branches: vec!["agent/review".into()],
                })
                .await;
            let Err(Fail::Domain(error)) = &result else {
                panic!("a domain error: {result:?}");
            };
            assert_eq!(
                serde_json::to_value(error).expect("error JSON"),
                serde_json::json!({"code":"agents.teardown_failed","detail":{"index":2,"exit_code":3}})
            );
            assert!(wt.exists());
            assert!(has_branch(&f).await);
        }
        "assume-unchanged" | "skip-worktree" => {
            let flag = format!("--{mode}");
            git(&wt, &["update-index", &flag, "tracked"]);
            fs::write(wt.join("tracked"), "the user's edit\n").expect("user edit");
            let ran = approve_teardown(&f, &task, &wt, &["printf x > teardown.log"]).await;
            let closed = close(&f, &task, MergeKind::Squash).await;
            assert!(ran.exists(), "the teardown ran");
            let note = note_of(&closed);
            assert_eq!(note["code"], "agents.worktree_dirty", "{note}");
            assert_eq!(note["detail"]["files"], serde_json::json!(["teardown.log"]));
            assert_eq!(
                fs::read_to_string(wt.join("tracked")).expect("kept edit"),
                "the user's edit\n"
            );
            assert!(wt.join("teardown.log").exists(), "nothing was undone");
            assert!(receipt("clean").is_empty());
            assert!(has_branch(&f).await);
        }
        "failed-auto" | "failed-manual" => {
            let failing = "printf x > t.log; exit 3";
            let note = serde_json::json!({"code":"agents.teardown_failed","detail":{"index":2,"exit_code":3}});
            if mode == "failed-auto" {
                approve_teardown(&f, &task, &wt, &[failing]).await;
                let closed = close(&f, &task, MergeKind::Squash).await;
                assert_eq!(note_of(&closed), note);
            } else {
                set_cleanup(&mut f, false);
                close(&f, &task, MergeKind::Merge).await;
                approve_teardown(&f, &task, &wt, &[failing]).await;
                let result = f.svc.cleanup(offered(&f, &listed(&f).await)).await;
                let Err(Fail::Domain(error)) = &result else {
                    panic!("a domain error: {result:?}");
                };
                assert_eq!(serde_json::to_value(error).expect("error JSON"), note);
            }
            assert_eq!(fs::read(wt.join("t.log")).expect("preserved file"), b"x");
            assert!(receipt("clean").is_empty() && receipt("remove").is_empty());
            let options = listed(&f).await;
            assert!(options.worktrees.is_empty() && options.branches.is_empty());
            assert!(has_branch(&f).await);
            // The user saves the file outside the folder and fixes the command.
            let saved = f.root.path().join("saved.log");
            fs::rename(wt.join("t.log"), &saved).expect("save outside");
            let ran = approve_teardown(&f, &task, &wt, &[":"]).await;
            let options = listed(&f).await;
            assert_eq!(options.worktrees, [wt.to_string_lossy().into_owned()]);
            assert_eq!(options.branches, ["agent/review"]);
            fs::remove_file(&ran).expect("marker of the failed run");
            f.svc
                .cleanup(offered(&f, &options))
                .await
                .expect("cleanup with the fixed teardown");
            assert!(ran.exists(), "the fixed teardown ran");
            assert_eq!(fs::read(saved).expect("saved copy"), b"x");
            assert!(!wt.exists());
            assert!(!has_branch(&f).await);
            assert_eq!(f.svc.get(&task.id).await.expect("task").cleanup_error, None);
        }
        "failed-head-moved" => {
            approve_teardown(
                &f,
                &task,
                &wt,
                &["git commit --allow-empty -qm teardown && printf x > t.log; exit 3"],
            )
            .await;
            let closed = close(&f, &task, MergeKind::Squash).await;
            assert_eq!(note_of(&closed)["code"], "agents.teardown_failed");
            // A pin moved: nothing is undone, and the folder is no longer offered.
            assert!(wt.join("t.log").exists());
            assert!(receipt("clean").is_empty());
            assert!(listed(&f).await.worktrees.is_empty());
            assert!(has_branch(&f).await);
        }
        other => panic!("unknown mode {other}"),
    }
}
