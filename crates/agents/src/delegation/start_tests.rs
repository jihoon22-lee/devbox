use super::*;
use crate::{AgentMode, AgentsError, StartAgentTask, StartTarget, TrustAnswer};
use devbox_core::{HubMessage, HubReceiver};
use devbox_harness::adapter::FolderSettings;
use devbox_protocol::Fail;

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
