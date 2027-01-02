//! Races between the user's inspection, the save and ending a host.
use super::*;
use crate::chat::{
    fault::Fault,
    model::{InstructionState, PauseReason, StoredInstruction},
    store::{self as chats, InstructionRow},
    trust::ToOpen,
};
use devbox_harness::adapter::{ChatContent, ChatWork};
use std::os::unix::fs::symlink;

#[path = "consent_tests.rs"]
mod consent_tests;

fn job(id: &str) -> ChatWork {
    ChatWork {
        id: id.into(),
        command: "build".into(),
        turn: None,
        process: false,
        can_cancel: None,
        subagent: false,
    }
}

async fn live(f: &Fixture, work: Vec<ChatWork>) {
    f.write("p", move |_, row, _| {
        row.record.process = ChatProcess::On;
        row.record.started = true;
        row.record.work = Some(work);
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn revision_a_confirmation_cannot_stop_new_work_in_the_same_generation() {
    let (f, dir) = parent("narrow").await;
    live(&f, vec![job("a")]).await;
    let mut p = request(vec![choice(&dir, "claude", "default")]);
    let AgentsError::WorkRunning { state, .. } = refused(&f, p.clone()).await else {
        panic!("work")
    };
    p.confirmed = Some(state.clone());
    p.stop_running = true;
    live(&f, vec![job("b")]).await;
    let AgentsError::WorkRunning { state: second, .. } = refused(&f, p.clone()).await else {
        panic!("fresh work")
    };
    assert_ne!(second, state);
    p.confirmed = Some(second);
    f.write("p", |_, chat, _| {
        chat.record.sends += 1;
        Ok(())
    })
    .await;
    assert!(matches!(
        refused(&f, p).await,
        AgentsError::WorkRunning { .. }
    ));
    let row = f.row("p").await;
    assert_eq!(row.record.work.expect("work still listed")[0].id, "b");
    assert_eq!(row.record.process, ChatProcess::On);
    assert_eq!(read(&f).await.version, 0);
}

fn switching(
    f: &Fixture,
    dir: &Path,
) -> tokio::task::JoinHandle<crate::service::Result<Delegation>> {
    let svc = f.svc.clone();
    let p = request(vec![choice(dir, "claude", "default")]);
    tokio::spawn(async move { svc.set_delegation(p).await })
}

#[tokio::test]
async fn revision_an_ended_host_is_saved_without_reopening() {
    let (f, dir) = parent("narrow").await;
    live(&f, vec![]).await;
    let held = f.svc.gate.stop(Fault::DelegationHeld);
    let save = switching(&f, &dir);
    held.reached().await;
    f.write("p", |_, chat, _| {
        chat.record.process = ChatProcess::Off;
        Ok(())
    })
    .await;
    held.release();
    assert_eq!(save.await.expect("window").expect("saved").version, 1);
    assert_eq!(f.row("p").await.generation, 1);
}

#[tokio::test]
async fn a_host_event_under_the_hold_prevents_the_save() {
    let (f, dir) = parent("narrow").await;
    live(&f, vec![]).await;
    let host = crate::chat::actor::idle_tests::scripted(&f, "p", true, true).await;
    let held = f.svc.gate.stop(Fault::DelegationHeld);
    let save = switching(&f, &dir);
    held.reached().await;
    host.say(
        1,
        "turnStarted",
        r#"{"turn":"new","by":"tool","quiet":false}"#,
    );
    tokio::time::timeout(Duration::from_secs(45), async {
        while f.row("p").await.record.turn.is_none() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("turn stored");
    held.release();
    assert!(matches!(
        save.await.expect("window"),
        Err(Fail::Domain(
            AgentsError::WorkRunning { .. } | AgentsError::TurnRunning {}
        ))
    ));
    let row = f.row("p").await;
    assert_eq!(row.generation, 1);
    assert_eq!(row.record.process, ChatProcess::On);
    assert_eq!(row.record.turn.expect("live turn").id, "new");
    assert_eq!(read(&f).await.version, 0);
}

#[tokio::test]
async fn a_confirmed_live_host_reopens_once() {
    let (f, dir) = parent("narrow").await;
    live(&f, vec![job("a")]).await;
    let _host = crate::chat::actor::idle_tests::scripted(&f, "p", true, true).await;
    let mut p = request(vec![choice(&dir, "claude", "default")]);
    let AgentsError::WorkRunning { state, .. } = refused(&f, p.clone()).await else {
        panic!("work")
    };
    p.stop_running = true;
    p.confirmed = Some(state);
    let stored = f.svc.gate.stop(Fault::ReopenStored);
    let saved = f.svc.set_delegation(p).await.expect("save");
    stored.reached().await;
    assert!(saved.enabled);
    assert_eq!(saved.version, 1);
    assert_eq!(f.row("p").await.generation, 2);
    stored.release();
}

#[tokio::test]
async fn revision_a_late_turn_is_not_ended_by_a_save() {
    let (f, dir) = parent("narrow").await;
    live(&f, vec![]).await;
    let held = f.svc.gate.stop(Fault::DelegationHeld);
    let stored = f.svc.gate.stop(Fault::DelegationSaved);
    let save = switching(&f, &dir);
    held.reached().await;
    live(&f, vec![]).await;
    held.release();
    stored.reached().await;
    f.write("p", |_, chat, _| {
        chat.record.turn = Some(turn());
        Ok(())
    })
    .await;
    stored.release();
    let result = save.await.expect("window");
    assert!(
        matches!(
            result,
            Err(Fail::Domain(
                AgentsError::TurnRunning {} | AgentsError::WorkRunning { .. }
            ))
        ),
        "{result:?}"
    );
    assert_eq!(read(&f).await.version, 1);
    let row = f.row("p").await;
    assert_eq!(row.generation, 1);
    assert!(row.record.turn.is_some());
}

#[tokio::test]
async fn revision_the_parent_question_precedes_a_reopening() {
    let (f, dir) = parent("wide").await;
    live(&f, vec![]).await;
    write(&dir, ".synthetic/config.json", "{}");
    let other = f.svc.paths.home.join("other");
    fs::create_dir(&other).expect("target");
    f.write("p", |tx, chat, _| {
        let record = &mut chat.record;
        record.chosen.permission = Some("narrow".into());
        record.pending.push(crate::chat::settings::PendingRow {
            shown: crate::ChatPending {
                key: devbox_harness::model::SettingKey::Permission,
                value: Some("narrow".into()),
                state: crate::PendingState::Waiting,
                at_ms: 1,
                message: None,
            },
            before: Some("wide".into()),
            unwritten: false,
            asks_trust: true,
        });
        record.paused = Some(PauseReason::Trust);
        chats::put_instruction(
            tx,
            chat,
            &InstructionRow {
                id: "reserved".into(),
                place: 1,
                state: InstructionState::Queued,
                version: 1,
                hash: "hash".into(),
                stored: Some(StoredInstruction {
                    by_parent: false,
                    content: ChatContent::Text {
                        text: "later".into(),
                        images: vec![],
                    },
                    reason: None,
                    at_ms: 1,
                    in_tool: false,
                    sent_with: None,
                    sent_ms: None,
                }),
            },
        )
    })
    .await;
    let before = f.row("p").await;
    assert!(before.record.pending[0].asks_trust);
    let p = request(vec![choice(&other, "claude", "default")]);
    assert!(matches!(
        refused(&f, p).await,
        AgentsError::FolderTrust { .. }
    ));
    assert_eq!(read(&f).await.version, 0);
    assert_eq!(before, f.row("p").await);
    f.write("p", |tx, _, _| {
        assert_eq!(chats::unfinished(tx, "p")?[0].id, "reserved");
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn revision_a_conflicting_saved_answer_asks_again() {
    let f = Fixture::new();
    f.svc.chats.connect(&f.svc);
    probe(&f, Some("1.0.0"));
    let dir = f.svc.paths.home.join("start");
    let mut p = start(&dir, questions(&dir));
    let mut asked = vec![];
    for _ in 0..3 {
        let Fail::Domain(error) = f.svc.start(p.clone()).await.expect_err("question") else {
            panic!("domain")
        };
        p.trust = Some(answer(error, &mut asked));
    }
    let open = ToOpen {
        location: crate::model::TaskLocation::Directory,
        family: Family::Synthetic,
        profile: "synth",
        acp: None,
        work: &dir,
        owner: &dir,
        command: "synthetic",
        permission: Some("narrow"),
    };
    f.svc
        .folder_trust(open, p.trust.clone(), false)
        .await
        .expect("other window")
        .used()
        .expect("used");
    p.trust.as_mut().expect("parent's answer").answer = TrustChoice::Without;
    let retry = f.svc.start(p.clone()).await;
    assert!(
        matches!(retry,Err(Fail::Domain(AgentsError::FolderTrust{digest,..})) if digest==asked[2])
    );
    assert_eq!(count(&f).await, 0);
    f.svc.start(p).await.expect("confirm without");
    assert_eq!(count(&f).await, 1);
}

#[tokio::test]
async fn revision_material_edits_retire_the_old_target_id() {
    let (f, dir) = parent("wide").await;
    let mut p = request(vec![choice(&dir, "claude", "default")]);
    f.svc.set_delegation(p.clone()).await.expect("enable");
    p.version = 1;
    p.pairs[0].id = Some("t1".into());
    p.pairs[0].name = "rename".into();
    let saved = f.svc.set_delegation(p.clone()).await.expect("rename");
    assert_eq!(saved.pairs[0].pair.id, "t1");
    p.version = 2;
    p.pairs[0].shared = true;
    p.pairs[0].settings.permission = Some("acceptEdits".into());
    p.pairs[0].step = Some(Rights::Edits);
    let saved = f.svc.set_delegation(p).await.expect("edit");
    let no = f
        .svc
        .start_child(&caller("p"), "t1", "test")
        .await
        .expect("typed refusal");
    assert!(matches!(no, Err(No::UnknownTarget)), "{no:?}");
    assert_ne!(saved.pairs[0].pair.id, "t1");
    assert_eq!(count(&f).await, 1);
}

#[tokio::test]
async fn revision_disabled_even_when_the_view_is_unreadable() {
    let (f, dir) = parent("narrow").await;
    switch(&f, &dir, true).await;
    f.chat("broken", AgentState::Idle).await;
    f.write("p", |tx, _, _| {
        tx.execute_batch(
            "UPDATE agents_tasks SET body='{' WHERE id='broken';
         UPDATE agents_lines SET used=1;
         INSERT INTO agents_children(parent,number,line,state,request,body)
         SELECT 'p',1,line,'held','one','{}' FROM agents_lines;",
        )
    })
    .await;
    let mut p = request(vec![]);
    p.version = 1;
    p.enabled = false;
    assert!(f.svc.set_delegation(p).await.is_err());
    let row=f.write("p", |tx,_,_|tx.query_row(
        "SELECT enabled,version,used,(SELECT count(*) FROM agents_children WHERE state='held') FROM agents_delegation JOIN agents_lines USING(line)",[],
        |r|Ok((r.get::<_,bool>(0)?,r.get::<_,u32>(1)?,r.get::<_,u32>(2)?,r.get::<_,u32>(3)?)))).await;
    assert_eq!(row, (false, 2, 0, 0));
    denied(&f.svc, "p").await;
}

#[tokio::test]
async fn revision_a_moved_parent_still_shares_its_real_folder() {
    let (f, dir) = parent("wide").await;
    let moved = f.svc.paths.home.join("moved");
    fs::rename(&dir, &moved).expect("move");
    symlink(&moved, &dir).expect("redirect");
    let target = choice(&moved, "claude", "acceptEdits");
    let p = request(vec![target]);
    assert!(matches!(
        refused(&f, p).await,
        AgentsError::PairInvalid {
            why: PairProblem::Shared,
            ..
        }
    ));
    let workers = f
        .svc
        .folder_workers(GetFolderWorkers {
            path: moved.display().to_string(),
            id: None,
        })
        .await
        .expect("workers");
    assert_eq!(workers[0].id, "p");
}
