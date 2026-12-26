use super::*;
use crate::{
    AgentMode, ChatSupport, GetCapabilities, ReopenChat, StartAgentTask, StartTarget,
    chat::apply::{Change, apply},
};
use devbox_harness::{
    adapter::{Conversation, Event, Open, Support, SupportItem},
    model::ChosenSettings,
};
use std::{path::Path, time::Duration};

fn probe(f: &Fixture, version: Option<&str>) {
    let path = f.svc.paths.home.join("fixture-bin/synthetic");
    let message = serde_json::json!({"probed":{"type":"ready","version":version,"support":[]}});
    devbox_test_support::write_executable(
        &path,
        &format!("#!/bin/sh\nprintf '%s\\n' '{message}'\n"),
    );
}

fn start(dir: &Path, pairs: Vec<PairChoice>) -> StartAgentTask {
    StartAgentTask {
        handover: false,
        confirm_folder_settings: false,
        request_id: "start".into(),
        profile: "synth".into(),
        mode: AgentMode::Chat,
        target: StartTarget::Directory {
            path: dir.display().to_string(),
            project_id: None,
        },
        settings: Some(ChosenSettings {
            permission: Some("narrow".into()),
            ..Default::default()
        }),
        delegation: Some(pairs),
        title: None,
        prompt: "test".into(),
        trust: None,
    }
}

fn questions(dir: &Path) -> Vec<PairChoice> {
    write(dir, ".synthetic/config.json", "{}");
    write(dir, ".claude/settings.json", "{}");
    write(dir, ".codex/config.toml", "");
    vec![
        choice(dir, "claude", "default"),
        choice(dir, "codex", "read-only"),
    ]
}

fn answer(error: AgentsError, asked: &mut Vec<String>) -> TrustAnswer {
    let AgentsError::FolderTrust { digest, .. } = error else {
        panic!("{error:?}")
    };
    assert!(!asked.contains(&digest));
    asked.push(digest.clone());
    TrustAnswer {
        digest,
        answer: TrustChoice::Use,
    }
}

async fn count(f: &Fixture) -> u32 {
    f.svc
        .db
        .read(|tx| tx.query_row("SELECT COUNT(*) FROM agents_tasks", [], |row| row.get(0)))
        .await
        .expect("count")
}

#[tokio::test]
async fn a_parent_and_two_targets_ask_three_times() {
    let f = Fixture::new();
    f.svc.chats.connect(&f.svc);
    probe(&f, Some("1.0.0"));
    let dir = f.svc.paths.home.join("start");
    let mut p = start(&dir, questions(&dir));
    let mut asked = vec![];
    for _ in 0..3 {
        let error = f.svc.start(p.clone()).await.expect_err("question");
        let Fail::Domain(error) = error else {
            panic!("{error:?}")
        };
        p.trust = Some(answer(error, &mut asked));
        assert_eq!(count(&f).await, 0);
    }
    let task = f.svc.start(p.clone()).await.expect("started");
    assert_eq!(count(&f).await, 1);
    // A lost response is reconciled with the original choices, without replaying consent.
    p.trust = None;
    let original = f
        .svc
        .started(p.clone())
        .await
        .expect("lookup")
        .expect("saved");
    assert_eq!(original.id, task.id);
    assert!(original.same);
    p.delegation.as_mut().expect("two targets").pop();
    let edited = f.svc.started(p).await.expect("lookup").expect("saved");
    assert_eq!(edited.id, task.id);
    assert!(!edited.same);
    let saved = f
        .svc
        .delegation(GetAgent { id: task.id })
        .await
        .expect("enabled");
    assert!(saved.enabled);
    assert_eq!(saved.pairs.len(), 2);

    let (f, dir) = parent("narrow").await;
    let mut edit = request(questions(&dir));
    asked.clear();
    for _ in 0..2 {
        edit.trust = Some(answer(refused(&f, edit.clone()).await, &mut asked));
        assert_eq!(read(&f).await.version, 0);
    }
    assert!(f.svc.set_delegation(edit).await.expect("enabled").enabled);
}

async fn switch(f: &Fixture, dir: &Path, used: bool) {
    let p = request(vec![choice(dir, "claude", "default")]);
    f.svc.set_delegation(p).await.expect("enabled");
    f.write("p", move |_, chat, _| {
        chat.record.conversation = Some(Conversation {
            id: "original".into(),
            used,
        });
        Ok(())
    })
    .await;
}

async fn reopen(f: &Fixture, generation: u32) -> Open {
    f.svc
        .reopen(ReopenChat {
            id: "p".into(),
            generation,
            stop_running: false,
            confirmed: None,
            trust: None,
            ask_again: false,
        })
        .await
        .expect("reopen");
    // There is no host binary in this fixture. Its failure leaves the opening in the row.
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let chat = f.row("p").await;
            if chat.generation > generation && chat.record.process == ChatProcess::Off {
                return chat.record.open.expect("recorded opening");
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("opened")
}

#[tokio::test]
async fn one_opening_consent_cannot_grant_automatic_starts() {
    let mut f = Fixture::new();
    let mut profile = crate::profile::resolve(&[], "claude").expect("profile");
    profile.command = r#"claude --add-dir="./$MORE""#.into();
    std::sync::Arc::get_mut(&mut f.svc)
        .expect("service")
        .profiles
        .push(profile);
    let dir = &f.svc.paths.home;
    let mut target = choice(dir, "claude", "default");
    target.step = Some(Rights::All);
    let result = f
        .svc
        .prepare_targets(&[target], None, Rights::All, None, None, None)
        .await;
    let Err(Fail::Domain(AgentsError::PairInvalid { why, .. })) = result else {
        panic!("cannot use a one-time answer for a target: {result:?}");
    };
    assert_eq!(why, PairProblem::AskEveryTime);
}

#[tokio::test]
async fn a_reopening_retires_only_the_previous_call_keys() {
    let (f, dir) = parent("narrow").await;
    switch(&f, &dir, true).await;
    f.write("p", |tx, _, _| {
        tx.execute_batch(
            "INSERT INTO agents_calls VALUES
         ('p',1,'first','one','hash','told','{}'),
         ('p',1,'second','one','hash','over','{}'),
         ('p',2,'first','two','hash','told','{}');",
        )
    })
    .await;
    reopen(&f, 1).await;
    let keys = f
        .svc
        .db
        .read(|tx| {
            tx.prepare("SELECT generation FROM agents_calls WHERE parent='p' ORDER BY generation")?
                .query_map([], |r| r.get::<_, u32>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .await
        .expect("keys");
    assert_eq!(keys, [2]);
}

#[tokio::test]
async fn the_probe_logs_only_the_tool_family() {
    // The logging subscriber is process-wide. Install it only in the isolated test.
    if std::env::var_os("DEVBOX_TEST_PROBE_LOG").is_none() {
        let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args(["the_probe_logs_only_the_tool_family", "--test-threads=2"])
            .env("DEVBOX_TEST_PROBE_LOG", "1")
            .env("RUST_LOG", "info")
            .output()
            .expect("isolated probe");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        return;
    }
    let mut f = Fixture::new();
    let id = "private-profile-label";
    std::sync::Arc::get_mut(&mut f.svc)
        .expect("service")
        .profiles[0]
        .id = id.into();
    probe(&f, Some("1.0.0"));
    let guard = devbox_core::log::init_logging(&f.svc.paths, false).expect("log");
    f.svc
        .capabilities(GetCapabilities {
            profile: id.into(),
            fresh: true,
        })
        .await
        .expect("probe");
    drop(guard);
    let log = fs::read_dir(&f.svc.paths.log_dir)
        .expect("logs")
        .map(|entry| fs::read_to_string(entry.expect("file").path()).expect("log"))
        .collect::<String>();
    let line = log
        .lines()
        .find(|line| line.contains("asked a tool"))
        .expect("probe log");
    assert!(!line.contains(id) && line.contains("Synthetic"), "{line}");
}

#[tokio::test]
async fn the_same_conversation_keeps_it() {
    let (f, dir) = parent("narrow").await;
    switch(&f, &dir, true).await;
    let first = reopen(&f, 1).await.delegate.expect("first");
    let next = reopen(&f, 2).await.delegate.expect("second");
    assert!(next.server.starts_with("devbox_delegate_"));
    assert_eq!(next.server.len(), "devbox_delegate_".len() + 8);
    assert_ne!(first.server, next.server);
    assert_eq!(
        next.arguments[1],
        f.svc.paths.agent_ask_socket("p", 3).display().to_string()
    );
    assert!(read(&f).await.enabled);
}

async fn opened(f: &Fixture, id: &'static str, version: &'static str) -> Vec<String> {
    let profile = crate::profile::resolve(&f.svc.profiles, "synth").expect("profile");
    let attach = f.svc.for_opening(Family::Synthetic, "p", 1, &profile);
    f.write("p", move |tx, chat, task| {
        chat.record.process = ChatProcess::Starting;
        chat.record.open = Some(Open {
            delegate: attach(tx, task)?,
            ..Default::default()
        });
        let event = Event::Opened {
            conversation: id.into(),
            version: Some(version.into()),
            replaced: id != "original",
        };
        apply(tx, chat, task, vec![Change::Event { at_ms: 2, event }]).expect("opened");
        Ok(())
    })
    .await;
    f.svc
        .db
        .read(|tx| {
            let mut q = tx.prepare("SELECT body FROM agents_items WHERE chat='p'")?;
            q.query_map([], |r| r.get(0))?.collect()
        })
        .await
        .expect("items")
}

#[tokio::test]
async fn a_new_conversation_switches_it_off() {
    let (f, dir) = parent("narrow").await;
    switch(&f, &dir, true).await;
    let notices = opened(&f, "new", "1.0.0").await;
    assert_eq!(notices.len(), 1);
    assert!(notices[0].contains("delegationOff"));
    assert!(!read(&f).await.enabled);
}

#[tokio::test]
async fn an_unused_conversation_may_be_replaced() {
    let (f, dir) = parent("narrow").await;
    switch(&f, &dir, false).await;
    assert!(opened(&f, "new", "1.0.0").await.is_empty());
    assert!(read(&f).await.enabled);
}

#[tokio::test]
async fn an_unconfirmed_version_has_no_delegation() {
    for version in [Some("0.9.9"), Some("dev"), None] {
        let (f, dir) = parent("narrow").await;
        probe(&f, version);
        f.write("p", move |_, chat, _| {
            chat.record.version = version.map(String::from);
            Ok(())
        })
        .await;
        let pairs = vec![choice(&dir, "claude", "default")];
        assert!(matches!(
            refused(&f, request(pairs.clone())).await,
            AgentsError::DelegationUnavailable { .. }
        ));
        let error = f
            .svc
            .start(start(&dir, pairs))
            .await
            .expect_err("unconfirmed");
        assert!(
            matches!(
                error,
                Fail::Domain(AgentsError::DelegationUnavailable { .. })
            ),
            "{error:?}"
        );
        let support = f
            .svc
            .capabilities(GetCapabilities {
                profile: "synth".into(),
                fresh: false,
            })
            .await
            .expect("support");
        let ChatSupport::Ready { support, .. } = support else {
            panic!("{support:?}")
        };
        assert!(support.contains(&(SupportItem::Delegation, Support::Unknown)));
    }
    let (f, dir) = parent("narrow").await;
    probe(&f, Some("1.0.0"));
    let support = f
        .svc
        .capabilities(GetCapabilities {
            profile: "synth".into(),
            fresh: false,
        })
        .await
        .expect("support");
    let ChatSupport::Ready { support, steps, .. } = support else {
        panic!("{support:?}")
    };
    assert!(support.contains(&(SupportItem::Delegation, Support::Yes)));
    assert_eq!(
        steps[0],
        PermissionSteps {
            value: "narrow".into(),
            parent: Rights::Reads,
            child: Rights::Reads
        }
    );
    switch(&f, &dir, true).await;
    let notices = opened(&f, "original", "0.9.9").await;
    assert_eq!(notices.len(), 1);
    assert!(notices[0].contains("delegationVersion"));
    assert!(!read(&f).await.enabled);
}

#[tokio::test]
async fn off_returns_only_held_seats_and_on_reuses_the_opening() {
    let (f, dir) = parent("narrow").await;
    switch(&f, &dir, true).await;
    assert!(opened(&f, "original", "1.0.0").await.is_empty());
    two_seats(&f).await;
    let mut p = request(vec![]);
    p.enabled = false;
    p.version = 1;
    let off = f.svc.set_delegation(p).await.expect("off");
    assert_eq!(off.used, 1);
    assert!(!off.enabled);
    bound_survives(&f).await;
    denied(&f.svc, "p").await;
    let mut p = request(vec![choice(&dir, "claude", "default")]);
    p.version = 2;
    let on = f.svc.set_delegation(p).await.expect("on");
    bound_survives(&f).await;
    assert_eq!(on.used, 1);
    assert!(on.enabled);
    assert_eq!(f.row("p").await.generation, 1);
}

async fn two_seats(f: &Fixture) {
    f.chat("bound", AgentState::Running).await;
    f.write("bound", |_, chat, task| {
        task.delegated_by = Some("p".into());
        chat.record.turn = Some(turn());
        Ok(())
    })
    .await;
    f.write("p", |tx, chat, _| {
        chat.record.turn = Some(turn());
        tx.execute_batch(
            "UPDATE agents_lines SET used=2;
            INSERT INTO agents_children(parent,number,line,state,task,request,body)
            SELECT 'p',2,line,'bound','bound','two','{}' FROM agents_lines;
            INSERT INTO agents_children(parent,number,line,state,request,body)
            SELECT 'p',1,line,'held','one','{}' FROM agents_lines;",
        )?;
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn switched_off_by_the_build() {
    use crate::delegation::stop;
    use std::sync::Arc;

    let (mut f, dir) = parent("narrow").await;
    switch(&f, &dir, true).await;
    two_seats(&f).await;
    // Keep the open turn in the database without starting a host in this fixture.
    f.write("bound", |_, chat, _| {
        chat.record.process = ChatProcess::Off;
        Ok(())
    })
    .await;
    f.write("p", |_, chat, _| {
        chat.record.turn = None;
        Ok(())
    })
    .await;

    f.svc = f.again();
    Arc::get_mut(&mut f.svc)
        .expect("new service")
        .delegation_available = false;
    f.svc.restore_chats().await.expect("disabled build");
    let saved = read(&f).await;
    assert!(!saved.enabled);
    assert_eq!(saved.pairs.len(), 1);
    let mut edit = request(vec![choice(&dir, "claude", "default")]);
    edit.version = saved.version;
    assert!(matches!(
        refused(&f, edit).await,
        AgentsError::DelegationUnavailable { .. }
    ));
    denied(&f.svc, "p").await;
    bound_survives(&f).await;
    let list = f
        .svc
        .children(GetAgent { id: "p".into() })
        .await
        .expect("strip");
    assert!(!list.enabled);
    assert_eq!((list.used, list.running, list.children.len()), (1, 1, 1));
    assert_eq!(list.children[0].task.as_deref(), Some("bound"));
    let stopped = f
        .write("p", |tx, chat, _| stop::stop_with_children(tx, chat, 7))
        .await;
    assert_eq!(stopped, ["bound"]);
    assert!(reopen(&f, 1).await.delegate.is_none());

    f.svc = f.again();
    f.svc.restore_chats().await.expect("available build");
    assert!(!read(&f).await.enabled);
}

async fn bound_survives(f: &Fixture) {
    f.write("bound", |tx, chat, task| {
        assert_eq!(task.state, AgentState::Running);
        assert!(chat.record.turn.is_some());
        assert!(
            tx.prepare("SELECT 1 FROM agents_children WHERE state='bound' AND task='bound'")?
                .exists([])?
        );
        assert!(crate::delegation::seats::busy(tx, "bound")?);
        Ok(())
    })
    .await;
}

#[path = "revision_tests.rs"]
mod revision_tests;

#[tokio::test]
async fn a_start_refuses_a_different_or_missing_target_step() {
    let f = Fixture::new();
    f.svc.chats.connect(&f.svc);
    probe(&f, Some("1.0.0"));
    let dir = f.svc.paths.home.join("step");
    fs::create_dir(&dir).expect("folder");
    for step in [None, Some(Rights::All)] {
        let mut target = choice(&dir, "claude", "default");
        target.step = step;
        let p = start(&dir, vec![target]);
        assert!(matches!(
            f.svc.initial_delegation(&p, None).await,
            Err(Fail::Domain(AgentsError::PairInvalid {
                why: PairProblem::Changed,
                ..
            }))
        ));
    }
    assert_eq!(count(&f).await, 0);
}

#[tokio::test]
async fn the_first_folder_question_covers_the_parent_worktree() {
    let f = Fixture::new();
    f.svc.chats.connect(&f.svc);
    probe(&f, Some("1.0.0"));
    let root = tempfile::tempdir().expect("project");
    write(root.path(), ".synthetic/config.json", "{}");
    let target = super::super::pairs_tests::project(&f.svc, root.path()).await;
    let super::super::PairPlace::Project { project_id, .. } = target.place else {
        panic!("project")
    };
    let mut p = start(root.path(), vec![choice(root.path(), "synth", "narrow")]);
    p.target = StartTarget::Worktree {
        project_id,
        base_branch: Some("main".into()),
        branch: None,
    };
    let Err(Fail::Domain(question)) = f.svc.start(p.clone()).await else {
        panic!("question")
    };
    let detail = &serde_json::to_value(&question).expect("wire")["detail"];
    assert_eq!(detail["location"], "directory");
    assert_eq!(detail["worktree"], true);
    p.trust = Some(answer(question, &mut vec![]));
    f.svc.start(p).await.expect("one answer for both");
    assert_eq!(count(&f).await, 1);
}

#[tokio::test]
async fn the_first_folder_question_covers_only_matching_worktree_targets() {
    let (f, _) = parent("wide").await;
    let root = tempfile::tempdir().expect("project");
    write(root.path(), ".claude/settings.json", "{}");
    let target = super::super::pairs_tests::project(&f.svc, root.path()).await;
    let alias = f.svc.paths.home.join("alias");
    std::os::unix::fs::symlink(root.path(), &alias).expect("link");
    let folder = choice(&alias, "claude", "default");
    let mut other = target.clone();
    other.profile = "codex".into();
    let unrelated = refused(&f, request(vec![folder.clone(), other])).await;
    assert_eq!(
        serde_json::to_value(unrelated).expect("wire")["detail"]["worktree"],
        false
    );
    let mut p = request(vec![folder, target]);
    let question = refused(&f, p.clone()).await;
    let detail = &serde_json::to_value(&question).expect("wire")["detail"];
    assert_eq!(detail["location"], "directory");
    assert_eq!(detail["worktree"], true);
    p.trust = Some(answer(question, &mut vec![]));
    assert_eq!(
        f.svc
            .set_delegation(p)
            .await
            .expect("one answer")
            .pairs
            .len(),
        2
    );
}
