//! What an actor does when the store does not answer, and with what it still waits for.

use super::{
    super::{
        model::{ChatProcess, ChatRecord, OpenTurn},
        test_fixture::Fixture,
    },
    Actor, ActorMessage, After, Sends, Watch,
};
use crate::chat::reopen::ReopenFor;
use crate::{state::AgentState, store};
use devbox_harness::adapter::TurnBy;
use futures::FutureExt;
use tokio::{
    sync::{mpsc, oneshot},
    time::Instant,
};

async fn sql(f: &Fixture, sql: &'static str) {
    let written = f.svc.db.write(move |tx| tx.execute_batch(sql)).await;
    written.expect("owned write");
}

const HOLD: &str = "ALTER TABLE agents_chats RENAME TO held";
const NO_WRITE: &str =
    "CREATE TRIGGER nope BEFORE UPDATE ON agents_chats BEGIN SELECT RAISE(ABORT,'nope'); END";

fn actor(f: &Fixture) -> Actor {
    let (_, messages) = mpsc::unbounded_channel();
    Actor::new(f.svc.clone(), "a".into(), messages)
}

/// An actor that waits for the host of `generation`, which is not there.
fn waits_for(f: &Fixture, generation: u32, then: After) -> Actor {
    let mut actor = actor(f);
    actor.watch = Some(Watch::Gone {
        at: Instant::now(),
        socket: actor.target(generation).socket,
        generation,
        scope: false,
        then,
    });
    actor
}

/// A conversation in a folder that is there.
async fn conversation(f: &Fixture) -> tempfile::TempDir {
    let folder = tempfile::tempdir().expect("work folder");
    let mut task = f.chat("a", AgentState::Idle).await;
    task.workdir = folder.path().display().to_string();
    let written = f.svc.db.write(move |tx| store::put(tx, &task)).await;
    written.expect("owned write");
    folder
}

async fn record(f: &Fixture) -> ChatRecord {
    f.row("a").await.record
}

async fn lost_notices(f: &Fixture) -> usize {
    let dump = f.dump("a").await;
    dump.iter().filter(|row| row.contains("outputLost")).count()
}

#[tokio::test]
async fn a_conversation_that_is_not_read_is_looked_at_again() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    sql(&f, HOLD).await;
    let mut actor = actor(&f);
    let _ = actor.arrive(None).await;
    assert!(actor.watch.is_some());
}

#[tokio::test]
async fn a_launch_is_not_answered_before_the_arrival() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    sql(&f, HOLD).await;
    let mut actor = actor(&f);
    let _ = actor.arrive(None).await;
    let (reply, answered) = oneshot::channel();
    actor.handle(ActorMessage::Launch { reply }).await;
    assert!(answered.await.expect("answer").is_err());
}

#[tokio::test]
async fn a_loss_that_was_not_stored_is_waited_on() {
    // For the stored generation, and for a later one than it.
    for (generation, then) in [(1, After::Stale), (3, After::End)] {
        let f = Fixture::new();
        f.chat("a", AgentState::Idle).await;
        sql(&f, NO_WRITE).await;
        let mut actor = waits_for(&f, generation, then);
        actor.look().await;
        assert!(
            matches!(actor.watch, Some(Watch::Gone { .. })),
            "{generation}"
        );
        sql(&f, "DROP TRIGGER nope").await;
        actor.look().await;
        assert_eq!(f.row("a").await.generation, generation);
        assert_eq!(lost_notices(&f).await, 1);
    }
}

#[tokio::test]
async fn a_reopening_settles_what_was_waited_for() {
    let f = Fixture::new();
    let _folder = conversation(&f).await;
    let mut actor = waits_for(&f, 1, After::Stale);
    actor.clear_way(ReopenFor::User).await.expect("clear");
    assert_eq!(lost_notices(&f).await, 1);
    assert!(actor.watch.is_none());
}

#[tokio::test]
async fn a_reopening_does_not_go_past_a_loss_that_is_not_stored() {
    let f = Fixture::new();
    let _folder = conversation(&f).await;
    sql(&f, NO_WRITE).await;
    let mut actor = waits_for(&f, 1, After::Stale);
    assert!(actor.clear_way(ReopenFor::User).await.is_err());
    assert!(matches!(actor.watch, Some(Watch::Gone { .. })));
    assert_eq!(record(&f).await.process, ChatProcess::On);
}

#[tokio::test]
async fn what_cannot_be_read_counts_as_open_and_as_going_out() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    let mut actor = actor(&f);
    sql(&f, "ALTER TABLE agents_instructions RENAME TO kept").await;
    assert!(actor.opens(Sends::Now).await, "the instructions");
    sql(&f, HOLD).await;
    assert!(actor.opens(Sends::Now).await, "the conversation");
    assert!(actor.was_open(Some(ChatProcess::Starting)).await);
}

#[tokio::test]
async fn a_loss_of_a_conversation_that_is_not_read_is_settled() {
    let f = Fixture::new();
    f.chat("a", AgentState::Idle).await;
    sql(&f, "UPDATE agents_chats SET body='{'").await;
    let mut actor = waits_for(&f, 1, After::Stale);
    actor.look().await;
    assert!(actor.watch.is_none());
}

#[tokio::test]
async fn a_loss_the_user_looks_at_raises_no_alert() {
    for then in [After::End, After::Stale] {
        let f = Fixture::new();
        let _folder = conversation(&f).await;
        f.write("a", |_, chat, task| {
            chat.record.process = ChatProcess::Unknown;
            chat.record.started = true;
            chat.record.turn = Some(OpenTurn {
                id: "t".into(),
                by: TurnBy::User,
                quiet: false,
                started_ms: 1,
            });
            task.state = AgentState::Running;
            Ok(())
        })
        .await;
        let mut alerts = f.svc.hub.subscribe("agents.attention");
        let mut actor = waits_for(&f, 1, then);
        actor.clear_way(ReopenFor::User).await.expect("clear");
        let ended = f.dump("a").await;
        let ended = ended.iter().filter(|row| row.contains("toolEnded"));
        assert_eq!(ended.count(), 1, "the notice stays");
        assert!(alerts.recv().now_or_never().is_none(), "no alert");
        let task = f.svc.get("a").await.expect("task");
        assert_eq!(task.attention, None);
    }
}
