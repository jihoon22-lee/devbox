use super::*;
use std::process::{Child, Stdio};

#[path = "inline_discard_tests.rs"]
mod inline_discard_tests;

#[path = "rebase_review_tests.rs"]
mod rebase_review_tests;

#[path = "pr_title_tests.rs"]
mod pr_title_tests;

#[path = "squash_message_tests.rs"]
mod squash_message_tests;

#[path = "teardown_preflight_tests.rs"]
mod teardown_preflight_tests;

#[test]
fn review_close_without_git_cleanup_stops_owned_terminal_and_scope() {
    cases(&["merge", "pr"]);
}

#[test]
fn review_close_stop_failure_prevents_merge_or_pr() {
    cases(&["merge-stop-fails", "pr-stop-fails"]);
}

#[test]
fn review_close_recovers_already_ended_owned_terminal_and_scope() {
    cases(&["merge-ended", "pr-ended"]);
}

#[test]
fn review_close_rechecks_confirmed_state_after_quiesce() {
    cases(&[
        "merge-late-head",
        "pr-late-head",
        "merge-late-dirty",
        "pr-late-dirty",
    ]);
}

async fn close_case(mode: &str) {
    if mode.starts_with("inline-discard") {
        inline_discard_tests::case(mode).await;
        return;
    }
    if mode.starts_with("teardown-") {
        teardown_preflight_tests::case(mode).await;
        return;
    }
    if mode.starts_with("squash-message-") {
        squash_message_tests::case(mode).await;
        return;
    }
    if mode.starts_with("pr-title-") {
        pr_title_tests::case(mode).await;
        return;
    }
    if mode.starts_with("rebase") {
        rebase_review_tests::case(mode).await;
        return;
    }
    let (mut fixture, task, wt) = action_fixture().await;
    let svc = Arc::get_mut(&mut fixture.svc).expect("owned service");
    svc.cleanup_after_close = false;
    svc.use_scope = true;
    fs::write(
        fixture.svc.paths.instance_config_dir.join("tmux.conf"),
        devbox_terminal::TMUX_CONF,
    )
    .expect("owned tmux configuration");
    fs::write(
        std::env::var_os("DEVBOX_CLOSE_TMUX_OWNER").expect("owner path"),
        fixture.svc.terminal.tmux().socket(),
    )
    .expect("owned socket receipt");
    let terminal = fixture
        .svc
        .terminal
        .create_internal(
            devbox_terminal::SessionKind::Agent,
            Some(fixture.project.clone()),
            wt.clone(),
            "Owned close fixture".into(),
            "cat".into(),
            &[],
        )
        .await
        .expect("owned agent terminal");
    let terminal_id = terminal.id.clone();
    fixture
        .svc
        .update(&task.id, move |task| {
            task.terminal_id = Some(terminal_id);
            true
        })
        .await
        .expect("attach owned terminal");
    if mode.ends_with("ended") {
        fixture
            .svc
            .terminal
            .close_internal(&terminal.id)
            .await
            .expect("owned session already ended");
    }
    let before_base = devbox_git::run::resolve(&fixture.repo, "main")
        .await
        .expect("before base");
    fs::write(
        std::env::var_os("DEVBOX_CLOSE_WORKTREE_RECEIPT").expect("worktree receipt"),
        wt.to_str().expect("owned worktree"),
    )
    .expect("owned worktree receipt");
    let remote = fixture.root.path().join("remote.git");
    git(
        &fixture.repo,
        &["init", "--bare", remote.to_str().expect("remote")],
    );
    git(
        &fixture.repo,
        &["remote", "add", "origin", remote.to_str().expect("remote")],
    );
    let confirmed = expect(&fixture, &task).await;
    let result = if mode.starts_with("merge") {
        fixture
            .svc
            .merge(MergeAgent {
                id: task.id.clone(),
                strategy: MergeKind::Squash,
                message: Some("owned squash".into()),
                expect: confirmed,
            })
            .await
    } else {
        fixture
            .svc
            .pr(PrAgent {
                id: task.id.clone(),
                title: None,
                body: None,
                expect: confirmed,
            })
            .await
    };
    if mode.ends_with("fails") || mode.contains("-late-") {
        assert!(
            result.is_err(),
            "failed owned scope stop must block closure: {result:?}"
        );
        let after = fixture.svc.get(&task.id).await.expect("task");
        assert_ne!(after.state, AgentState::Closed);
        if mode.contains("-late-") {
            assert_eq!(after.state, AgentState::Review);
            assert!(after.tool_exited, "quiesced task must record tool_exited");
        } else {
            assert!(
                !after.tool_exited,
                "failed stop must not claim the tool exited"
            );
        }
        assert_eq!(
            devbox_git::run::resolve(&fixture.repo, "main")
                .await
                .expect("base"),
            before_base,
            "quiesce failure may not first mutate the merge target"
        );
        assert!(
            devbox_git::branches(&remote)
                .await
                .expect("remote branches")
                .is_empty(),
            "quiesce failure may not first push"
        );
        assert!(
            !Path::new(&std::env::var_os("DEVBOX_CLOSE_GH_MARKER").expect("marker")).exists(),
            "quiesce failure may not first create a PR"
        );
        if mode.ends_with("head") {
            assert!(
                matches!(result, Err(Fail::Domain(AgentsError::StateChanged { .. }))),
                "late head must require renewed review"
            );
        } else if mode.ends_with("dirty") {
            assert!(
                matches!(result, Err(Fail::Domain(AgentsError::WorktreeDirty { .. }))),
                "late uncommitted content must be retained"
            );
        }
    } else {
        let closed = result.expect("successful close");
        assert_eq!(closed.state, AgentState::Closed);
        assert!(wt.exists(), "cleanup=false preserves owned worktree");
        assert!(
            devbox_git::branches(&fixture.repo)
                .await
                .expect("branches")
                .contains(&"agent/review".into())
        );
        assert_eq!(reservation(&fixture, &task).await, Resources::Owned);
        assert!(
            !fixture
                .svc
                .terminal
                .tmux()
                .list()
                .await
                .expect("sessions")
                .iter()
                .any(|item| item.name == terminal.id),
            "closed task may not keep its live agent terminal"
        );
        assert!(
            !fixture
                .svc
                .terminal
                .list(devbox_terminal::ListSessions {
                    project_id: Some(fixture.project.clone()),
                    after_id: None,
                })
                .await
                .expect("terminal records")
                .items
                .iter()
                .any(|item| item.id == terminal.id),
            "closed task releases its terminal record even with Git cleanup disabled"
        );
    }
    let stopped =
        fs::read_to_string(std::env::var_os("DEVBOX_CLOSE_SCOPE_MARKER").expect("scope marker"))
            .expect("scope stop invoked");
    assert_eq!(
        stopped.lines().collect::<Vec<_>>(),
        vec![format!(
            "devbox-{}-agent-{}.scope",
            fixture.svc.paths.instance.as_str(),
            task.id
        )],
        "close stops only its exact scope once"
    );
}

struct OwnedResources {
    scope: Child,
    tmux_owner: PathBuf,
}
impl Drop for OwnedResources {
    fn drop(&mut self) {
        let _ = self.scope.kill();
        let _ = self.scope.wait();
        if let Ok(socket) = fs::read_to_string(&self.tmux_owner) {
            assert!(socket.starts_with("devbox-test-resource-"));
            let _ = Command::new("tmux")
                .args(["-L", socket.trim(), "kill-server"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}
fn cases(modes: &[&str]) {
    const CHILD: &str = "DEVBOX_CLOSE_CASE";
    if let Ok(mode) = std::env::var(CHILD) {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(close_case(&mode));
        return;
    }
    let root = tempfile::tempdir().expect("owned executables");
    fs::write(
        root.path().join("systemctl"),
        r#"#!/bin/sh
case "$2" in
 stop) printf '%s\n' "$3" >> "$DEVBOX_CLOSE_SCOPE_MARKER"
   case "$DEVBOX_CLOSE_CASE" in squash-message-*|teardown-*) ;; *fails|*ended) exit 23;; esac
   kill -TERM "$DEVBOX_CLOSE_SCOPE_PID" || exit $?
   case "$DEVBOX_CLOSE_CASE" in
    *late-head) wt=$(cat "$DEVBOX_CLOSE_WORKTREE_RECEIPT")
      printf 'late committed edit\n' > "$wt/tracked"
      git -C "$wt" add tracked && git -C "$wt" commit -qm 'late fixture commit';;
    *late-base) wt=$(cat "$DEVBOX_CLOSE_WORKTREE_RECEIPT")
      git -C "$wt" update-ref refs/heads/main refs/heads/agent/review;;
    *late-dirty) wt=$(cat "$DEVBOX_CLOSE_WORKTREE_RECEIPT")
      printf 'late uncommitted edit\n' > "$wt/tracked";;
    *late-commit) wt=$(cat "$DEVBOX_CLOSE_WORKTREE_RECEIPT")
      git -C "$wt" commit -q --allow-empty -m late;;
    *late-submodules) wt=$(cat "$DEVBOX_CLOSE_WORKTREE_RECEIPT")
      mkdir "$(git -C "$wt" rev-parse --path-format=absolute --git-path modules)";;
   esac;;
 show) case "$DEVBOX_CLOSE_CASE" in *ended) printf 'not-found\n';; *) printf 'loaded\n';; esac;;
 *) exit 24;;
esac
"#,
    )
    .expect("owned systemctl wrapper");
    fs::write(
        root.path().join("gh"),
        r#"#!/bin/sh
case "$2" in
 list) exit 0;;
 create) : > "$DEVBOX_CLOSE_GH_MARKER"
   if [ -n "$DEVBOX_PR_TITLE_RECEIPT" ]; then
     python3 - "$@" <<'PYTITLE'
import os,sys,pathlib
args=sys.argv[1:]
pathlib.Path(os.environ['DEVBOX_PR_TITLE_RECEIPT']).write_text(args[args.index('--title')+1])
PYTITLE
   fi
   printf 'https://example.invalid/pr/1\n';;
 *) exit 25;;
esac
"#,
    )
    .expect("owned gh wrapper");
    for name in ["systemctl", "gh"] {
        fs::set_permissions(root.path().join(name), fs::Permissions::from_mode(0o700))
            .expect("wrapper mode");
    }
    let path = std::env::join_paths(std::iter::once(root.path().to_owned()).chain(
        std::env::split_paths(&std::env::var_os("PATH").expect("PATH")),
    ))
    .expect("owned PATH");
    if modes[0].starts_with("squash-message-") {
        let git = root.path().join("git");
        fs::write(&git, r#"#!/usr/bin/env python3
import os,sys,pathlib
args=sys.argv[1:]
if 'commit' in args and '-m' in args:
    pathlib.Path(os.environ['DEVBOX_SQUASH_RECEIPT']).write_bytes(args[args.index('-m')+1].encode('utf-8'))
os.execv('/usr/bin/git',['git',*args])
"#).expect("owned transparent git argv receipt");
        fs::set_permissions(git, fs::Permissions::from_mode(0o700)).expect("wrapper mode");
    }
    if modes[0].starts_with("teardown-") {
        let bash = root.path().join("bash");
        fs::write(
            &bash,
            r#"#!/usr/bin/env python3
import os,sys,pathlib,json
args=sys.argv[1:]
if args and args[0]=='-lc':
    p=pathlib.Path(os.environ['DEVBOX_TEARDOWN_RECEIPT'])
    values=json.loads(p.read_text()) if p.exists() else []
    values.append(args[1]);p.write_text(json.dumps(values))
os.execv('/bin/bash',['bash','--noprofile','--norc',*args])
"#,
        )
        .expect("owned transparent bash argv receipt");
        fs::set_permissions(bash, fs::Permissions::from_mode(0o700)).expect("wrapper mode");
    }
    let test = if modes[0].starts_with("inline-discard") {
        if modes[0].contains("-late-") {
            "inline_discard_tests::inline_discard_rechecks_head_and_optional_base_after_quiesce"
        } else {
            "inline_discard_tests::inline_discard_freezes_confirmed_review_after_quiesce"
        }
    } else if modes[0].starts_with("teardown-") {
        if modes[0].starts_with("teardown-cleanup-") && modes[0].ends_with("fails")
            || modes[0].starts_with("teardown-runner-")
        {
            "teardown_preflight_tests::teardown_lists_preflight_runner_and_entire_cleanup_selection"
        } else if modes[0].ends_with("fails") {
            "teardown_preflight_tests::teardown_lists_reject_before_discard_merge_or_pr_side_effects"
        } else if modes[0].ends_with("scratch") {
            "teardown_preflight_tests::discard_drops_what_its_own_teardown_wrote"
        } else if modes[0].ends_with("late-dirty") {
            "teardown_preflight_tests::discard_still_refuses_a_change_before_its_teardown_and_a_moved_head"
        } else {
            "teardown_preflight_tests::teardown_bounds_preserve_snapshot_bytes_and_unused_paths"
        }
    } else if modes[0].starts_with("squash-message-") {
        if modes[0].ends_with("fails") {
            "squash_message_tests::squash_messages_reject_before_quiesce_or_git_mutation"
        } else {
            "squash_message_tests::squash_messages_accept_boundary_default_and_raw_multiline_bytes"
        }
    } else if modes[0].starts_with("pr-title-") {
        if modes[0].ends_with("fails") {
            "pr_title_tests::pr_titles_reject_before_quiesce_or_push"
        } else {
            "pr_title_tests::pr_titles_accept_unicode_boundary_and_default_without_changing_input"
        }
    } else if modes[0].starts_with("rebase") {
        if modes[0].ends_with("fails") {
            "rebase_review_tests::rebase_stop_failure_blocks_git_mutation"
        } else if modes[0] == "rebase-existing-dirty" {
            "rebase_review_tests::rebase_rejects_existing_dirty_without_quiescing"
        } else if modes[0].contains("-late-") {
            "rebase_review_tests::rebase_revalidates_committed_head_and_dirty_content_after_stop"
        } else {
            "rebase_review_tests::rebase_stops_owned_scope_and_retains_review_for_success_and_conflict"
        }
    } else if modes[0].ends_with("ended") {
        "review_close_recovers_already_ended_owned_terminal_and_scope"
    } else if modes[0].contains("-late-") {
        "review_close_rechecks_confirmed_state_after_quiesce"
    } else if modes[0].ends_with("fails") {
        "review_close_stop_failure_prevents_merge_or_pr"
    } else {
        "review_close_without_git_cleanup_stops_owned_terminal_and_scope"
    };
    let mut failures = vec![];
    for mode in modes {
        let ready = root.path().join(format!("ready-{mode}"));
        let scope = Command::new("bash")
            .args([
                "-c",
                "trap '' HUP\nprintf ready > \"$1\"\nexec sleep 600",
                "--",
            ])
            .arg(&ready)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("owned SIGHUP-ignoring process");
        let pid = scope.id();
        let mut owner = OwnedResources {
            scope,
            tmux_owner: root.path().join(format!("tmux-{mode}")),
        };
        let started = std::time::Instant::now();
        while !ready.exists() {
            assert!(
                started.elapsed() < std::time::Duration::from_secs(2),
                "scope readiness"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if mode.ends_with("ended") {
            owner.scope.kill().expect("owned scope already ended");
            owner.scope.wait().expect("reap already ended owned scope");
        }
        let marker = root.path().join(format!("scope-{mode}"));
        let output = Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "--exact",
                &format!(
                    "service::resource_tests::action_review_tests::close_review_tests::{test}"
                ),
                "--nocapture",
            ])
            .env(CHILD, mode)
            .env(
                "DEVBOX_TEARDOWN_RECEIPT",
                root.path().join(format!("teardown-{mode}")),
            )
            .env(
                "DEVBOX_SQUASH_RECEIPT",
                root.path().join(format!("squash-{mode}")),
            )
            .env(
                "DEVBOX_PR_TITLE_RECEIPT",
                root.path().join(format!("title-{mode}")),
            )
            .env("PATH", &path)
            .env("DEVBOX_CLOSE_SCOPE_PID", pid.to_string())
            .env("DEVBOX_CLOSE_SCOPE_MARKER", marker)
            .env("DEVBOX_CLOSE_TMUX_OWNER", &owner.tmux_owner)
            .env(
                "DEVBOX_CLOSE_WORKTREE_RECEIPT",
                root.path().join(format!("worktree-{mode}")),
            )
            .env(
                "DEVBOX_CLOSE_GH_MARKER",
                root.path().join(format!("gh-{mode}")),
            )
            .output()
            .expect("owned child");
        if !output.status.success() {
            failures.push(format!(
                "{mode}: {}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ));
        } else if mode == &"teardown-cleanup-branch-unused" {
            assert!(
                owner.scope.try_wait().expect("scope state").is_none(),
                "branch-only cleanup must preserve unselected runtime"
            );
        } else if (mode.starts_with("pr-title-")
            || mode.starts_with("squash-message-")
            || mode.starts_with("teardown-"))
            && mode.ends_with("fails")
        {
            assert!(
                owner.scope.try_wait().expect("scope state").is_none(),
                "rejected title must leave owned process alive"
            );
        } else if mode == &"rebase-existing-dirty" {
            assert!(
                owner.scope.try_wait().expect("scope state").is_none(),
                "a refused dirty rebase must leave owned process alive"
            );
        } else if !mode.ends_with("fails") {
            assert!(
                owner.scope.try_wait().expect("scope state").is_some(),
                "successful close must stop its SIGHUP-ignoring process"
            );
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
