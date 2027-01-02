//! Holding a conversation while its task ends, and the write that closes it.

use super::{
    apply_fixture::{approval, said, started},
    model::*,
    procs::of_task,
    store::{self as chats, InstructionRow},
    test_fixture::Fixture,
    work::{HeldChat, end_all},
};
use crate::{
    model::{AgentMode, AgentUsage, AgentsError, Tokens},
    service::Result,
    state::{AgentState, CloseHow},
    store,
};
use devbox_harness::{
    adapter::{ChatContent, TurnBy},
    client::own_uid,
};
use devbox_protocol::Fail;
use std::{future::Future, pin::pin, time::Duration};
use tokio::time::timeout;

/// Two conversations whose tools have ended.
async fn conversations() -> Fixture {
    let f = Fixture::new();
    f.svc.chats.connect(&f.svc);
    for id in ["a", "b"] {
        f.chat(id, AgentState::Idle).await;
        f.write(id, |_, chat, _| {
            chat.record.process = ChatProcess::Off;
            Ok(())
        })
        .await;
    }
    f
}

async fn hold(f: &Fixture, id: &str, confirmed: Option<&str>) -> Result<HeldChat> {
    let task = f.svc.get(id).await.expect("task");
    f.svc.hold_chat(&task, confirmed.is_some(), confirmed).await
}

/// The `state` of the refusal that names an open turn.
async fn shown(f: &Fixture, id: &str) -> String {
    match hold(f, id, None).await.err().expect("a turn is open") {
        Fail::Domain(AgentsError::WorkRunning {
            state,
            turn: true,
            total: 0,
            known: true,
            ..
        }) => state,
        other => panic!("{other:?}"),
    }
}

fn turn(by: TurnBy) -> Option<OpenTurn> {
    Some(OpenTurn {
        id: "t".into(),
        by,
        quiet: false,
        started_ms: 1,
    })
}

async fn paused(f: &Fixture, id: &str) -> Result<ChatQueue> {
    let request = ChangeQueue {
        id: id.into(),
        generation: 1,
        change: QueueChange::Pause,
        trust: None,
        stop_running: false,
        confirmed: None,
    };
    f.svc.change_queue(request).await
}

async fn waits<T>(asked: impl Future<Output = T>) -> bool {
    timeout(Duration::from_millis(200), asked).await.is_err()
}

const SOON: Duration = Duration::from_secs(10);

#[tokio::test]
async fn a_held_conversation_answers_once_it_is_let_go() {
    let f = conversations().await;
    let held = hold(&f, "a", None).await.expect("held");
    let mut asked = pin!(paused(&f, "a"));
    let mut second = pin!(hold(&f, "a", None));
    assert!(waits(&mut asked).await);
    assert!(waits(&mut second).await, "one holds it at a time");
    paused(&f, "b").await.expect("another is not held");
    f.svc
        .chats
        .stop("a")
        .await
        .expect("the holder ends the tool");
    drop(held);
    let answered = timeout(SOON, asked).await.expect("answered");
    answered.expect("done");
    let second = timeout(SOON, second).await.expect("held next");
    drop(second.expect("held"));
    f.svc.chats.stop("a").await.expect("and without a hold");
}

#[tokio::test]
async fn a_refused_or_cut_off_hold_lets_go() {
    let f = conversations().await;
    f.write("a", |_, chat, _| {
        chat.record.turn = turn(TurnBy::User);
        Ok(())
    })
    .await;
    let state = shown(&f, "a").await;
    let first = hold(&f, "a", Some(&state)).await.expect("held");
    // Nobody waits for this one any more when its turn comes.
    assert!(waits(hold(&f, "a", Some(&state))).await);
    drop(first);
    let answered = timeout(SOON, paused(&f, "a")).await.expect("answered");
    answered.expect("done");
}

#[tokio::test]
async fn round_two_independent_tool_turns_need_their_own_confirmation() {
    let f = conversations().await;
    f.write("a", |_, chat, _| {
        chat.record.turn = turn(TurnBy::Tool);
        Ok(())
    })
    .await;
    let first = shown(&f, "a").await;
    f.write("a", |_, chat, _| {
        chat.record.turn.as_mut().expect("turn").id = "second".into();
        Ok(())
    })
    .await;
    let Err(Fail::Domain(AgentsError::WorkRunning { state, .. })) =
        hold(&f, "a", Some(&first)).await
    else {
        panic!("an earlier tool turn cannot cover a new one");
    };
    assert_ne!(state, first);
    hold(&f, "a", Some(&state))
        .await
        .expect("fresh confirmation");
}

#[tokio::test]
async fn a_confirmation_covers_the_instruction_it_was_shown() {
    let f = conversations().await;
    let set = async |sends: u64, open: Option<OpenTurn>, awaiting: Option<&'static str>| {
        f.write("a", move |_, chat, _| {
            chat.record.sends = sends;
            chat.record.turn = open;
            chat.record.awaiting_turn = awaiting.map(str::to_owned);
            Ok(())
        })
        .await;
    };
    set(1, None, Some("one")).await;
    let on_its_way = shown(&f, "a").await;
    set(1, turn(TurnBy::User), None).await;
    let open = shown(&f, "a").await;
    set(1, turn(TurnBy::Tool), None).await;
    let without = shown(&f, "a").await;
    let covers = async |state: &str| hold(&f, "a", Some(state)).await.is_ok();
    // Instruction 1 cannot authorize the tool's independent turn.
    assert!(!covers(&on_its_way).await);
    assert!(!covers(&open).await);
    assert!(covers(&without).await);
    set(1, turn(TurnBy::User), None).await;
    assert!(covers(&on_its_way).await, "its turn has begun");
    assert!(!covers(&without).await, "it was not shown");
    for (next, awaiting) in [(turn(TurnBy::User), None), (None, Some("two"))] {
        set(2, next, awaiting).await;
        for state in [&on_its_way, &open, &without] {
            assert!(!covers(state).await, "{state}");
        }
    }
    for nothing in ["", "1", "2:1"] {
        assert!(!covers(nothing).await, "{nothing}");
    }
    let task = f.svc.get("a").await.expect("task");
    let bare = f.svc.hold_chat(&task, true, None).await;
    assert!(bare.is_err(), "a yes to nothing in particular");
    set(2, None, None).await;
    assert!(covers("").await, "nothing runs");
}

mod jobs;

#[tokio::test]
async fn a_confirmation_is_bound_to_the_task_and_its_open_requests() {
    let f = conversations().await;
    for id in ["a", "b"] {
        f.apply(id, vec![started("turn")]).await;
    }
    let state = shown(&f, "a").await;
    assert!(hold(&f, "b", Some(&state)).await.is_err());
    let held = hold(&f, "a", Some(&state)).await.expect("held");
    f.apply("a", vec![approval("new", Some("turn"), "test")])
        .await;
    let task = f.task("a").await;
    assert!(matches!(
        f.svc.look_again(&held, &task).await,
        Err(Fail::Domain(AgentsError::WorkRunning { .. }))
    ));
    assert!(matches!(
        f.svc.chats.stop("a").await,
        Err(Fail::Domain(AgentsError::WorkRunning { .. }))
    ));
    assert!(f.row("a").await.record.turn.is_some());
}

#[tokio::test]
async fn a_confirmation_does_not_pass_when_nothing_was_read() {
    let f = conversations().await;
    let sql = async |sql: &'static str| {
        let written = f.svc.db.write(move |tx| tx.execute_batch(sql)).await;
        written.expect("owned write");
    };
    let first = hold(&f, "a", None).await.expect("held");
    let mut next = pin!(hold(&f, "a", Some("1:")));
    assert!(waits(&mut next).await);
    sql("ALTER TABLE agents_instructions RENAME TO away").await;
    drop(first);
    // What was confirmed may not be what runs now, so it is named again.
    let refused = next.await.err();
    assert!(
        matches!(
            refused,
            Some(Fail::Domain(AgentsError::WorkRunning { known: false, .. }))
        ),
        "{refused:?}"
    );
    // One that was read and makes no sense never will: it must still be possible to end it.
    sql("ALTER TABLE away RENAME TO agents_instructions; UPDATE agents_chats SET body='{'").await;
    let task = f.svc.get("a").await.expect("task");
    let state = f.svc.still_running(&task).await.state;
    hold(&f, "a", Some(&state)).await.expect("confirmed");
}

#[tokio::test]
async fn a_task_closed_under_its_hold_takes_nothing_more() {
    let f = conversations().await;
    let held = hold(&f, "a", None).await.expect("held");
    let mut asked = pin!(paused(&f, "a"));
    assert!(waits(&mut asked).await);
    close(&f, "a").await;
    drop(held);
    let refused = timeout(SOON, asked).await.expect("answered");
    let refused = refused.expect_err("closed");
    assert!(
        matches!(&refused, Fail::Domain(AgentsError::BadState { state }) if state == "closed"),
        "{refused:?}"
    );
}

async fn close(f: &Fixture, id: &str) {
    let usage = AgentUsage {
        tokens: None,
        truncated: false,
    };
    let closed = f.svc.close_task(id, CloseHow::Ended, usage, |_, _| Ok(()));
    closed.await.expect("closed");
}

#[tokio::test]
async fn closing_takes_back_what_waits() {
    let f = conversations().await;
    let queued = [
        ("waits", InstructionState::Queued),
        ("went", InstructionState::Accepted),
        ("lost", InstructionState::Unknown),
    ];
    for id in ["a", "b"] {
        f.write(id, move |tx, chat, _| {
            for (place, (name, state)) in (1..).zip(queued) {
                let row = InstructionRow {
                    id: format!("{id}-{name}"),
                    place,
                    state,
                    version: 1,
                    hash: "hash".into(),
                    stored: Some(StoredInstruction {
                        by_parent: false,
                        content: ChatContent::Text {
                            text: "go".into(),
                            images: vec![],
                        },
                        reason: None,
                        at_ms: 1,
                        in_tool: false,
                        sent_with: None,
                        sent_ms: None,
                    }),
                };
                chats::put_instruction(tx, chat, &row)?;
            }
            Ok(())
        })
        .await;
    }
    // Neither the conversation nor the instructions can be read.
    let broken = f.svc.db.write(|tx| {
        tx.execute_batch(
            "UPDATE agents_chats SET body='{'; UPDATE agents_instructions SET body='{'",
        )
    });
    broken.await.expect("owned write");
    close(&f, "a").await;
    let read = f.svc.db.read(|tx| {
        let mut rows = tx.prepare("SELECT id||':'||state FROM agents_instructions ORDER BY id")?;
        let rows = rows.query_map([], |row| row.get(0))?;
        rows.collect::<rusqlite::Result<Vec<String>>>()
    });
    assert_eq!(
        read.await.expect("rows"),
        [
            "a-lost:unknown",
            "a-waits:withdrawn",
            "a-went:accepted",
            "b-lost:unknown",
            "b-waits:queued",
            "b-went:accepted"
        ]
    );
    let task = f.svc.get("a").await.expect("task");
    let chat = task.chat.expect("summary");
    assert_eq!((chat.waiting, chat.unknown), (0, true));
}

#[tokio::test]
async fn a_command_line_task_is_not_held() {
    let f = Fixture::new();
    let mut task = super::test_fixture::task("c", "cli", AgentState::Running);
    task.mode = AgentMode::Cli;
    let row = task.clone();
    let stored = f.svc.db.write(move |tx| store::put(tx, &row));
    stored.await.expect("owned write");
    // It has no actor to ask, and nothing of it is looked at.
    for confirmed in [None, Some("x")] {
        let held = f.svc.hold_chat(&task, confirmed.is_some(), confirmed).await;
        let held = held.expect("nothing to do");
        let again = f.svc.look_again(&held, &task).await;
        again.expect("nor again");
    }
}

#[tokio::test]
async fn nothing_runs_in_a_closed_conversation() {
    let f = conversations().await;
    for id in ["a", "b"] {
        // Its host stayed when it was told to end.
        f.write(id, |_, chat, _| {
            chat.record.process = ChatProcess::Unknown;
            Ok(())
        })
        .await;
    }
    let broken = "UPDATE agents_chats SET body='{' WHERE id='b'";
    let broken = f.svc.db.write(move |tx| tx.execute_batch(broken));
    broken.await.expect("owned write");
    let before = f.row("a").await.record;
    for id in ["a", "b"] {
        close(&f, id).await;
        let task = f.svc.get(id).await.expect("task");
        assert_eq!(task.chat.expect("summary").process, ChatProcess::Off);
    }
    let after = f.row("a").await.record;
    assert_eq!(after.process, ChatProcess::Off);
    assert_eq!(after.head, before.head + 1);
}

/// Its host stayed when it was told to end, in the middle of a turn.
#[tokio::test]
async fn a_closed_conversation_keeps_nothing_open() {
    let f = conversations().await;
    f.write("a", |_, chat, _| {
        chat.record.process = ChatProcess::On;
        chat.record.started = true;
        chat.record.untold = Some(("t0".into(), 1));
        Ok(())
    })
    .await;
    f.instruct("a", "sent", InstructionState::Sending).await;
    f.instruct("a", "waits", InstructionState::Queued).await;
    let open = vec![
        started("t"),
        said("answer", "t", true, "half"),
        approval("request", Some("t"), "rm"),
    ];
    f.apply("a", open).await;
    f.write("a", |_, chat, _| {
        chat.record.process = ChatProcess::Unknown;
        Ok(())
    })
    .await;
    close(&f, "a").await;
    let task = f.svc.get("a").await.expect("task");
    assert_eq!(task.state, AgentState::Closed);
    assert_eq!(task.attention, None, "nothing is told of it");
    let summary = task.chat.expect("summary");
    assert_eq!((summary.waiting, summary.unknown), (0, true));
    let row = f.row("a").await;
    assert_eq!(row.record.process, ChatProcess::Off);
    assert_eq!((row.record.turn, row.record.awaiting_turn), (None, None));
    assert_eq!(row.record.untold, None);
    let read = f.svc.db.read(|tx| Ok(chats::open_items(tx, "a")?.len()));
    assert_eq!(read.await.expect("items"), 0);
}

/// The process ignores SIGTERM too.
#[tokio::test]
async fn what_was_found_is_ended_when_the_next_list_fails() {
    let root = tempfile::tempdir().expect("private proc tree");
    let id = uuid::Uuid::new_v4().simple().to_string();
    // No exec after the ready byte: /proc/<pid>/environ can be empty during exec.
    let mut child = std::process::Command::new("/usr/bin/python3")
        .args([
            "-IS",
            "-c",
            "import signal, time; signal.signal(signal.SIGTERM, signal.SIG_IGN); \
             print(flush=True); time.sleep(300)",
        ])
        .env("DEVBOX_AGENT_ID", &id)
        .env("DEVBOX_INSTANCE", "test-a")
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("child");
    let mut ready = [0];
    let mut told = child.stdout.take().expect("output");
    std::io::Read::read_exact(&mut told, &mut ready).expect("the trap is set");
    // Only this child's files matter. Another test may be starting or ending its own processes.
    let pid = child.id().to_string();
    let found = std::os::unix::fs::symlink(format!("/proc/{pid}"), root.path().join(pid))
        .and_then(|()| of_task(root.path(), "test-a", &id, own_uid()));
    let ended = match found {
        Ok(found) if found.procs.len() == 1 => {
            let list = || async { Err(Fail::Internal("no list".into())) };
            end_all(found.procs, list).await
        }
        Ok(_) => Err(Fail::Internal("the child was not found".into())),
        Err(error) => Err(Fail::Internal(error.to_string())),
    };
    let status = child.try_wait().expect("child");
    if status.is_none() {
        let _ = child.kill();
        child.wait().expect("cleanup");
    }
    ended.expect("ended");
    let status = status.expect("end_all killed the child before cleanup");
    assert_eq!(
        std::os::unix::process::ExitStatusExt::signal(&status),
        Some(9)
    );
}

#[tokio::test]
async fn what_is_on_its_way_is_a_turn_and_what_is_not_read_is_not_known() {
    let sending = "INSERT INTO agents_instructions(id,chat,place,state,version,hash,body) \
                   VALUES('i','a',1,'sending',1,'h','{}')";
    let cases = [
        ("", (false, true)),
        (
            "UPDATE agents_chats SET body=json_set(body,'$.awaitingTurn','i')",
            (true, true),
        ),
        (sending, (true, true)),
        (
            "UPDATE agents_chats SET body=json_set(body,'$.process','unknown')",
            (false, false),
        ),
        ("UPDATE agents_chats SET body='{'", (false, false)),
        ("ALTER TABLE agents_chats RENAME TO held", (false, false)),
    ];
    for (sql, expected) in cases {
        let f = conversations().await;
        let done = f.svc.db.write(move |tx| tx.execute_batch(sql));
        done.await.expect("owned write");
        let task = f.svc.get("a").await.expect("task");
        let left = f.svc.still_running(&task).await;
        assert_eq!((left.turn, left.known), expected, "{sql}");
        assert_eq!((left.items.len(), left.total), (0, 0), "{sql}");
    }
}

#[tokio::test]
async fn the_tokens_of_a_conversation_are_those_its_tool_told() {
    let f = conversations().await;
    let told = Tokens {
        input: 5,
        output: 7,
        cache_read: 0,
        reported_cost_nano_usd: None,
        cache_write: 0,
    };
    let tokens = told.clone();
    f.write("a", move |_, _, task| {
        task.tokens = Some(tokens);
        Ok(())
    })
    .await;
    let usage = f.svc.usage("a").await.expect("usage");
    assert_eq!((usage.tokens, usage.truncated), (Some(told), false));
}

#[tokio::test]
async fn old_features_keep_current_static_rules_for_new_work() {
    use super::apply_fixture::event;
    use devbox_harness::adapter::{ChatWork, Event};
    let f = Fixture::new();
    f.running("a").await;
    f.write("a", |_, chat, _| {
        chat.record.tool = "claude".into();
        chat.record.features = Some(
            serde_json::from_str(r#"{"steer":false,"compact":true,"work":true,"slashText":false}"#)
                .expect("old features"),
        );
        Ok(())
    })
    .await;
    for subagent in [true, false] {
        let work = ChatWork {
            id: "t".into(),
            command: "task".into(),
            turn: None,
            process: !subagent,
            can_cancel: None,
            subagent,
        };
        f.apply("a", vec![event(Event::Work(Some(vec![work])))])
            .await;
        let shown = f
            .svc
            .conversation(crate::model::GetAgent { id: "a".into() })
            .await
            .expect("conversation");
        let active = shown.work.expect("reported").iter().any(|w| w.subagent);
        assert_eq!(shown.features.stops_subagents && active, subagent);
        assert!(shown.features.slash_text);
        assert!(!shown.features.steer);
    }
}

#[test]
fn an_old_probe_cannot_turn_on_a_subagent_warning_for_acp() {
    for tool in ["opencode", "antigravity", "pi", "omp", "registered:mine"] {
        let record = super::model::ChatRecord {
            tool: tool.into(),
            features: Some(devbox_harness::adapter::ChatFeatures {
                stops_subagents: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        let shown = super::conversation::features_of(&record);
        assert!(!shown.stops_subagents, "{tool}");
        assert!(shown.slash_text, "{tool}");
    }
}
