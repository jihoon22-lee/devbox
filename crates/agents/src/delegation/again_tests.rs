//! Exercise the same writes as the actor, with no host past reopen.stored.
use super::{
    apply_fixture::{approval, completed, started},
    compact,
    fault::Fault,
    model::*,
    queue::{Decided, decide},
    queue_tests::{asked, changed, queue, send_next},
    settings_tests,
    submit::{self, Refusal},
    test_fixture::Fixture,
    wire::{CompactChat, PendingState},
};
use crate::{
    AgentsError, TaskLocation,
    delegation::{
        DelegationPair, PairPlace, again, seats,
        store::{Seen, Stored, StoredPair},
    },
    state::AgentState,
};
use devbox_harness::{
    adapter::{ChatContent, ChatFeatures},
    model::SettingKey,
    rights::Rights,
};
use devbox_protocol::Fail;
use rusqlite::StatementStatus;

pub(super) async fn family() -> Fixture {
    let f = Fixture::new();
    f.svc.chats.connect(&f.svc);
    for id in ["p", "a", "b", "c"] {
        f.chat(
            id,
            if id == "b" {
                AgentState::Running
            } else {
                AgentState::Idle
            },
        )
        .await;
    }
    for id in ["a", "b", "c"] {
        f.write(id, |_, chat, task| {
            task.delegated_by = Some("p".into());
            chat.record.started = true;
            Ok(())
        })
        .await;
    }
    f.write("p", |tx, _, _| {
        tx.execute_batch(r#"INSERT INTO agents_lines VALUES ('l',3);
            INSERT INTO agents_delegation VALUES ('p','l',1,0,'{"next":2,"pairs":[],"refused":null}');
            INSERT INTO agents_children(parent,number,line,state,task,request,body) VALUES
            ('p',1,'l','bound','a','one','{}'), ('p',2,'l','bound','b','two','{}'),
            ('p',3,'l','bound','c','three','{}');"#)
    }).await;
    f
}

#[tokio::test]
async fn a_queue_without_a_seat_stops_and_says_why() {
    let f = family().await;
    f.apply("a", vec![started("turn")]).await;
    for request in ["first", "second"] {
        asked(&f, "a", request, SubmitHow::Queue).await;
    }
    f.apply("a", vec![completed("turn")]).await;
    f.apply("c", vec![started("other")]).await;
    assert_eq!(send_next(&f, "a").await, None);
    let paused = queue(&f, "a").await;
    assert_eq!(paused.paused, Some(PauseReason::Seats));
    assert_eq!(paused.items.len(), 2);
    assert!(
        paused
            .items
            .iter()
            .all(|row| row.state == InstructionState::Queued)
    );
    assert!(matches!(
        changed(&f, "a", QueueChange::Resume).await,
        Err(AgentsError::SeatsFull { .. })
    ));
    rest(&f, "b").await;
    assert_eq!(send_next(&f, "a").await, None);
    changed(&f, "a", QueueChange::Resume).await.expect("resume");
    assert_eq!(send_next(&f, "a").await.as_deref(), Some("first"));
}

pub(super) fn send(id: &str) -> SubmitInstruction {
    SubmitInstruction {
        id: id.into(),
        generation: 1,
        request_id: format!("send-{id}"),
        content: ChatContent::Text {
            text: "words".into(),
            images: vec![],
        },
        how: SubmitHow::Send,
        trust: None,
        stop_running: false,
        confirmed: None,
    }
}

pub(super) async fn submit(f: &Fixture, id: &str) -> Result<(), AgentsError> {
    let p = send(id);
    let paths = f.svc.paths.clone();
    f.write(id, move |tx, chat, task| {
        Ok(
            match submit::submit(tx, chat, task, &p, ChatFeatures::default(), &paths, true) {
                Ok(_) => Ok(()),
                Err(Refusal::Domain(error)) => Err(error),
                Err(Refusal::Sql(error)) => return Err(error),
            },
        )
    })
    .await
}

pub(super) async fn rest(f: &Fixture, id: &str) {
    f.write(id, |_, chat, task| {
        task.state = AgentState::Idle;
        chat.record.turn = None;
        chat.record.direct = None;
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn a_child_that_waits_keeps_its_seat() {
    let f = family().await;
    f.apply("a", vec![approval("ask", None, "run")]).await;
    let before = f.dump("c").await;
    let Err(AgentsError::SeatsFull { running, limit: 2 }) = submit(&f, "c").await else {
        panic!("third child was not refused");
    };
    assert_eq!(
        running.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert_eq!(
        serde_json::to_value(&running[0]).expect("seat")["generation"],
        1
    );
    assert_eq!(f.dump("c").await, before);
    assert!(f.write("p", |tx, _, _| again::partner(tx, "p")).await);
    rest(&f, "b").await;
    submit(&f, "c").await.expect("delegation off");
}

#[tokio::test]
async fn an_unknown_process_counts() {
    let f = family().await;
    f.write("a", |_, chat, _| {
        chat.record.process = ChatProcess::Unknown;
        Ok(())
    })
    .await;
    assert!(matches!(
        submit(&f, "c").await,
        Err(AgentsError::SeatsFull { .. })
    ));
}

#[tokio::test]
async fn a_child_of_closed_parents_is_free() {
    let f = family().await;
    f.apply("a", vec![started("turn")]).await;
    f.chat("next", AgentState::Running).await;
    f.write("p", |tx, _, task| {
        task.state = AgentState::Closed;
        tx.execute_batch(
            "INSERT INTO agents_delegation SELECT 'next',line,1,0,body FROM agents_delegation",
        )
    })
    .await;
    assert!(matches!(
        submit(&f, "c").await,
        Err(AgentsError::SeatsFull { .. })
    ));
    f.write("next", |_, _, task| {
        task.state = AgentState::Closed;
        Ok(())
    })
    .await;
    submit(&f, "c").await.expect("free");
}

#[tokio::test]
async fn a_put_off_reopening_waits() {
    let f = family().await;
    f.write("a", |_, chat, _| {
        chat.record = settings_tests::running();
        Ok(())
    })
    .await;
    f.apply("c", vec![started("other")]).await;
    let mut p =
        settings_tests::request("a", 0, settings_tests::set(SettingKey::Permission, "wide"));
    p.widen = true;
    let before = f.dump("a").await;
    for held in [false, true] {
        assert!(matches!(
            settings_tests::configure(&f, "a", p.clone(), held).await,
            Err(AgentsError::SeatsFull { .. })
        ));
        assert_eq!(f.dump("a").await, before);
    }
    f.write("a", |tx, chat, _| {
        chat.record.features = Some(ChatFeatures {
            compact: true,
            ..Default::default()
        });
        let compact = CompactChat {
            id: "a".into(),
            generation: 1,
        };
        assert!(matches!(
            compact::compact(tx, chat, &compact, true),
            Err(Refusal::Domain(AgentsError::SeatsFull { .. }))
        ));
        assert!(chat.record.compacting.is_none());
        Ok(())
    })
    .await;
    f.apply("a", vec![started("turn")]).await;
    settings_tests::configure(&f, "a", p, false)
        .await
        .expect("wait for the turn");
    asked(&f, "a", "later", SubmitHow::Queue).await;
    f.apply("a", vec![completed("turn")]).await;
    let next = async || {
        f.write("a", |tx, chat, task| decide(tx, chat, task, false))
            .await
    };
    assert!(matches!(next().await, Decided::Nothing));
    let row = f.row("a").await;
    assert_eq!(row.record.pending[0].shown.state, PendingState::Waiting);
    assert_eq!(queue(&f, "a").await.paused, Some(PauseReason::Seats));
    assert_eq!(row.generation, 1);
    rest(&f, "b").await;
    assert!(matches!(next().await, Decided::Nothing));
    changed(&f, "a", QueueChange::Resume)
        .await
        .expect("continue");
    // The forecast permits a retry, but a later write has no ticket of its own.
    assert!(
        f.write("a", |tx, chat, task| super::queue::retry(tx, chat, task))
            .await
    );
    assert!(matches!(next().await, Decided::Nothing));
    assert!(queue(&f, "a").await.reopening);
}

#[tokio::test]
async fn other_tasks_never_ask() {
    let f = Fixture::new();
    for n in 0..100 {
        let id = format!("plain-{n}");
        f.running(&id).await;
        let p = send(&id);
        let paths = f.svc.paths.clone();
        f.write(&id, move |tx, chat, task| {
            tx.prepare_cached(again::CHILD)?
                .reset_status(StatementStatus::Run);
            submit::submit(tx, chat, task, &p, ChatFeatures::default(), &paths, true)
                .expect("send");
            let Decided::Send(row) = decide(tx, chat, task, false)? else {
                panic!("did not send")
            };
            assert_eq!(row.id, p.request_id);
            assert_eq!(
                tx.prepare_cached(again::CHILD)?
                    .get_status(StatementStatus::Run),
                1
            );
            Ok(())
        })
        .await;
    }
}

pub(super) async fn counts(f: &Fixture) -> (u32, usize) {
    f.svc
        .db
        .read(|tx| {
            let used = tx.query_row("SELECT used FROM agents_lines WHERE line='l'", [], |r| {
                r.get(0)
            })?;
            Ok((used, seats::running(tx, "l", None)?.len()))
        })
        .await
        .expect("seat counts")
}

#[tokio::test]
async fn only_one_of_three_wakes_a_child() {
    let f = family().await;
    for id in ["a", "c"] {
        let dir = f.svc.paths.home.join(id);
        std::fs::create_dir(&dir).expect("work folder");
        f.write(id, move |_, chat, task| {
            task.workdir = dir.display().to_string();
            task.location = TaskLocation::Directory;
            task.project_id = None;
            task.worktree_path = None;
            task.profile = "synth".into();
            chat.record.tool = "synthetic".into();
            chat.record.process = ChatProcess::Off;
            Ok(())
        })
        .await;
    }
    asked(&f, "c", "reserved", SubmitHow::Queue).await;
    changed(&f, "c", QueueChange::Pause).await.expect("pause");
    let gate = f.svc.gate.stop(Fault::ReopenStored);
    let reopen = ReopenChat {
        id: "c".into(),
        generation: 1,
        stop_running: false,
        confirmed: None,
        trust: None,
        ask_again: false,
    };
    let resume = ChangeQueue {
        id: "c".into(),
        generation: 1,
        change: QueueChange::Resume,
        trust: None,
        stop_running: false,
        confirmed: None,
    };
    let svc = f.svc.clone();
    let window = tokio::spawn(async move { svc.reopen(reopen).await.map(|_| ()) });
    let svc = f.svc.clone();
    let retry = resume.clone();
    let button = tokio::spawn(async move { svc.change_queue(resume).await.map(|_| ()) });
    let sent = f.svc.submit(send("a")).await;
    gate.reached().await;
    assert_eq!(counts(&f).await, (3, 2));
    // If C won, its actor waits at the gate before it can refuse the stale second window.
    if sent.is_ok() {
        for result in [window.await.expect("window"), button.await.expect("button")] {
            assert!(
                matches!(result, Err(Fail::Domain(AgentsError::SeatsFull { .. }))),
                "{result:?}"
            );
        }
        assert_eq!(f.row("c").await.generation, 1);
        assert_eq!(queue(&f, "c").await.paused, Some(PauseReason::User));
        rest(&f, "b").await;
        f.svc.change_queue(retry).await.expect("resume after b");
        gate.reached().await;
        assert_eq!(counts(&f).await, (3, 2));
        gate.release();
    } else {
        assert!(
            matches!(sent, Err(Fail::Domain(AgentsError::SeatsFull { .. }))),
            "{sent:?}"
        );
        assert!(queue(&f, "a").await.items.is_empty());
        rest(&f, "b").await;
        f.svc.submit(send("a")).await.expect("send after b");
        gate.reached().await;
        assert_eq!(counts(&f).await, (3, 2));
        gate.release();
        let answers = [window.await.expect("window"), button.await.expect("button")];
        assert_eq!(answers.iter().filter(|r| r.is_ok()).count(), 1);
        assert!(
            answers
                .iter()
                .any(|r| matches!(r, Err(Fail::Domain(AgentsError::ChatChanged { .. }))))
        );
    }
}

#[tokio::test]
async fn a_resting_child_waits_for_the_folder() {
    let f = family().await;
    rest(&f, "b").await;
    editing(&f).await;
    check_folder(f).await;
}

pub(super) fn folder_seat(folder: String) -> seats::Body {
    let pair = StoredPair::new(
        DelegationPair {
            id: "t1".into(),
            name: "edit".into(),
            profile: "synth".into(),
            settings: Default::default(),
            place: PairPlace::Folder {
                path: folder.clone(),
            },
            shared: false,
            step: Rights::Edits,
            cap: Rights::Edits,
        },
        Seen {
            profile: "synth".into(),
            folder,
            folder_id: "folder".into(),
            settings: Default::default(),
            files: vec![],
        },
    );
    seats::Body {
        checkout: None,
        call: "1".into(),
        turn: "turn".into(),
        generation: 1,
        pair: "t1".into(),
        confirmed: pair,
    }
}

pub(super) async fn editing(f: &Fixture) {
    // Other workers need distinct, resolvable folders for an identity check.
    for id in ["a", "b", "c", "p"] {
        let dir = f.svc.paths.home.join(id);
        std::fs::create_dir_all(&dir).expect("folder");
        f.write(id, move |_, chat, task| {
            task.workdir = dir.display().to_string();
            chat.record.folder = task.workdir.clone();
            if id != "a" {
                chat.record.process = ChatProcess::Off;
            }
            Ok(())
        })
        .await;
    }
    let folder = f.task("a").await.workdir;
    let body = folder_seat(folder.clone());
    let stored = Stored {
        next: 2,
        pairs: vec![body.confirmed.clone()],
        refused: None,
    };
    f.write("p", move |tx, _, _| {
        tx.execute(
            "UPDATE agents_children SET body=?1 WHERE task='a'",
            [serde_json::to_string(&body).expect("seat")],
        )?;
        tx.execute(
            "UPDATE agents_delegation SET body=?1",
            [serde_json::to_string(&stored).expect("target")],
        )?;
        Ok(())
    })
    .await;
    f.chat("other", AgentState::Running).await;
    f.write("other", move |_, _, task| {
        task.title = "다른 일".into();
        task.workdir = format!("{folder}/sub");
        Ok(())
    })
    .await;
}

async fn check_folder(f: Fixture) {
    let Err(AgentsError::FolderShared { task }) = submit(&f, "a").await else {
        panic!("an overlapping worker should block edits");
    };
    assert_eq!(task.title, "다른 일");
    asked(&f, "a", "later", SubmitHow::Queue).await;
    assert_eq!(send_next(&f, "a").await, None);
    assert_eq!(queue(&f, "a").await.paused, Some(PauseReason::Folder));
    assert!(matches!(
        changed(&f, "a", QueueChange::Resume).await,
        Err(AgentsError::FolderShared { .. })
    ));
    rest(&f, "other").await;
    assert_eq!(send_next(&f, "a").await, None);
    let room = async || f.write("a", |tx, _, _| again::room(tx, "a")).await;
    room().await.expect("idle workers");
    f.apply("other", vec![started("another")]).await;
    f.write("p", |tx,_,_| tx.execute_batch("UPDATE agents_delegation SET body=json_set(body,'$.pairs[0].pair.shared',json('true'))")).await;
    room().await.expect("shared");
    f.write("p", |tx,_,task| {
        task.state = AgentState::Closed;
        tx.execute_batch("UPDATE agents_delegation SET body=json_set(body,'$.pairs[0].pair.shared',json('false'))")
    }).await;
    changed(&f, "a", QueueChange::Resume)
        .await
        .expect("parent closed");
    assert_eq!(send_next(&f, "a").await.as_deref(), Some("later"));
}
