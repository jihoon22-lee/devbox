use super::{
    pairs_tests::{choice, confirm},
    seats::{Caller, No},
    store::Stored,
};
use crate::{AgentsService, TrustChoice, chat::test_fixture::Fixture, state::AgentState};

fn caller(parent: &str) -> Caller {
    Caller {
        parent: parent.into(),
        generation: 1,
        call: "1".into(),
        turn: "one".into(),
    }
}

async fn denied(svc: &std::sync::Arc<AgentsService>, id: &str) {
    let denied = svc
        .start_child(&caller(id), "t1", "test")
        .await
        .expect("refusal");
    assert!(matches!(denied, Err(No::Off | No::Child)), "{denied:?}");
}

#[tokio::test]
async fn a_place_and_a_tool_are_not_enough() {
    let f = Fixture::new();
    let dir = f.svc.paths.home.join("folder");
    std::fs::create_dir(&dir).expect("folder");
    let pair = confirm(&f.svc, choice(&dir, "claude", "default"), TrustChoice::Use).await;
    for id in ["a", "b", "child", "imported"] {
        f.chat(id, AgentState::Idle).await;
        let path = dir.display().to_string();
        f.write(id, move |_, _, task| {
            task.workdir = path;
            task.imported = id == "imported";
            Ok(())
        })
        .await;
    }
    f.write("a", move |tx, _, task| {
        let body = serde_json::to_string(&Stored {
            next: 2,
            pairs: vec![pair],
            refused: None,
        })
        .expect("stored");
        tx.execute("INSERT INTO agents_lines VALUES ('line',1)", [])?;
        tx.execute(
            "INSERT INTO agents_delegation VALUES ('a','line',1,1,?1)",
            [body],
        )?;
        tx.execute(
            "INSERT INTO agents_children(parent,number,line,state,task,request,body)
             VALUES ('a',1,'line','bound','child','one','{}')",
            [],
        )?;
        task.state = AgentState::Closed;
        Ok(())
    })
    .await;
    for id in ["b", "child", "imported", "a"] {
        denied(&f.svc, id).await;
    }
    let mut p = request(vec![]);
    p.id = "child".into();
    p.version = 1;
    assert!(matches!(
        refused(&f, p.clone()).await,
        AgentsError::DelegationChild {}
    ));
    p.generation = 2;
    assert!(matches!(
        refused(&f, p).await,
        AgentsError::ChatChanged { generation: 1 }
    ));
    let count = f
        .svc
        .db
        .read(|tx| {
            tx.query_row("SELECT count(*) FROM agents_tasks", [], |r| {
                r.get::<_, u32>(0)
            })
        })
        .await
        .expect("tasks");
    assert_eq!(count, 4);
}

use super::{PairChoice, pairs_tests::write, settings::*};
use crate::{AgentsError, ChatProcess, GetAgent, OpenTurn, TaskLocation, TrustAnswer};
use devbox_harness::{
    adapter::{Family, TurnBy},
    model::ReportedPermission,
    rights::{Rights, reach},
};
use devbox_protocol::Fail;
use std::{fs, path::PathBuf};

async fn parent(mode: &'static str) -> (Fixture, PathBuf) {
    let f = Fixture::new();
    f.svc.chats.connect(&f.svc);
    let dir = f.svc.paths.home.join("parent");
    fs::create_dir(&dir).expect("folder");
    f.chat("p", AgentState::Idle).await;
    let path = dir.display().to_string();
    f.write("p", move |_, chat, task| {
        task.workdir = path;
        task.profile = "synth".into();
        task.location = TaskLocation::Directory;
        task.project_id = None;
        task.branch = None;
        task.base_branch = None;
        task.worktree_path = None;
        let r = &mut chat.record;
        r.tool = "synthetic".into();
        r.folder = task.workdir.clone();
        r.version = Some("1.0.0".into());
        r.process = ChatProcess::Off;
        r.chosen.permission = Some(mode.into());
        r.reported.permission = Some(ReportedPermission {
            value: Some(mode.into()),
            ..Default::default()
        });
        Ok(())
    })
    .await;
    (f, dir)
}

fn request(pairs: Vec<PairChoice>) -> SetDelegation {
    SetDelegation {
        id: "p".into(),
        generation: 1,
        version: 0,
        enabled: true,
        pairs,
        stop_running: false,
        confirmed: None,
        trust: None,
    }
}

async fn read(f: &Fixture) -> Delegation {
    f.svc
        .delegation(GetAgent { id: "p".into() })
        .await
        .expect("delegation")
}

async fn refused(f: &Fixture, p: SetDelegation) -> AgentsError {
    match f.svc.set_delegation(p).await {
        Err(Fail::Domain(error)) => error,
        other => panic!("expected refusal, got {other:?}"),
    }
}

fn turn() -> OpenTurn {
    OpenTurn {
        id: "one".into(),
        by: TurnBy::User,
        quiet: false,
        started_ms: 1,
    }
}

#[tokio::test]
async fn an_empty_list_cannot_be_switched_on() {
    let (f, _) = parent("narrow").await;
    assert!(matches!(
        refused(&f, request(vec![])).await,
        AgentsError::DelegationEmpty {}
    ));
    assert_eq!(read(&f).await.version, 0);
}

#[tokio::test]
async fn a_wider_child_is_refused() {
    let (f, dir) = parent("narrow").await;
    let p = request(vec![choice(&dir, "claude", "acceptEdits")]);
    assert!(matches!(
        refused(&f, p).await,
        AgentsError::PairInvalid {
            why: PairProblem::Wider,
            ..
        }
    ));
    let agy = choice(&dir, "antigravity", "accept-edits");
    let cap = reach(Family::Antigravity, "accept-edits")
        .expect("permission")
        .parent;
    let invalid = f
        .svc
        .prepare_targets(&[agy], None, cap, Some(&dir), None, None)
        .await
        .expect_err("too wide");
    assert!(
        matches!(
            invalid,
            Fail::Domain(AgentsError::PairInvalid {
                why: PairProblem::Wider,
                ..
            })
        ),
        "{invalid:?}"
    );
}

#[tokio::test]
async fn a_wider_parent_keeps_the_cap() {
    let (f, dir) = parent("narrow").await;
    let mut p = request(vec![choice(&dir, "claude", "default")]);
    let saved = f.svc.set_delegation(p.clone()).await.expect("enabled");
    p.version = saved.version;
    p.pairs[0].id = Some(saved.pairs[0].pair.id.clone());
    p.pairs[0].confirm = false;
    p.pairs[0].name = "renamed".into();
    f.write("p", |_, row, _| {
        row.record.chosen.permission = Some("wide".into());
        row.record.reported.permission.as_mut().expect("mode").value = Some("wide".into());
        Ok(())
    })
    .await;
    let renamed = f.svc.set_delegation(p.clone()).await.expect("rename");
    assert_eq!(renamed.step, Some(Rights::All));
    assert_eq!(renamed.pairs[0].pair.cap, Rights::Reads);
    p.version = renamed.version;
    p.pairs[0].shared = true;
    assert!(matches!(
        refused(&f, p).await,
        AgentsError::PairInvalid {
            why: PairProblem::Changed,
            ..
        }
    ));
}

#[tokio::test]
async fn a_narrower_parent_narrows_at_once() {
    let (f, dir) = parent("wide").await;
    let mut target = choice(&dir, "claude", "acceptEdits");
    target.shared = true;
    let mut p = request(vec![target]);
    f.svc.set_delegation(p.clone()).await.expect("enable");
    f.write("p", |tx, row, _| {
        let record = &mut row.record;
        record.process = ChatProcess::On;
        record.turn = Some(turn());
        record.chosen.permission = Some("narrow".into());
        record.pending.push(crate::chat::settings::PendingRow {
            shown: crate::ChatPending {
                key: devbox_harness::model::SettingKey::Permission,
                value: record.chosen.permission.clone(),
                state: crate::PendingState::Waiting,
                at_ms: 2,
                message: None,
            },
            before: Some("wide".into()),
            unwritten: false,
            asks_trust: false,
        });
        tx.execute(
            "INSERT INTO agents_calls VALUES ('p',1,'1','one','hash','asked','{}')",
            [],
        )?;
        Ok(())
    })
    .await;
    let no = f
        .svc
        .start_child(&caller("p"), "t1", "test")
        .await
        .expect("start");
    assert!(matches!(no, Err(No::Permission)), "{no:?}");
    f.write("p", |_, row, _| {
        row.record.process = ChatProcess::Off;
        row.record.turn = None;
        Ok(())
    })
    .await;
    p.version = 1;
    p.pairs[0].confirm = false;
    p.pairs[0].id = Some("t1".into());
    let saved = f.svc.set_delegation(p).await.expect("keep");
    assert_eq!(saved.pairs[0].pair.step, Rights::Edits);
}

#[tokio::test]
async fn a_folder_with_others_is_told_not_refused() {
    let (f, dir) = parent("wide").await;
    let folder = f.svc.paths.home.join("other");
    fs::create_dir(&folder).expect("target");
    for (id, state) in [("idle", AgentState::Idle), ("busy", AgentState::Running)] {
        f.chat(id, state).await;
        let path = folder.display().to_string();
        f.write(id, move |_, row, task| {
            task.workdir = path;
            task.title = id.into();
            if id == "busy" {
                row.record.turn = Some(turn());
            }
            Ok(())
        })
        .await;
    }
    let p = request(vec![choice(&folder, "claude", "acceptEdits")]);
    let saved = f.svc.set_delegation(p).await.expect("save");
    let others = &saved.pairs[0].others;
    let workers = f
        .svc
        .folder_workers(GetFolderWorkers {
            path: folder.display().to_string(),
            id: Some("p".into()),
        })
        .await
        .expect("workers");
    assert_eq!(*others, workers);
    assert_eq!(others.len(), 2);
    for title in ["idle", "busy"] {
        assert!(others.iter().any(|t| t.title == title));
    }
    let mut p = request(vec![choice(&dir, "claude", "acceptEdits")]);
    p.version = 1;
    assert!(matches!(
        refused(&f, p).await,
        AgentsError::PairInvalid {
            why: PairProblem::Shared,
            ..
        }
    ));
}

#[tokio::test]
async fn two_windows_change_it() {
    let (f, dir) = parent("wide").await;
    let mut p = request(vec![choice(&dir, "claude", "default")]);
    f.svc.set_delegation(p.clone()).await.expect("enable");
    p.version = 1;
    p.pairs[0].name = "first".into();
    let launch = |p| {
        let svc = f.svc.clone();
        tokio::spawn(async move { svc.set_delegation(p).await })
    };
    let point = crate::chat::fault::Fault::DelegationRead;
    let first = f.svc.gate.stop(point);
    let one = launch(p.clone());
    first.reached().await;
    let second = f.svc.gate.stop(point);
    p.pairs[0].name = "second".into();
    let two = launch(p);
    second.reached().await;
    first.release();
    one.await.expect("first window").expect("first edit");
    second.release();
    assert!(matches!(
        two.await.expect("second window"),
        Err(Fail::Domain(AgentsError::DelegationChanged { version: 2 }))
    ));
    assert_eq!(read(&f).await.pairs[0].pair.name, "first");
}

#[tokio::test]
async fn too_large_is_a_settings_problem() {
    let (f, dir) = parent("wide").await;
    write(
        &dir,
        ".claude/settings.json",
        &" ".repeat(devbox_harness::settings_hash::FILE + 1),
    );
    let mut p = request(vec![choice(&dir, "claude", "default")]);
    let first = refused(&f, p.clone()).await;
    if let AgentsError::FolderTrust { digest, .. } = first {
        p.trust = Some(TrustAnswer {
            digest,
            answer: TrustChoice::Use,
        });
    }
    assert!(
        matches!(refused(&f,p).await,AgentsError::PairInvalid{name,why:PairProblem::Settings,..} if name=="read")
    );
    assert_eq!(read(&f).await.version, 0);
}

#[tokio::test]
async fn switching_on_waits_for_the_turn() {
    let (f, dir) = parent("narrow").await;
    f.write("p", |_, row, _| {
        row.record.process = ChatProcess::On;
        row.record.turn = Some(turn());
        Ok(())
    })
    .await;
    assert!(matches!(
        refused(&f, request(vec![choice(&dir, "claude", "default")])).await,
        AgentsError::TurnRunning {}
    ));
    assert_eq!(read(&f).await.version, 0);
}

#[tokio::test]
async fn switching_on_names_what_still_runs() {
    let (f, dir) = parent("narrow").await;
    f.write("p", |_, row, _| {
        row.record.process = ChatProcess::On;
        row.record.work = Some(vec![devbox_harness::adapter::ChatWork {
            id: "job".into(),
            command: "test build".into(),
            turn: None,
            process: false,
            can_cancel: None,
            subagent: false,
        }]);
        Ok(())
    })
    .await;
    let mut p = request(vec![choice(&dir, "claude", "default")]);
    let error = refused(&f, p.clone()).await;
    let AgentsError::WorkRunning { state, items, .. } = error else {
        panic!("{error:?}")
    };
    assert_eq!(items, ["test build"]);
    assert_eq!(read(&f).await.version, 0);
    p.stop_running = true;
    p.confirmed = Some("0:".into());
    assert!(matches!(
        refused(&f, p.clone()).await,
        AgentsError::WorkRunning { .. }
    ));
    p.confirmed = Some(state);
    let saved = f.svc.set_delegation(p).await.expect("confirmed");
    assert!(saved.enabled);
}

#[path = "opening_tests.rs"]
mod opening_tests;

#[tokio::test]
async fn every_confirmation_is_bound_to_the_displayed_step() {
    let (f, dir) = parent("wide").await;
    let mut target = choice(&dir, "claude", "acceptEdits");
    target.shared = true;
    let mut p = request(vec![target]);
    for version in [0, 1] {
        p.pairs[0].step = Some(Rights::Reads);
        assert!(matches!(
            refused(&f, p.clone()).await,
            AgentsError::PairInvalid {
                why: PairProblem::Changed,
                ..
            }
        ));
        assert_eq!(read(&f).await.version, version);
        p.pairs[0].step = Some(Rights::Edits);
        let saved = f.svc.set_delegation(p.clone()).await.expect("confirmed");
        p.version = saved.version;
        p.pairs[0].id = Some(saved.pairs[0].pair.id.clone());
    }
}

#[tokio::test]
async fn shared_refusal_names_the_real_folder_and_trust_names_its_tool() {
    let (f, dir) = parent("wide").await;
    let alias = dir.with_file_name("alias ");
    std::os::unix::fs::symlink(&dir, &alias).expect("link");
    let mut p = request(vec![choice(&alias, "claude", "acceptEdits")]);
    write(&dir, ".claude/settings.json", "{}");
    let AgentsError::FolderTrust {
        tool,
        location,
        digest,
        ..
    } = refused(&f, p.clone()).await
    else {
        panic!("trust")
    };
    assert_eq!(&*tool, "Claude Code");
    assert_eq!(location, TaskLocation::Directory);
    p.trust = Some(TrustAnswer {
        digest,
        answer: TrustChoice::Use,
    });
    let AgentsError::PairInvalid {
        why: PairProblem::Shared,
        folder,
        ..
    } = refused(&f, p).await
    else {
        panic!("sharing")
    };
    assert_eq!(folder.as_deref(), dir.to_str());
}

#[tokio::test]
async fn a_new_grant_must_hear_from_the_host_before_admitting_buffered_changes() {
    use super::{calls, settings::DelegateLink};
    use devbox_harness::{
        adapter::Open,
        delegate::{Asked, Delegate},
    };
    let (f, dir) = parent("wide").await;
    let mut on = request(vec![choice(&dir, "claude", "default")]);
    let grant = f.svc.set_delegation(on.clone()).await.expect("first grant");
    f.write("p", |_, chat, _| {
        chat.record.process = ChatProcess::On;
        chat.record.turn = Some(turn());
        chat.record.delegate = DelegateLink::On;
        chat.record.open = Some(Open {
            generation: 1,
            delegate: Some(Delegate {
                file: None,
                server: "mine".into(),
                program: "fixture".into(),
                arguments: vec![],
            }),
            ..Default::default()
        });
        Ok(())
    })
    .await;
    let mut off = request(vec![]);
    off.version = grant.version;
    off.enabled = false;
    on.version = f.svc.set_delegation(off).await.expect("off").version;
    on.pairs[0].id = Some(grant.pairs[0].pair.id.clone());
    f.svc.set_delegation(on).await.expect("new grant");
    f.write("p", |tx, chat, _| {
        for name in ["start_child", "send_child"] {
            let asked = Asked {
                call: name.into(),
                name: name.into(),
                arguments: "{}".into(),
            };
            let calls::AskedAs::Again(Some(r)) = calls::asked(tx, chat, &asked)? else {
                panic!("admitted an old {name}")
            };
            assert!(r.error && r.text.contains("not ready"));
        }
        Ok(())
    })
    .await;
}
