use super::*;
use crate::{AgentMode, AgentsError, StartAgentTask, StartTarget, TrustAnswer};
use devbox_core::{HubMessage, HubReceiver};
use devbox_harness::adapter::FolderSettings;
use devbox_protocol::Fail;

#[tokio::test]
async fn a_stale_target_cannot_hold_or_charge_a_seat() {
    let f = fixture().await;
    let (_, checked) = f
        .svc
        .db
        .read(|tx| seats::target(tx, "p", "t1"))
        .await
        .expect("read")
        .expect("target");
    assert_eq!(f.svc.recheck(&checked).await, None);
    let (refusal, expired) = f
        .write("p", move |tx, chat, _| {
            // The target ID survives a change to the confirmed folder identity.
            tx.execute(
                "UPDATE agents_delegation SET body=json_set(body,'$.pairs[0].seen.folderId','changed')
                 WHERE parent='p'",
                [],
            )?;
            Ok((
                seats::hold(tx, chat, &caller("p", 1), &checked)?.err(),
                seats::hold(tx, chat, &caller("p", 7), &checked)?.err(),
            ))
        })
        .await;
    assert_eq!(
        (refusal, counts(&f.svc, "p").await),
        (Some(No::Confirm(Recheck::Settings)), (0, 0, 0, 0))
    );
    assert_eq!(expired, Some(No::Confirm(Recheck::Settings)));
}

#[tokio::test]
async fn round_three_a_rename_during_setup_blocks_an_editing_child() {
    use crate::{GetFolderWorkers, chat::actor::idle_tests::host_with_pid};
    let f = Fixture::new();
    let svc = &f.svc;
    svc.chats.connect(svc);
    let _prepare = svc.gate.stop(Fault::ChildPrepare);
    let original = svc.paths.home.join("original");
    let moved = svc.paths.home.join("moved");
    let other = svc.paths.home.join("other");
    fs::create_dir(&original).expect("setup folder");
    fs::create_dir(&other).expect("unrelated folder");
    f.chat("setup", AgentState::Preparing).await;
    let path = original.display().to_string();
    f.write("setup", move |_, chat, task| {
        task.workdir = path.clone();
        task.profile = "synth".into();
        chat.record.folder = path;
        chat.record.tool = "synthetic".into();
        chat.record.process = ChatProcess::Starting;
        chat.record.prepare = vec!["setup".into()];
        Ok(())
    })
    .await;
    let workers = |path: &Path| {
        svc.folder_workers(GetFolderWorkers {
            path: path.display().to_string(),
            id: None,
        })
    };
    assert!(workers(&other).await.expect("pre-launch").is_empty());
    let mut process = tokio::process::Command::new("python3")
        .args([
            "-c",
            "import time; time.sleep(180)",
            "--instance",
            svc.paths.instance.as_str(),
            "agent-host",
            "--task",
            "setup",
            "--generation",
            "1",
        ])
        .current_dir(&original)
        .kill_on_drop(true)
        .spawn()
        .expect("setup host");
    f.write("setup", |_, chat, _| {
        chat.record.open = Some(Default::default());
        Ok(())
    })
    .await;
    let uncertain = workers(&other).await.expect("waiting for Hello");
    assert!(uncertain.iter().any(|worker| worker.id == "setup"));
    let target = devbox_harness::client::HostTarget {
        task: "setup".into(),
        generation: 1,
        socket: svc.paths.agent_socket("setup", 1),
    };
    let _host = host_with_pid(&target, true, process.id().expect("pid"));
    let setup = svc.get("setup").await.expect("task");
    let _held = svc.hold_chat(&setup, false, None).await.expect("attached");
    let row = f.row("setup").await;
    assert!(!row.record.started && row.record.tool_process.is_none());
    assert!(workers(&other).await.expect("disjoint").is_empty());
    fs::rename(&original, &moved).expect("rename");
    fs::create_dir(&original).expect("replacement");
    parent(&f, "p", folder(&f, &moved, "acceptEdits").await).await;
    let found = workers(&moved).await.expect("workers");
    let result = start(svc, "p", 1).await;
    process.kill().await.expect("end setup");
    assert!(
        found.iter().any(|worker| worker.id == "setup"),
        "{result:?}"
    );
    assert!(matches!(result, Err(No::Shared(who)) if who.id == "setup"));
    assert_eq!(counts(svc, "p").await, (0, 0, 1, 0));
}

#[tokio::test]
async fn a_second_windows_explicit_answer_wins() {
    let f = Fixture::new();
    f.svc.chats.connect(&f.svc);
    let dir = f.svc.paths.home.join("target");
    write(&dir, ".claude/settings.json", "{}");
    let target = choice(&dir, "claude", "default");
    let Err((_, Fail::Domain(AgentsError::FolderTrust { digest, .. }))) =
        f.svc.look(&target, None).await
    else {
        panic!("trust question")
    };
    for (request_id, answer, wanted) in [
        ("first", TrustChoice::Use, FolderSettings::Use),
        ("second", TrustChoice::Without, FolderSettings::Without),
    ] {
        let task = f
            .svc
            .start(StartAgentTask {
                handover: false,
                confirm_folder_settings: false,
                request_id: request_id.into(),
                target: StartTarget::Directory {
                    path: dir.display().to_string(),
                    project_id: None,
                },
                title: None,
                profile: target.profile.clone(),
                prompt: "test".into(),
                mode: AgentMode::Chat,
                settings: Some(target.settings.clone()),
                delegation: None,
                trust: Some(TrustAnswer {
                    digest: digest.clone(),
                    answer,
                }),
            })
            .await
            .expect("start");
        failed(&f, &task.id).await;
        assert_eq!(
            f.row(&task.id)
                .await
                .record
                .trust
                .expect("opening")
                .settings,
            wanted
        );
    }
}

async fn check_base_branch(delegated: bool) {
    use crate::delegation::pairs_tests::{commit, git};
    let f = Fixture::new();
    let repo = f.svc.paths.home.join("project");
    fs::create_dir(&repo).expect("repo");
    let target = project(&f.svc, &repo).await;
    write(&repo, "readme", "tag");
    commit(&repo);
    git(&repo, &["tag", "base"]);
    let id = if delegated {
        parent(&f, "p", confirm(&f.svc, target, TrustChoice::Use).await).await;
        start(&f.svc, "p", 1).await.expect("child").task
    } else {
        f.svc.chats.connect(&f.svc);
        let crate::delegation::PairPlace::Project {
            project_id,
            base_branch,
        } = target.place
        else {
            panic!("project")
        };
        f.svc
            .start(StartAgentTask {
                request_id: "ordinary".into(),
                target: StartTarget::Worktree {
                    project_id,
                    base_branch: Some(base_branch),
                    branch: None,
                },
                profile: target.profile,
                settings: Some(target.settings),
                title: None,
                prompt: "test".into(),
                mode: AgentMode::Chat,
                trust: None,
                delegation: None,
                handover: false,
                confirm_folder_settings: false,
            })
            .await
            .expect("start")
            .id
    };
    failed(&f, &id).await; // The fixture has no host.
    let task = f.svc.get(&id).await.expect("task");
    assert_eq!(task.base_branch.as_deref(), Some("base"));
    assert_eq!(
        fs::read_to_string(Path::new(&task.workdir).join("readme")).expect("checkout"),
        "hello"
    );
}

#[tokio::test]
async fn delegated_start_uses_the_branch_over_a_tag() {
    check_base_branch(true).await;
}

#[tokio::test]
async fn ordinary_start_uses_the_branch_over_a_tag() {
    check_base_branch(false).await;
}

#[tokio::test]
async fn a_replaced_checkout_cannot_receive_a_delegated_instruction() {
    let f = Fixture::new();
    let svc = &f.svc;
    let repo = svc.paths.home.join("repo");
    fs::create_dir(&repo).expect("repo");
    let choice = project(svc, &repo).await;
    parent(&f, "p", confirm(svc, choice, TrustChoice::Use).await).await;
    let child = start(svc, "p", 1).await.expect("bound");
    failed(&f, &child.task).await; // No real host in this fixture.
    let task = svc.get(&child.task).await.expect("task");
    svc.db
        .write(|tx| tx.execute("UPDATE agents_instructions SET state='queued'", []))
        .await
        .expect("waiting for delivery");
    assert!(svc.inspect_queued(child.task.clone()).await.is_ok());
    fs::rename(&task.workdir, svc.paths.home.join("old")).expect("move");
    fs::create_dir(&task.workdir).expect("replacement");
    assert!(svc.inspect_queued(child.task).await.is_err());
}

#[tokio::test]
async fn a_replaced_project_gets_no_git_writes() {
    let f = Fixture::new();
    let home = &f.svc.paths.home;
    let repo = home.join("project");
    let other = home.join("other");
    fs::create_dir(&repo).expect("original");
    fs::create_dir(&other).expect("replacement");
    let target = project(&f.svc, &repo).await;
    project(&f.svc, &other).await;
    parent(&f, "p", confirm(&f.svc, target, TrustChoice::Use).await).await;
    let prepare = f.svc.gate.stop(Fault::ChildPrepare);
    let child = start(&f.svc, "p", 1).await.expect("bound");
    prepare.reached().await;
    let task = f.svc.get(&child.task).await.expect("child");
    fs::rename(&repo, home.join("old")).expect("move");
    fs::rename(&other, &repo).expect("replace");
    prepare.release();
    let text = failed(&f, &task.id).await;
    assert!(
        !Path::new(&task.workdir).exists(),
        "replacement got a worktree"
    );
    assert!(
        !repo
            .join(".git/refs/heads")
            .join(task.branch.expect("branch"))
            .exists()
    );
    assert!(!repo.join(".git/worktrees").exists());
    assert_eq!(
        text,
        "맡긴 폴더가 확인한 때와 다릅니다. 시작하지 않았습니다."
    );
    assert_eq!(counts(&f.svc, "p").await, (1, 0, 0, 1));
}

#[tokio::test]
async fn nice_cannot_hide_a_retargetable_launcher() {
    let mut f = Fixture::new();
    let bin = f.svc.paths.home.join("bin");
    fs::create_dir(&bin).expect("bin");
    devbox_test_support::write_executable(&bin.join("one"), "#!/bin/sh\nexit 1\n");
    let tool = bin.join("claude");
    symlink("one", &tool).expect("link");
    let mut profile = crate::profile::resolve(&[], "claude").expect("profile");
    profile.command = format!("/usr/bin/nice -n 5 {}", tool.display());
    Arc::get_mut(&mut f.svc)
        .expect("service")
        .profiles
        .push(profile);
    let mut target = choice(&bin, "claude", "default");
    target.step = Some(crate::delegation::Rights::All);
    let result = f
        .svc
        .prepare_targets(
            &[target],
            None,
            crate::delegation::Rights::All,
            None,
            None,
            None,
        )
        .await;
    let Err(Fail::Domain(AgentsError::PairInvalid { why, .. })) = result else {
        panic!("cannot confirm only nice: {result:?}");
    };
    assert_eq!(why, crate::delegation::settings::PairProblem::Launcher);
}

#[tokio::test]
async fn a_retargeted_launcher_never_reaches_the_host() {
    let mut f = Fixture::new();
    let bin = f.svc.paths.home.join("bin");
    fs::create_dir(&bin).expect("bin");
    for name in ["one", "two"] {
        devbox_test_support::write_executable(&bin.join(name), "#!/bin/sh\nexit 1\n");
    }
    let tool = bin.join("claude");
    symlink("one", &tool).expect("first");
    let mut profile = crate::profile::resolve(&[], "claude").expect("profile");
    profile.command = tool.display().to_string();
    Arc::get_mut(&mut f.svc)
        .expect("service")
        .profiles
        .push(profile);
    parent(
        &f,
        "p",
        folder(&f, &f.svc.paths.home.join("target"), "default").await,
    )
    .await;
    let held = f.svc.gate.stop(Fault::SeatHeld);
    let (result, ()) = tokio::join!(start(&f.svc, "p", 1), async {
        held.reached().await;
        fs::remove_file(&tool).expect("unlink");
        symlink("two", &tool).expect("second");
        held.release();
    });
    let task = result.expect("bound").task;
    assert_eq!(
        failed(&f, &task).await,
        "맡긴 도구가 확인한 때와 다릅니다. 시작하지 않았습니다."
    );
    assert_eq!(counts(&f.svc, "p").await, (1, 0, 0, 1));
}

async fn change(changes: &mut HubReceiver) -> (String, u64) {
    let Some(HubMessage::Event { rev, payload }) =
        tokio::time::timeout(Duration::from_secs(2), changes.recv())
            .await
            .expect("missing change")
    else {
        panic!("event")
    };
    let change: crate::AgentsChanged = serde_json::from_str(&payload).expect("changed");
    (change.id, rev)
}

#[tokio::test]
async fn binding_announces_both_tasks_at_the_same_revision() {
    let f = fixture().await;
    let before = f.row("p").await;
    let mut changes = f.svc.hub.subscribe("agents.changed");
    let _prepare = f.svc.gate.stop(Fault::ChildPrepare);
    let child = start(&f.svc, "p", 1).await.expect("bound");
    let (id, held) = change(&mut changes).await;
    assert_eq!(id, "p");
    let (a, rev) = change(&mut changes).await;
    let (b, other) = change(&mut changes).await;
    assert!(rev > held);
    assert_eq!(rev, other);
    assert!((a == "p" && b == child.task) || (b == "p" && a == child.task));
    assert_eq!(f.row("p").await, before);
}

#[tokio::test]
async fn returning_a_seat_after_a_generation_change_announces_the_live_parent() {
    let f = fixture().await;
    let before = f.row("p").await;
    let held = f.svc.gate.stop(Fault::SeatHeld);
    let (result, mut changes) = tokio::join!(start(&f.svc, "p", 1), async {
        held.reached().await;
        f.write("p", |_, chat, _| {
            chat.generation += 1;
            Ok(())
        })
        .await;
        let changes = f.svc.hub.subscribe("agents.changed");
        held.release();
        changes
    });
    assert_eq!(result, Err(No::NoTurn));
    assert_eq!(counts(&f.svc, "p").await, (0, 0, 1, 0));
    assert_eq!(change(&mut changes).await, ("p".into(), f.svc.db.rev()));
    assert_eq!(f.row("p").await.record.head, before.record.head);
}

#[tokio::test]
async fn a_refused_chat_leaves_no_cli_creation_marker() {
    let f = Fixture::new();
    let target = folder(&f, &f.svc.paths.home.join("p"), "acceptEdits").await;
    parent(&f, "p", target).await;
    assert!(matches!(start(&f.svc, "p", 1).await, Err(No::Shared(_))));
    assert!(f.svc.created.lock().expect("created").is_empty());
}

#[tokio::test]
async fn a_manual_reconnect_checks_the_checkout_until_setup_succeeds() {
    let mut f = Fixture::new();
    let home = f.svc.paths.home.clone();
    let host = home.join("fake-host");
    devbox_test_support::write_executable(&host, "#!/bin/sh\ntouch host-started\nexit 1\n");
    Arc::get_mut(&mut f.svc).expect("owned").devbox_bin = host.display().to_string();
    let repo = home.join("repo");
    fs::create_dir(&repo).expect("repo");
    let mut target = choice(&repo, "synth", "narrow");
    target.place = project(&f.svc, &repo).await.place;
    parent(&f, "p", confirm(&f.svc, target, TrustChoice::Use).await).await;
    let id = start(&f.svc, "p", 1).await.expect("bound").task;
    failed(&f, &id).await;
    let work = std::path::PathBuf::from(f.svc.get(&id).await.expect("child").workdir);
    assert!(work.join("host-started").exists());
    f.write(&id, |_, chat, _| {
        chat.record.failure = Some(ChatFailure::Prepare { code: 1 });
        chat.record.prepare = vec!["./setup.sh".into()];
        Ok(())
    })
    .await;
    fs::rename(&work, home.join("original")).expect("move");
    fs::create_dir(&work).expect("replacement");
    let reconnect = async |generation| {
        f.svc
            .reopen(crate::ReopenChat {
                id: id.clone(),
                generation,
                stop_running: false,
                confirmed: None,
                trust: None,
                ask_again: false,
            })
            .await
            .expect("manual reconnect");
        failed(&f, &id).await
    };
    let text = reconnect(1).await;
    assert!(
        !work.join("host-started").exists(),
        "replacement reached the host"
    );
    assert!(text.contains("폴더"), "{text}");
    f.svc
        .chat_write(&id, 2, |_, chat, _| {
            chat.record.prepare.clear();
            Ok(())
        })
        .await
        .expect("setup completed");
    reconnect(2).await;
    assert!(
        work.join("host-started").exists(),
        "normal direct reopening after setup"
    );
}
