//! A child stays marked until the tool settles, even after its last write.
use super::*;
use crate::{
    chat::{apply_fixture::record, requests_tests::choice},
    delegation::{seats, stop},
    service::now_ms,
    state::AgentState,
};
use devbox_harness::{
    model::{ChatItemBody, NoticeCode},
    wire::Entry,
};
use tokio::time::{advance, pause, resume as resume_clock};

async fn wait_for_stop(actor: &mut Actor) {
    pause();
    advance(Duration::from_secs(31)).await;
    resume_clock();
    actor.due().await;
}

async fn pending(f: &Fixture) -> bool {
    f.write("a", |tx, _, _| stop::pending(tx, "a")).await
}

async fn question(host: &Host, actor: &mut Actor, turn: Option<&str>) {
    let body = json!({"kind":"request","id":"r","ask":{"type":"permission","action":"command","subject":"build"},
        "answers":["allowOnce","refuse","refuseAndStop"],"complete":true,"state":{"type":"open"}});
    let item = json!({"key":"r","turn":turn,"open":true,"body":body});
    says(host, actor, 1, "item", &item.to_string()).await;
}

async fn marked(f: &Fixture, actor: &mut Actor) {
    f.write("p", |tx, chat, _| {
        stop::stop_with_children(tx, chat, now_ms())
    })
    .await;
    assert!(pending(f).await);
    halt(actor).await;
}

async fn unclosed(turn: bool) {
    let (f, mut actor, mut host) = live().await;
    if turn {
        f.apply("a", vec![started("t")]).await;
    }
    question(&host, &mut actor, None).await;
    marked(&f, &mut actor).await;
    if turn {
        assert_eq!(next(&mut host).await["type"], "interrupt");
        actor
            .records(Some(record(2, Entry::Wrote { id: 1 }, "")))
            .await;
    }
    assert_eq!(next(&mut host).await["answer"]["choice"], "refuse");
    let id = if turn { 2 } else { 1 };
    actor
        .records(Some(record(id + 1, Entry::Wrote { id }, "")))
        .await;
    if turn {
        says(
            &host,
            &mut actor,
            4,
            "turnEnded",
            r#"{"turn":"t","end":{"type":"interrupted"}}"#,
        )
        .await;
    }
    assert!(matches!(
        request(&f, "a", "r").await.1.state,
        RequestState::Answering { .. }
    ));
    assert!(pending(&f).await);
    let deadline = actor
        .link
        .as_ref()
        .expect("connected")
        .deadline()
        .expect("stop deadline");
    assert!(deadline > tokio::time::Instant::now() + Duration::from_secs(20));
    wait_for_stop(&mut actor).await;
    assert!(actor.link.is_none());
    let close = host.lines.recv().await.expect("tool closed");
    assert!(close.contains("\"close\""));
    assert_eq!(request(&f, "a", "r").await.1.state, RequestState::Gone);
    assert_eq!(f.row("a").await.record.process, ChatProcess::Off);
    assert_eq!(f.task("a").await.state, AgentState::Idle);
    assert!(!pending(&f).await);
    assert!(!f.write("a", |tx, _, _| seats::busy(tx, "a")).await);
}

#[tokio::test]
async fn an_unclosed_written_refusal_ends_the_tool() {
    unclosed(false).await;
}

#[tokio::test]
async fn an_unclosed_written_refusal_outlasts_the_interrupted_turn() {
    unclosed(true).await;
}

#[tokio::test]
async fn a_deaf_turn_ends_as_interrupted_and_the_reservation_waits() {
    let (f, mut actor, mut host) = live().await;
    f.apply("a", vec![started("t")]).await;
    asked(&f, "a", "later", SubmitHow::Queue).await;
    marked(&f, &mut actor).await;
    assert_eq!(next(&mut host).await["type"], "interrupt");
    actor
        .records(Some(record(1, Entry::Wrote { id: 1 }, "")))
        .await;
    wait_for_stop(&mut actor).await;
    let row = f.row("a").await.record;
    assert_eq!(row.process, ChatProcess::Off);
    assert!(row.turn.is_none() && row.failure.is_none());
    assert_eq!(row.paused, Some(PauseReason::Interrupted));
    assert_eq!(f.instruction("later").await.state, InstructionState::Queued);
    assert!(f.items("a").await.iter().any(|row| matches!(
        row.body,
        ChatItemBody::Notice {
            code: NoticeCode::TurnStopped,
            ..
        }
    )));
    assert!(!pending(&f).await);
}

#[tokio::test]
async fn an_unmarked_conversation_keeps_its_open_request() {
    let (f, mut actor, mut host) = live().await;
    question(&host, &mut actor, None).await;
    wait_for_stop(&mut actor).await;
    assert_eq!(request(&f, "a", "r").await.1.state, RequestState::Open);
    assert_eq!(f.row("a").await.record.process, ChatProcess::On);
    assert!(host.lines.try_recv().is_err());
}

#[tokio::test]
async fn a_settled_child_keeps_the_tool_and_its_next_turn() {
    let (f, mut actor, mut host) = live().await;
    question(&host, &mut actor, None).await;
    marked(&f, &mut actor).await;
    assert_eq!(next(&mut host).await["answer"]["choice"], "refuse");
    says(&host, &mut actor, 2, "requestClosed", r#"{"request":"r"}"#).await;
    assert!(!pending(&f).await);
    send_now(&mut actor, send("a")).await;
    assert_eq!(next(&mut host).await["id"], "send-a");
    says(
        &host,
        &mut actor,
        3,
        "turnStarted",
        r#"{"turn":"new","by":"user","quiet":false}"#,
    )
    .await;
    wait_for_stop(&mut actor).await;
    let r = f.row("a").await.record;
    assert_eq!(r.process, ChatProcess::On);
    assert_eq!(r.turn.expect("still open").id, "new");
    assert!(host.lines.try_recv().is_err());
}

#[tokio::test]
async fn a_failed_card_stop_cannot_consume_the_first_parent_halt() {
    let (f, mut actor, mut host) = live().await;
    f.apply("a", vec![started("t")]).await;
    question(&host, &mut actor, Some("t")).await;
    let p = RespondRequest {
        id: "a".into(),
        generation: 1,
        request: "r".into(),
        shown: request(&f, "a", "r").await.1.shown(),
        answer: choice(ChatChoice::RefuseAndStop),
    };
    actor.asked(Ask::respond(p)).await.expect("answered");
    assert_eq!(next(&mut host).await["type"], "answer");
    says(&host, &mut actor, 2, "requestClosed", r#"{"request":"r"}"#).await;
    says(&host, &mut actor, 3, "interruptFailed", r#"{"turn":"t"}"#).await;
    marked(&f, &mut actor).await;
    halt(&mut actor).await;
    assert_eq!(f.row("a").await.record.sent_write, 2);
    assert_eq!(
        next(&mut host).await,
        json!({"type":"interrupt","turn":"t"})
    );
}

#[tokio::test]
async fn a_delayed_card_failure_leaves_the_unwritten_explicit_interrupt_to_retry() {
    use super::super::{idle_tests::conversation, link::Replay};
    use crate::chat::apply::Change;
    let f = Fixture::new();
    let (mut actor, _sender, _) = conversation(&f, |_| ()).await;
    let mut host = hosted(&f, &mut actor, true, true).await;
    f.apply("a", vec![started("t")]).await;
    question(&host, &mut actor, Some("t")).await;
    let p = RespondRequest {
        id: "a".into(),
        generation: 1,
        request: "r".into(),
        shown: request(&f, "a", "r").await.1.shown(),
        answer: choice(ChatChoice::RefuseAndStop),
    };
    actor.asked(Ask::respond(p)).await.expect("answered");
    assert_eq!(next(&mut host).await["type"], "answer");
    actor
        .records(Some(record(2, Entry::Wrote { id: 1 }, "")))
        .await;
    says(&host, &mut actor, 3, "requestClosed", r#"{"request":"r"}"#).await;
    everything(&mut actor, 1).await.expect("explicit stop");
    assert_eq!(next(&mut host).await["type"], "interrupt");
    let link = actor.link.as_mut().expect("connected");
    link.changes.push(Change::Event {
        at_ms: 7,
        event: devbox_harness::adapter::Event::CardStopFailed {
            turn: "t".into(),
            request: "r".into(),
        },
    });
    link.replay = Some(Replay {
        next_seq: 4,
        last_write: 1,
        sent: 2,
        held: vec![],
    });
    actor.caught_up().await;
    let record = f.row("a").await.record;
    assert!(record.interrupting && record.stop_answers.is_empty());
    assert_eq!(record.sent_write, 3);
    assert_eq!(
        next(&mut host).await,
        json!({"type":"interrupt","turn":"t"})
    );
}

#[tokio::test]
async fn a_held_steer_without_a_second_turn_cannot_keep_a_seat_forever() {
    let (f, mut actor, mut host) = live().await;
    f.apply("a", vec![started("t")]).await;
    let mut steer = send("a");
    steer.how = SubmitHow::Steer { turn: "t".into() };
    send_now(&mut actor, steer).await;
    assert_eq!(next(&mut host).await["type"], "steer");
    actor
        .records(Some(record(1, Entry::Wrote { id: 1 }, "")))
        .await;
    says(
        &host,
        &mut actor,
        2,
        "waiting",
        r#"{"instruction":"send-a"}"#,
    )
    .await;
    marked(&f, &mut actor).await;
    assert_eq!(next(&mut host).await["type"], "interrupt");
    actor
        .records(Some(record(3, Entry::Wrote { id: 2 }, "")))
        .await;
    says(
        &host,
        &mut actor,
        4,
        "turnEnded",
        r#"{"turn":"t","end":{"type":"interrupted"}}"#,
    )
    .await;
    assert!(pending(&f).await);
    wait_for_stop(&mut actor).await;
    assert_eq!(f.row("a").await.record.process, ChatProcess::Off);
    assert_eq!(
        f.instruction("send-a").await.state,
        InstructionState::Unknown
    );
    assert!(!pending(&f).await);
    assert!(!f.write("a", |tx, _, _| seats::busy(tx, "a")).await);
}
