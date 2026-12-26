//! Exercise the child and parent writes separately, including the gap between them.
use super::{
    again_tests::family,
    model::*,
    queue_tests::{asked, send_next},
};
use serde_json::json;

#[test]
fn a_stop_can_name_everything() {
    let what: InterruptWhat =
        serde_json::from_value(json!({"type":"everything"})).expect("everything");
    assert_eq!(
        serde_json::to_value(what).expect("write"),
        json!({"type":"everything"})
    );
}

#[tokio::test]
async fn the_user_goes_on_after_a_stop() {
    let f = family().await;
    asked(&f, "a", "waiting", SubmitHow::Queue).await;
    mark(&f, "a").await;
    assert_eq!(send_next(&f, "a").await, None);
    mark(&f, "a").await;
    asked(&f, "a", "new", SubmitHow::Send).await;
    assert_eq!(send_next(&f, "a").await.as_deref(), Some("new"));
    let pending = f
        .write("a", |tx, chat, _| {
            assert_eq!(chat.record.paused, Some(PauseReason::Interrupted));
            tx.query_row(
                "SELECT halt_ms FROM agents_children WHERE task='a'",
                [],
                |r| r.get::<_, Option<i64>>(0),
            )
        })
        .await;
    assert_eq!(pending, None);
}

use super::{
    apply_fixture::{approval, completed, event, started},
    fault::Fault,
    requests,
    requests_tests::{stop, turn},
    test_fixture::Fixture,
};
use crate::{
    AgentMode,
    delegation::{
        seats, seats_tests,
        stop::{self as stops, Halted},
    },
    state::AgentState,
};
use devbox_harness::adapter::{Command, Event};

async fn mark(f: &Fixture, id: &str) {
    let id = id.to_owned();
    f.svc
        .db
        .write(move |tx| tx.execute("UPDATE agents_children SET halt_ms=5 WHERE task=?1", [id]))
        .await
        .expect("mark");
}

async fn marks(f: &Fixture) -> Vec<String> {
    f.svc
        .db
        .read(|tx| {
            let mut stmt = tx.prepare(
                "SELECT task FROM agents_children WHERE halt_ms IS NOT NULL ORDER BY task",
            )?;
            stmt.query_map([], |row| row.get(0))?.collect()
        })
        .await
        .expect("pending")
}

#[tokio::test]
async fn stopping_a_parent_reaches_every_child() {
    let f = seats_tests::fixture().await;
    let gate = f.svc.gate.stop(Fault::ChildPrepare);
    let preparing = seats_tests::start(&f.svc, "p", 1)
        .await
        .expect("first")
        .task;
    gate.reached().await;
    for (n, id) in [
        (2, "working"),
        (3, "approval"),
        (4, "idle"),
        (5, "terminal"),
    ] {
        f.chat(id, AgentState::Idle).await;
        f.write(id, move |tx, chat, task| {
            task.delegated_by = Some("p".into());
            if id == "terminal" {
                task.mode = AgentMode::Cli;
                task.was_chat = true;
                task.state = AgentState::Running;
            }
            tx.execute(
                "INSERT INTO agents_children(parent,number,line,state,task,request,body)
                        VALUES ('p',?1,'p','bound',?2,?2,'{}')",
                rusqlite::params![n, chat.id],
            )?;
            Ok(())
        })
        .await;
    }
    f.apply("working", vec![started("t")]).await;
    f.apply(
        "approval",
        vec![started("t"), approval("r", Some("t"), "work")],
    )
    .await;
    let idle = f.dump("idle").await;
    let terminal = f.dump("terminal").await;
    let mut children = f
        .write("p", |tx, chat, _| {
            tx.execute_batch(
                "UPDATE agents_lines SET used=6;
            INSERT INTO agents_children(parent,number,line,state,request,body)
            VALUES ('p',6,'p','held','held','{}');",
            )?;
            stops::stop_with_children(tx, chat, 7)
        })
        .await;
    children.sort();
    let mut expected = vec![
        "approval".to_owned(),
        "working".to_owned(),
        preparing.clone(),
    ];
    expected.sort();
    assert_eq!(children, expected);
    assert_eq!(marks(&f).await, expected);
    let used = f
        .write("p", |tx, _, _| {
            tx.query_row(
                "SELECT used FROM agents_lines WHERE line='p' AND
        EXISTS (SELECT 1 FROM agents_children WHERE number=6 AND state='returned')",
                [],
                |r| r.get::<_, u32>(0),
            )
        })
        .await;
    assert_eq!(used, 5);
    for id in ["working", "approval"] {
        let sent = f
            .write(id, |tx, chat, _| requests::halt(tx, chat, true))
            .await;
        assert_eq!(sent, Some(Command::Interrupt { turn: "t".into() }));
        assert_eq!(
            f.write(id, |tx, chat, _| requests::halt(tx, chat, true))
                .await,
            None
        );
    }
    assert_eq!(
        f.svc.halt(&preparing).await.expect("preparing"),
        Halted::Stopping
    );
    let row = f.row(&preparing).await;
    assert_eq!(row.record.direct, None);
    assert_eq!(row.record.paused, Some(PauseReason::Interrupted));
    let view = f
        .svc
        .conversation(crate::GetAgent { id: preparing })
        .await
        .expect("prepared");
    assert_eq!(view.queue.items[0].state, InstructionState::Refused);
    assert_eq!(f.svc.halt("idle").await.expect("rest"), Halted::Resting);
    assert_eq!(
        f.svc.halt("terminal").await.expect("terminal"),
        Halted::Resting
    );
    assert_eq!(f.dump("idle").await, idle);
    assert_eq!(f.dump("terminal").await, terminal);
    gate.release();
}

#[tokio::test]
async fn a_deaf_child_stays_stopping() {
    let f = family().await;
    f.apply("a", vec![started("first")]).await;
    mark(&f, "a").await;
    let sent = f
        .write("a", |tx, chat, _| requests::halt(tx, chat, true))
        .await;
    assert!(matches!(sent, Some(Command::Interrupt { .. })));
    assert_eq!(marks(&f).await, ["a"]);
    assert_eq!(
        f.write("a", |tx, _, _| seats::running(tx, "l", None))
            .await
            .len(),
        2
    );
    f.apply("a", vec![completed("first")]).await;
    assert!(marks(&f).await.is_empty());
}

#[tokio::test]
async fn a_stop_waits_for_a_process_out_of_reach() {
    let f = family().await;
    f.apply("a", vec![started("first")]).await;
    mark(&f, "a").await;
    f.write("a", |tx, chat, _| {
        chat.record.process = ChatProcess::Unknown;
        assert_eq!(requests::halt(tx, chat, false)?, None);
        Ok(())
    })
    .await;
    assert_eq!(marks(&f).await, ["a"]);
    let command = f
        .write("a", |tx, chat, _| {
            chat.record.process = ChatProcess::On;
            requests::deferred(tx, chat)
        })
        .await;
    assert_eq!(
        command,
        Some(Command::Interrupt {
            turn: "first".into()
        })
    );
}

#[tokio::test]
async fn a_stop_catches_a_turn_on_its_way() {
    for accepted in [false, true] {
        let f = family().await;
        asked(&f, "a", "first", SubmitHow::Send).await;
        assert_eq!(send_next(&f, "a").await.as_deref(), Some("first"));
        if accepted {
            f.apply(
                "a",
                vec![event(Event::Accepted {
                    instruction: "first".into(),
                })],
            )
            .await;
        }
        assert_eq!(
            stop(&f, "a", InterruptWhat::Everything {})
                .await
                .expect("stop"),
            None
        );
        assert!(f.row("a").await.record.stopping.is_some());
        f.apply("a", vec![started("one")]).await;
        let command = f
            .write("a", |tx, chat, _| requests::deferred(tx, chat))
            .await;
        assert_eq!(command, Some(Command::Interrupt { turn: "one".into() }));
        assert_eq!(stop(&f, "a", turn("one")).await.expect("again"), None);
    }
}

#[tokio::test]
async fn a_turnless_finish_stops_before_selecting_the_next_reservation() {
    use super::settings_turn_tests::step;
    for accepted in [false, true] {
        let f = Fixture::new();
        f.running("a").await;
        asked(&f, "a", "A", SubmitHow::Send).await;
        assert_eq!(step(&f, vec![]).await, "send");
        stop(&f, "a", InterruptWhat::Everything {})
            .await
            .expect("stop");
        asked(&f, "a", "B", SubmitHow::Queue).await;
        if accepted {
            assert_eq!(
                step(
                    &f,
                    vec![event(Event::Accepted {
                        instruction: "A".into()
                    })]
                )
                .await,
                "nothing"
            );
        }
        assert_eq!(
            step(
                &f,
                vec![event(Event::Finished {
                    instruction: "A".into()
                })]
            )
            .await,
            "nothing"
        );
        let r = f.row("a").await.record;
        assert_eq!(r.stopping, None);
        assert_eq!(r.paused, Some(PauseReason::Interrupted));
        assert_eq!(f.instruction("B").await.state, InstructionState::Queued);
        asked(&f, "a", "new", SubmitHow::Send).await;
        assert_eq!(send_next(&f, "a").await.as_deref(), Some("new"));
        f.apply(
            "a",
            vec![
                event(Event::Accepted {
                    instruction: "new".into(),
                }),
                started("new"),
            ],
        )
        .await;
        assert!(
            f.write("a", |tx, chat, task| requests::due(tx, chat, task))
                .await
                .is_empty()
        );
        assert_eq!(step(&f, vec![completed("new")]).await, "nothing");
    }
}

// The optional field must work through the same wire shape as an older client.
#[tokio::test]
async fn reviewed_children_are_checked_before_any_stop() {
    let f = family().await;
    f.apply("p", vec![started("parent")]).await;
    f.write("b", |tx, _, task| {
        task.title = "Review the index".into();
        tx.execute("UPDATE agents_children SET body=json_set(body,'$.confirmed.pair.name','Review') WHERE task='b'", [])?;
        Ok(())
    }).await;
    let interrupt = |children: Vec<&str>| {
        let p: InterruptChat = serde_json::from_value(json!({
            "id": "p",
            "generation": 1,
            "what": {"type": "turn", "turn": "parent"},
            "children": children
        }))
        .expect("checked stop");
        f.write("p", move |tx, chat, _| {
            super::requests_tests::said_as(requests::interrupt(tx, chat, &p, true))
        })
    };
    let before = f.dump("p").await;
    let error = interrupt(vec![]).await.expect_err("b not confirmed");
    let crate::AgentsError::ChildrenChanged { running } = error else {
        panic!("expected the current children");
    };
    assert_eq!(running.len(), 1);
    assert_eq!(running[0].id, "b");
    assert_eq!(running[0].title, f.svc.get("b").await.expect("child").title);
    assert_eq!(f.dump("p").await, before);
    assert!(marks(&f).await.is_empty());
    interrupt(vec!["a", "b"]).await.expect("a finished");
    assert_eq!(marks(&f).await, vec!["b"]);
    let old = json!({"id":"p","generation":1,"what":{"type":"turn","turn":"parent"}});
    let legacy: InterruptChat = serde_json::from_value(old.clone()).expect("old stop");
    assert_eq!(serde_json::to_value(legacy).expect("old stop"), old);
}

#[tokio::test]
async fn only_colliding_stop_titles_get_their_child_numbers() {
    let f = family().await;
    for id in ["a", "b"] {
        f.write(id, |_, _, task| {
            task.state = AgentState::Running;
            task.title = "same".into();
            Ok(())
        })
        .await;
    }
    let tasks = f.write("p", |tx, _, _| stops::running(tx, "p")).await;
    let seats = f.write("p", |tx, _, _| seats::running(tx, "l", None)).await;
    assert_eq!(seats[0].title, tasks[0].title);
    assert_eq!(seats[1].title, tasks[1].title);
    assert_eq!(tasks[0].title, "same · 1번");
    assert_eq!(tasks[1].title, "same · 2번");
}

#[tokio::test]
async fn reviewed_direct_stop_is_announced_and_uses_the_stop_time() {
    use futures::FutureExt;
    let f = family().await;
    f.apply("a", vec![started("t")]).await;
    f.write("a", |_, _, task| {
        task.created_ms = 1;
        Ok(())
    })
    .await;
    let mut events = f.svc.hub.subscribe("agents.changed");
    stop(&f, "a", InterruptWhat::Everything {})
        .await
        .expect("direct");
    let row = f
        .svc
        .children(crate::GetAgent { id: "p".into() })
        .await
        .expect("direct stop time")
        .children
        .remove(0);
    assert_eq!(Some(row.since_ms), f.row("a").await.record.stopping);
    assert!(matches!(
        events.recv().now_or_never(),
        Some(Some(devbox_core::HubMessage::Event { .. }))
    ));
    mark(&f, "b").await;
    let other = f
        .svc
        .children(crate::GetAgent { id: "p".into() })
        .await
        .expect("parent stop time")
        .children
        .remove(1);
    assert_eq!(other.since_ms, 5);
}

#[tokio::test]
async fn a_seat_stop_is_bound_to_the_shown_turn_or_instruction() {
    let f = family().await;
    let snapshot = || {
        f.write("a", |tx, _, _| {
            let seats = seats::running(tx, "l", None)?;
            let seat = seats.iter().find(|s| s.id == "a").expect("seat");
            Ok(seat.stop.clone().expect("stop choice"))
        })
    };
    f.apply("a", vec![started("first")]).await;
    asked(&f, "a", "next", SubmitHow::Queue).await;
    let first = snapshot().await;
    f.apply("a", vec![completed("first")]).await;
    assert_eq!(send_next(&f, "a").await.as_deref(), Some("next"));
    let waiting = snapshot().await;
    f.apply(
        "a",
        vec![
            event(Event::Accepted {
                instruction: "next".into(),
            }),
            started("second"),
        ],
    )
    .await;
    let before = f.dump("a").await;
    for old in [first, waiting] {
        assert!(matches!(
            stop(&f, "a", old).await,
            Err(crate::AgentsError::TurnOver {})
        ));
        assert_eq!(f.dump("a").await, before);
    }
    assert!(marks(&f).await.is_empty());
    assert_eq!(
        stop(&f, "a", snapshot().await).await.expect("current"),
        Some(Command::Interrupt {
            turn: "second".into()
        })
    );
}

#[tokio::test]
async fn reviewed_stop_leaves_an_idle_childs_queue_alone() {
    let f = family().await;
    let before = f.dump("a").await;
    assert!(stop(&f, "a", InterruptWhat::Everything {}).await.is_err());
    assert_eq!(before, f.dump("a").await);
}
