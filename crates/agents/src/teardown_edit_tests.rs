//! Work saved by an unrelated editor while a closed task's teardown is running.
use super::{teardown_harness::*, *};
use crate::state::CloseHow;
use std::time::{Duration, Instant};

#[test]
fn cleanup_preserves_external_saves_during_teardown() {
    cases(
        "teardown_edit_tests::cleanup_preserves_external_saves_during_teardown",
        &[
            "merge-success",
            "merge-failure",
            "pr-success",
            "pr-failure",
            "manual-success",
            "manual-failure",
        ],
        case,
    );
}

async fn case(mode: String) {
    let (route, outcome) = mode.split_once('-').expect("test mode");
    let (mut f, task, wt) = action_fixture().await;
    let remote = f.root.path().join("origin.git");
    if route == "pr" {
        let origin = remote.to_str().expect("owned remote");
        git(&f.repo, &["init", "--bare", origin]);
        git(&f.repo, &["remote", "add", "origin", origin]);
    }
    let exit = if outcome == "failure" { 3 } else { 0 };
    // Both signals live outside the folder. The command itself writes nothing inside it.
    let command = format!(
        r#": > "$HOME/ready"; until test -f "$HOME/saved"; do sleep 0.01; done; exit {exit}"#
    );
    approve_teardown(&f, &task, &wt, &[&command]).await;
    if route == "manual" {
        set_cleanup(&mut f, false);
        close(&f, &task, MergeKind::Merge).await;
    }
    assert!(devbox_git::status(&wt).await.expect("status").clean);
    let home = PathBuf::from(std::env::var_os("HOME").expect("owned home"));
    let folder = wt.clone();
    let editor = std::thread::spawn(move || {
        let start = Instant::now();
        while !home.join("ready").exists() {
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "teardown never ran"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        fs::write(folder.join("tracked"), "external edit\n").expect("save tracked");
        fs::write(folder.join("new.txt"), "external new file\n").expect("save new file");
        fs::write(home.join("saved"), "").expect("signal saved");
    });
    let manual = match route {
        "manual" => Some(f.svc.cleanup(offered(&f, &listed(&f).await)).await),
        "merge" => {
            close(&f, &task, MergeKind::Merge).await;
            None
        }
        "pr" => {
            f.svc
                .pr(PrAgent {
                    id: task.id.clone(),
                    title: None,
                    body: None,
                    expect: expect(&f, &task).await,
                    stop_running: false,
                    confirmed: None,
                })
                .await
                .expect("owned PR");
            None
        }
        _ => unreachable!(),
    };
    editor.join().expect("both edits saved");
    let closed = f.svc.get(&task.id).await.expect("stored task");
    assert_eq!(closed.state, AgentState::Closed);
    if route == "pr" {
        assert_eq!(closed.closed_how, Some(CloseHow::PullRequest));
        assert_eq!(
            closed.pr_url.as_deref(),
            Some("https://example.invalid/pr/1")
        );
        let pushed = devbox_git::run::resolve(&remote, "refs/heads/agent/review")
            .await
            .expect("local PR head");
        assert_eq!(closed.closed_head_oid, Some(pushed));
    } else {
        assert_eq!(closed.closed_how, Some(CloseHow::Merged));
        let merged = devbox_git::run::resolve(&f.repo, "main")
            .await
            .expect("merge");
        assert_eq!(closed.closed_merge_oid, Some(merged));
        assert_eq!(
            fs::read_to_string(f.repo.join("tracked")).expect("base"),
            "agent\n"
        );
    }
    let saved = [
        fs::read_to_string(wt.join("tracked")).ok().as_deref() == Some("external edit\n"),
        fs::read_to_string(wt.join("new.txt")).ok().as_deref() == Some("external new file\n"),
    ];
    assert_eq!(saved, [true, true], "{mode}: tracked and untracked saves");
    assert!(wt.is_dir() && has_branch(&f).await);
    assert_eq!(reservation(&f, &task).await, Resources::Owned);
    assert!(receipt("clean").is_empty() && receipt("remove").is_empty());
    let note = match manual {
        Some(Err(Fail::Domain(error))) => serde_json::to_value(error).expect("cleanup refusal"),
        Some(other) => panic!("expected cleanup refusal: {other:?}"),
        None => note_of(&closed),
    };
    if exit == 0 {
        assert_eq!(note["code"], "agents.worktree_dirty");
    } else {
        assert_eq!(
            note,
            serde_json::json!({"code":"agents.teardown_failed","detail":{"index":2,"exit_code":3}})
        );
    }
}

#[test]
fn cleanup_checks_ignored_files_without_reading_them_and_keeps_uncertain_folders() {
    cases(
        "teardown_edit_tests::cleanup_checks_ignored_files_without_reading_them_and_keeps_uncertain_folders",
        &[
            "new",
            "replaced",
            "unchanged",
            "unknown-before",
            "unknown-after",
            "unknown-failure",
        ],
        |mode| async move {
            let (f, task, wt) = action_fixture().await;
            fs::write(wt.join(".gitignore"), "ignored.log\n").expect("ignore file");
            git(&wt, &["add", ".gitignore"]);
            git(&wt, &["commit", "-qm", "ignore"]);
            let ignored = wt.join("ignored.log");
            let command = match mode.as_str() {
                "new" => "printf saved > ignored.log",
                "replaced" | "unchanged" => {
                    fs::write(&ignored, "prior").expect("original");
                    if mode == "replaced" {
                        "printf saved > tmp && mv tmp ignored.log"
                    } else {
                        ":"
                    }
                }
                "unknown-before" | "unknown-failure" => {
                    nix::unistd::mkfifo(&ignored, nix::sys::stat::Mode::S_IRUSR)
                        .expect("owned FIFO");
                    if mode == "unknown-failure" {
                        "exit 3"
                    } else {
                        ":"
                    }
                }
                "unknown-after" => "mkfifo ignored.log",
                _ => unreachable!(),
            };
            let ran = approve_teardown(&f, &task, &wt, &[command]).await;
            let _watch = crate::discard_snapshot::probe::watch(&wt, |_| {
                panic!("cleanup must only compare metadata");
            });
            let closed = close(&f, &task, MergeKind::Squash).await;
            assert!(ran.exists());
            if mode == "unchanged" {
                assert_eq!(closed.cleanup_error, None);
                assert!(!wt.exists() && !has_branch(&f).await);
                assert_eq!(receipt("remove"), ["kept"]);
                return;
            }
            assert!(ignored.exists() && has_branch(&f).await, "{mode}");
            assert!(receipt("remove").is_empty() && receipt("clean").is_empty());
            if mode == "new" || mode == "replaced" {
                assert_eq!(fs::read_to_string(ignored).expect("saved"), "saved");
            }
            let note = note_of(&closed);
            if mode == "unknown-failure" {
                assert_eq!(note["code"], "agents.teardown_failed");
                assert_eq!(note["detail"]["exit_code"], 3);
            } else {
                assert_eq!(note["code"], "agents.worktree_dirty");
                assert_eq!(note["detail"]["files"], serde_json::json!([]));
            }
        },
    );
}
