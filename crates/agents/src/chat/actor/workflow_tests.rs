use super::{
    Actor,
    idle_tests::{Host, conversation, scripted},
};
use crate::{
    TaskLocation,
    chat::{
        apply_fixture::{completed, event, said, started},
        model::{InstructionState, UsedTrust},
        restore::Scopes,
        store as chats,
        test_fixture::Fixture,
        workflow::{WorkStatus, WorkTarget},
    },
    service::Result,
};
use devbox_harness::{
    adapter::{Event, FolderSettings},
    settings_hash::FolderId,
};
use std::{path::Path, process::Command};
use tokio::time::{Duration, timeout};

fn git(path: &Path, args: &[&str]) {
    let output = Command::new("git")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").expect("path"))
        .env("HOME", path)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "gc.auto=0",
        ])
        .current_dir(path)
        .args(args)
        .output()
        .expect("owned repository");
    assert!(output.status.success(), "{args:?}");
}

async fn live() -> (Fixture, Actor, Host) {
    let f = Fixture::new();
    let (mut actor, sender, _) = conversation(&f, |_| {}).await;
    let host = scripted(&f, "a", true, true).await;
    let work = f.svc.paths.home.join("owned");
    std::fs::create_dir(&work).expect("fixture");
    git(&work, &["init", "--template=", "-b", "main"]);
    git(&work, &["commit", "--allow-empty", "-m", "initial"]);
    f.write("a", move |tx, chat, task| {
        let path = work.display().to_string();
        tx.execute(
            "INSERT INTO projects_projects(id,name,path,added_ms) VALUES('p','Owned',?1,1)",
            [&path],
        )?;
        task.location = TaskLocation::Project;
        task.branch = None;
        task.worktree_path = None;
        task.workdir = path.clone();
        chat.record.folder = path;
        chat.record.folder_identity = Some(FolderId::of(&work).expect("identity").to_string());
        let open = chat.record.open.as_mut().expect("open");
        open.folder = work;
        open.trust = FolderSettings::NotAsked;
        chat.record.trust = Some(UsedTrust {
            settings: FolderSettings::NotAsked,
            shown: vec![],
        });
        Ok(())
    })
    .await;
    actor.attach(&Scopes::NotAsked).await;
    assert!(actor.link.is_some());
    crate::chat::locked(&f.svc.chats.actors).insert("a".into(), sender);
    (f, actor, host)
}

// Run exactly one public request through the fixture actor mailbox.
async fn execute<T>(actor: &mut Actor, request: impl Future<Output = Result<T>>) -> Result<T> {
    let step = async {
        let taken = actor.inbox.next().await.expect("request");
        actor.take_up(taken).await;
    };
    timeout(Duration::from_secs(20), async {
        tokio::join!(request, step).0
    })
    .await
    .expect("actor reply")
}

async fn target(f: &Fixture, actor: &mut Actor) -> WorkTarget {
    execute(actor, f.svc.workflow_target("a"))
        .await
        .expect("preview")
}

#[tokio::test]
async fn workflow_queue_dispatch_is_once_and_an_older_marker_cannot_survive_user_activity() {
    let (f, mut actor, mut host) = live().await;
    let permit = crate::chat::workflow_tests::follow_up_claim(&f.svc).await;
    let request = permit.request().to_string();
    let saved = f.dump("a").await;
    let current = target(&f, &mut actor).await;
    assert_eq!(current, target(&f, &mut actor).await);
    assert_eq!(current.branch, "main");
    assert_eq!(saved, f.dump("a").await);
    for text in ["/reset", "\u{feff} /other", "stop\0", "e\u{1b}"] {
        assert!(
            f.svc
                .workflow_submit("a", &current.marker, &request, text, permit.clone())
                .await
                .is_err()
        );
    }
    f.instruct("a", "manual", InstructionState::Sending).await;
    f.apply(
        "a",
        vec![
            event(Event::Accepted {
                instruction: "manual".into(),
            }),
            started("user"),
            said("reply", "user", false, "finished"),
            completed("user"),
        ],
    )
    .await;
    assert!(
        execute(
            &mut actor,
            f.svc
                .workflow_submit("a", &current.marker, &request, "fixed", permit.clone())
        )
        .await
        .is_err()
    );
    let fresh = target(&f, &mut actor).await;
    assert_ne!(current.marker, fresh.marker);
    execute(
        &mut actor,
        f.svc
            .workflow_submit("a", &fresh.marker, &request, "fixed", permit.clone()),
    )
    .await
    .expect("admitted");
    let line = timeout(Duration::from_secs(5), host.lines.recv())
        .await
        .expect("prompt")
        .expect("command");
    assert!(
        line.contains("\"instruct\"") && line.contains(request.as_str()) && line.contains("fixed")
    );
    assert_eq!(
        f.instruction(&request).await.state,
        InstructionState::Sending
    );
    assert!(
        execute(
            &mut actor,
            f.svc
                .workflow_submit("a", &fresh.marker, &request, "fixed", permit.clone())
        )
        .await
        .is_err()
    );
    assert!(host.lines.try_recv().is_err());
    f.apply(
        "a",
        vec![event(Event::Returned {
            instruction: request.clone(),
        })],
    )
    .await;
    assert_eq!(
        f.instruction(&request).await.state,
        InstructionState::Refused
    );
    assert_eq!(
        f.again()
            .workflow_follow_up("a", &request)
            .await
            .expect("proof"),
        WorkStatus::Failure
    );
    f.svc
        .db
        .write(move |tx| {
            tx.execute("DELETE FROM agents_instructions WHERE id=?1", [&request])?;
            assert!(
                !tx.prepare("SELECT 1 FROM agents_workflow_receipts")?
                    .exists([])?
            );
            Ok(())
        })
        .await
        .expect("delete receipt");
}

#[tokio::test]
async fn workflow_requires_the_same_checkout_config_and_actor_watermark_and_no_child() {
    let (f, mut actor, mut host) = live().await;
    let permit = crate::chat::workflow_tests::follow_up_claim(&f.svc).await;
    let request = permit.request().to_string();
    let first = target(&f, &mut actor).await;
    let work = Path::new(&first.path);
    git(work, &["commit", "--allow-empty", "-m", "new base"]);
    assert!(
        execute(
            &mut actor,
            f.svc
                .workflow_submit("a", &first.marker, &request, "go", permit.clone())
        )
        .await
        .is_err()
    );
    let next = target(&f, &mut actor).await;
    let files = work.join(".devbox");
    std::fs::create_dir_all(&files).expect("config folder");
    let config = files.join("devbox.toml");
    std::fs::write(&config, "[agent]\nsetup=['false']\n").expect("unapproved settings");
    assert!(
        execute(
            &mut actor,
            f.svc
                .workflow_submit("a", &next.marker, &request, "go", permit.clone())
        )
        .await
        .is_err()
    );
    std::fs::remove_file(config).expect("owned config");
    let chat = f.row("a").await;
    let task = f.task("a").await;
    let guard = super::super::workflow::Guard::preview(&f.svc, &chat, &task)
        .await
        .expect("fresh");
    f.write("a", move |tx, chat, task| {
        assert!(guard.agrees(tx, chat, task)?);
        chat.record.settings_version += 1;
        assert!(!guard.agrees(tx, chat, task)?);
        chat.record.settings_version -= 1;
        task.delegated_by = Some("parent".into());
        assert!(!guard.agrees(tx, chat, task)?);
        task.delegated_by = None;
        assert!(chats::unfinished(tx, "a")?.is_empty());
        Ok(())
    })
    .await;
    assert!(host.lines.try_recv().is_err());
}

#[tokio::test]
async fn workflow_actor_requires_the_original_unpaused_delivery_and_an_intact_receipt() {
    let (f, mut actor, mut host) = live().await;
    let permit = crate::chat::workflow_tests::follow_up_claim(&f.svc).await;
    let request = permit.request().to_string();
    let current = target(&f, &mut actor).await;
    let wrong = uuid::Uuid::new_v4().to_string();
    assert!(
        f.svc
            .workflow_submit("a", &current.marker, &wrong, "fixed", permit.clone())
            .await
            .is_err()
    );
    f.svc
        .db
        .write(|tx| tx.execute("UPDATE workflow_runs SET state='paused',epoch=epoch+1", []))
        .await
        .expect("pause");
    f.svc
        .db
        .write(|tx| tx.execute("UPDATE workflow_runs SET state='active'", []))
        .await
        .expect("resume");
    assert!(
        execute(
            &mut actor,
            f.svc
                .workflow_submit("a", &current.marker, &request, "fixed", permit)
        )
        .await
        .is_err()
    );
    assert!(host.lines.try_recv().is_err());
    f.svc
        .db
        .read(move |tx| {
            assert!(chats::instruction(tx, &request)?.is_none());
            assert!(
                !tx.prepare("SELECT 1 FROM agents_workflow_receipts")?
                    .exists([])?
            );
            Ok(())
        })
        .await
        .expect("nothing stored");
}

#[tokio::test]
async fn workflow_delivery_requires_the_recorded_request_version_and_content() {
    let (f, mut actor, _host) = live().await;
    let permit = crate::chat::workflow_tests::follow_up_claim(&f.svc).await;
    let request = permit.request().to_string();
    let current = target(&f, &mut actor).await;
    execute(
        &mut actor,
        f.svc
            .workflow_submit("a", &current.marker, &request, "fixed", permit),
    )
    .await
    .expect("send");
    f.apply(
        "a",
        vec![
            event(Event::Accepted {
                instruction: request.clone(),
            }),
            started("one"),
            completed("one"),
        ],
    )
    .await;
    assert_eq!(
        f.again()
            .workflow_follow_up("a", &request)
            .await
            .expect("original"),
        WorkStatus::Success
    );
    for sql in [
        "UPDATE agents_instructions SET version=2",
        "UPDATE agents_instructions SET version=1,body=json_set(body,'$.content.text','edited')",
        "UPDATE agents_instructions SET body=json_set(body,'$.content.text','fixed'); DELETE FROM agents_workflow_receipts",
    ] {
        f.svc
            .db
            .write(move |tx| tx.execute_batch(sql))
            .await
            .expect("fixture mutation");
        assert_eq!(
            f.svc
                .workflow_follow_up("a", &request)
                .await
                .expect("edited"),
            WorkStatus::Unconfirmed
        );
    }
}

#[tokio::test]
async fn workflow_writer_refuses_pending_host_input_before_acting() {
    use super::{Ask, Sends};
    use crate::{QueuedInstruction, SubmitHow, SubmitInstruction};
    let (f, mut actor, mut host) = live().await;
    let mut ask = Ask::<QueuedInstruction>::submit(
        SubmitInstruction {
            id: "a".into(),
            request_id: "stale".into(),
            generation: 1,
            content: devbox_harness::adapter::ChatContent::Text {
                text: "fixed".into(),
                images: vec![],
            },
            how: SubmitHow::Queue,
            trust: None,
            stop_running: false,
            confirmed: None,
        },
        actor.features().await.expect("ready"),
        f.svc.paths.clone(),
    );
    ask.sends = Sends::Workflow;
    host.say(
        1,
        "turnStarted",
        r#"{"turn":"another","by":"user","quiet":false}"#,
    );
    timeout(Duration::from_secs(5), async {
        while actor.link.as_ref().expect("link").client.queued() == Some(0) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("queued record");
    assert!(actor.transact(true, Some(ask)).await.is_err());
    assert!(host.lines.try_recv().is_err());
    f.svc
        .db
        .read(|tx| {
            assert!(chats::instruction(tx, "stale")?.is_none());
            Ok(())
        })
        .await
        .expect("no queue fallback");
}
