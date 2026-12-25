//! When a stop of the reservations is over without [계속].

use super::apply::Change;
use super::apply_fixture::*;
use super::model::*;
use super::queue_tests::*;
use super::requests_tests::{stop, turn};
use super::test_fixture::Fixture;
use crate::state::AgentState;
use devbox_harness::adapter::{Event, TurnEnd};

fn accepted(instruction: &str) -> Change {
    event(Event::Accepted {
        instruction: instruction.into(),
    })
}

fn refused(instruction: &str) -> Change {
    event(Event::Refused {
        instruction: instruction.into(),
        message: "no".into(),
    })
}

async fn steer(f: &Fixture, id: &str, request: &str) {
    asked(f, id, request, SubmitHow::Steer { turn: "t1".into() }).await;
}

async fn remove(f: &Fixture, id: &str, instruction: &str) {
    let remove = QueueChange::Remove {
        instruction: instruction.into(),
        version: 1,
    };
    changed(f, id, remove).await.expect("removed");
}

async fn paused(f: &Fixture, id: &str) -> Option<PauseReason> {
    queue(f, id).await.paused
}

/// What the user types goes out, and what is reserved during its answer goes out after it.
async fn goes_on(f: &Fixture, id: &str) {
    let (typed, later) = (format!("{id}-typed"), format!("{id}-later"));
    asked(f, id, &typed, SubmitHow::Send).await;
    assert_eq!(send_next(f, id).await.as_ref(), Some(&typed), "{id}");
    f.apply(id, vec![accepted(&typed), started("t9")]).await;
    asked(f, id, &later, SubmitHow::Queue).await;
    f.apply(id, vec![completed("t9")]).await;
    assert_eq!(send_next(f, id).await, Some(later), "{id}");
}

/// Made-up OpenCode lines: the prompt ends before the reply to the steer arrives.
#[tokio::test]
async fn a_steering_reply_after_its_turn_leaves_the_next_instruction_free() {
    use devbox_harness::adapter::{
        Adapter, ChatContent, Command, Input, Open, Step, Stream, Tool, opencode::OpenCode,
    };
    use serde_json::{Value, json};

    fn reply(tool: &mut dyn Adapter, step: Step, result: Value) -> Step {
        let request: Value = serde_json::from_slice(&step.writes[0].bytes).expect("request");
        let line = json!({"id": request["id"], "result": result}).to_string();
        tool.step(Input::Line {
            stream: Stream::Out,
            bytes: line.as_bytes(),
        })
    }

    let f = Fixture::new();
    f.running("a").await;
    let mut adapter = OpenCode.open(Open {
        generation: 1,
        folder: "/w".into(),
        ..Default::default()
    });
    let tool = adapter.as_mut();
    let init = tool.step(Input::Started);
    tool.step(Input::Wrote(init.writes[0].id));
    let ready = json!({"protocolVersion": 1, "agentInfo": {"version": "9.0.0"},
                       "_meta": {"steering": {"supported": true}}});
    let new = reply(tool, init, ready);
    tool.step(Input::Wrote(new.writes[0].id));
    reply(tool, new, json!({"sessionId": "n1"}));

    let text = |s: &str| ChatContent::Text {
        text: s.into(),
        images: vec![],
    };
    asked(&f, "a", "first", SubmitHow::Send).await;
    let first = send_next(&f, "a").await.expect("first");
    let prompt = tool.step(Input::Do(Command::Instruct {
        id: first,
        content: text("first"),
        images: vec![],
        settings: Default::default(),
    }));
    let wrote = tool.step(Input::Wrote(prompt.writes[0].id));
    f.apply("a", wrote.events.into_iter().map(event).collect())
        .await;
    let turn = f.row("a").await.record.turn.expect("turn").id;
    asked(&f, "a", "more", SubmitHow::Steer { turn: turn.clone() }).await;
    let steer = tool.step(Input::Do(Command::Steer {
        id: "more".into(),
        turn,
        content: text("more"),
    }));
    tool.step(Input::Wrote(steer.writes[0].id));
    for (step, result) in [
        (prompt, json!({"stopReason": "end_turn"})),
        (steer, json!({"outcome": "injected"})),
    ] {
        let events = reply(tool, step, result).events;
        f.apply("a", events.into_iter().map(event).collect()).await;
    }
    assert_eq!(f.row("a").await.record.awaiting_turn, None);
    assert!(queue(&f, "a").await.items.is_empty());
    goes_on(&f, "a").await;
}

#[tokio::test]
async fn a_corrected_instruction_leaves_no_stop_behind() {
    let f = Fixture::new();
    for (id, back) in [
        ("refused", refused as fn(&str) -> Change),
        ("returned", returned),
    ] {
        answering(&f, id, false).await;
        let first = format!("{id}-first");
        steer(&f, id, &first).await;
        f.apply(id, vec![back(&first), completed("t1")]).await;
        assert_eq!(paused(&f, id).await, Some(PauseReason::Returned), "{id}");
        remove(&f, id, &first).await;
        assert_eq!(paused(&f, id).await, None, "{id}");
        goes_on(&f, id).await;
    }
}

#[tokio::test]
async fn a_stop_is_over_with_its_last_reservation() {
    let f = Fixture::new();
    answering(&f, "a", true).await;
    asked(&f, "a", "second", SubmitHow::Queue).await;
    stop(&f, "a", turn("t1")).await.expect("stop");
    f.apply("a", vec![ended("t1", TurnEnd::Interrupted)]).await;
    remove(&f, "a", "a-a").await;
    assert_eq!(paused(&f, "a").await, Some(PauseReason::Interrupted));
    remove(&f, "a", "second").await;
    assert_eq!(paused(&f, "a").await, None);
    goes_on(&f, "a").await;
}

#[tokio::test]
async fn a_stop_is_over_once_the_last_delivery_is_settled() {
    let f = Fixture::new();
    for delivered in [false, true] {
        let id = format!("settled-{delivered}");
        answering(&f, &id, true).await;
        let lost = format!("{id}-lost");
        steer(&f, &id, &lost).await;
        f.apply(&id, vec![ended("t1", TurnEnd::Interrupted)]).await;
        remove(&f, &id, &format!("{id}-a")).await;
        assert_eq!(paused(&f, &id).await, Some(PauseReason::Unknown), "{id}");
        let settle = QueueChange::Settle {
            instruction: lost,
            delivered,
        };
        changed(&f, &id, settle).await.expect("settled");
        assert_eq!(paused(&f, &id).await, None, "{id}");
        goes_on(&f, &id).await;
    }
}

/// The reservation was deleted while another instruction was on its way or not confirmed.
#[tokio::test]
async fn a_stop_is_over_once_the_last_instruction_is_taken() {
    let f = Fixture::new();
    answering(&f, "sent", true).await;
    f.apply("sent", vec![ended("t1", TurnEnd::Interrupted)])
        .await;
    asked(&f, "sent", "typed", SubmitHow::Send).await;
    assert_eq!(send_next(&f, "sent").await.as_deref(), Some("typed"));

    answering(&f, "late", true).await;
    steer(&f, "late", "word").await;
    f.apply("late", vec![ended("t1", TurnEnd::Interrupted)])
        .await;

    for (id, last) in [("sent", "typed"), ("late", "word")] {
        remove(&f, id, &format!("{id}-a")).await;
        let stored = f.row(id).await.record.paused;
        assert_eq!(stored, Some(PauseReason::Interrupted), "{id}");
        let turn = format!("{id}-turn");
        f.apply(id, vec![accepted(last), started(&turn), completed(&turn)])
            .await;
        assert_eq!(paused(&f, id).await, None, "{id}");
        goes_on(&f, id).await;
    }
}

#[tokio::test]
async fn the_folders_question_and_the_users_own_stop_stay() {
    let f = Fixture::new();
    for (id, reason) in [("trust", PauseReason::Trust), ("user", PauseReason::User)] {
        answering(&f, id, true).await;
        f.write(id, move |_, chat, _| {
            super::queue::stop(&mut chat.record, reason);
            Ok(())
        })
        .await;
        f.apply(id, vec![completed("t1")]).await;
        remove(&f, id, &format!("{id}-a")).await;
        assert_eq!(paused(&f, id).await, Some(reason), "{id}");
        // Neither does what the user types past it.
        let typed = format!("{id}-typed");
        asked(&f, id, &typed, SubmitHow::Send).await;
        assert_eq!(send_next(&f, id).await.as_ref(), Some(&typed), "{id}");
        f.apply(id, vec![accepted(&typed)]).await;
        assert_eq!(paused(&f, id).await, Some(reason), "{id}");
    }
}

#[tokio::test]
async fn a_stop_that_was_not_stored_is_made_before_anything_else() {
    const ID: &str = "a";
    let f = Fixture::new();
    f.chat(ID, AgentState::Idle).await;
    asked(&f, ID, "waits", SubmitHow::Queue).await;
    f.write(ID, |_, chat, _| {
        chat.record.process = ChatProcess::Off;
        Ok(())
    })
    .await;
    f.svc.chats.connect(&f.svc);
    execute(
        &f,
        "CREATE TRIGGER held BEFORE UPDATE ON agents_chats BEGIN SELECT RAISE(ABORT,'held'); END",
    )
    .await;
    let remove = || ChangeQueue {
        id: ID.into(),
        generation: 1,
        change: QueueChange::Remove {
            instruction: "none".into(),
            version: 1,
        },
        trust: None,
        stop_running: false,
        confirmed: None,
    };
    f.svc.change_queue(remove()).await.expect_err("not stored");
    execute(&f, "DROP TRIGGER held").await;
    f.svc.change_queue(remove()).await.expect_err("no such one");
    assert_eq!(f.row(ID).await.record.paused, Some(PauseReason::Restarted));
}

async fn execute(f: &Fixture, sql: &'static str) {
    let run = f.svc.db.write(move |tx| tx.execute_batch(sql));
    run.await.expect("owned write");
}
