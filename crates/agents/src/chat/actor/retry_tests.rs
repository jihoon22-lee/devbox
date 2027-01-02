//! What an actor does when the store does not answer or its host is not given something, and with
//! what it still waits for.

use super::{
    super::{
        model::{
            ChangeQueue, ChatProcess, ChatQueue, ChatRecord, InstructionState, OpenTurn,
            PauseReason, QueueChange, QueuedInstruction, StoredInstruction, SubmitHow,
            SubmitInstruction,
        },
        settings_tests::{changed, rows, running},
        store::{self as chats, InstructionRow},
        test_fixture::Fixture,
        wire::PendingState,
    },
    Actor, ActorMessage, After, Sends, Watch, idle_tests,
};
use crate::chat::{launch::LaunchError, reopen::ReopenFor, restore::Scopes};
use crate::{
    model::{AgentsError, TaskLocation},
    service::Result,
    state::AgentState,
    store,
};
use devbox_harness::{
    adapter::{ChatContent, TurnBy},
    model::SettingKey,
    wire::MAX_BODY,
};
use devbox_protocol::Fail;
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
async fn a_start_that_is_not_read_or_stored_is_looked_at_again() {
    let f = Fixture::new();
    f.chat("a", AgentState::Preparing).await;
    let mut actor = actor(&f);
    let _host = idle_tests::host(&actor.target(1), true);
    sql(&f, HOLD).await;
    actor.connect(actor.target(1)).await;
    assert!(matches!(actor.watch, Some(Watch::Again(_))), "not read");

    let f = Fixture::new();
    f.chat("a", AgentState::Preparing).await;
    sql(&f, NO_WRITE).await;
    let mut actor = self::actor(&f);
    actor.start_failed(1, LaunchError::NoAnswer).await;
    assert!(matches!(actor.watch, Some(Watch::Again(_))), "not stored");
}

#[tokio::test]
async fn a_write_the_connection_does_not_take_comes_back() {
    let f = Fixture::new();
    let (mut actor, _sender, _) = idle_tests::conversation(&f, |_| ()).await;
    let mut host = idle_tests::hosted(&f, &mut actor, true, true).await;
    // More than a window can send, as an instruction with images would be.
    let row = InstructionRow {
        id: "long".into(),
        place: 1,
        state: InstructionState::Queued,
        version: 1,
        hash: "hash".into(),
        stored: Some(StoredInstruction {
            by_parent: false,
            content: ChatContent::Text {
                text: "x".repeat(MAX_BODY),
                images: vec![],
            },
            reason: None,
            at_ms: 1,
            in_tool: false,
            sent_with: None,
            sent_ms: None,
        }),
    };
    f.write("a", move |tx, chat, _| {
        chats::put_instruction(tx, chat, &row)
    })
    .await;
    actor.commit(true).await;
    assert_eq!(record(&f).await.sent_write, 1, "it was to be sent");
    // Nothing that is written later may hide it.
    assert!(actor.link.is_none());
    assert!(matches!(actor.watch, Some(Watch::Again(_))));
    assert_eq!(host.lines.recv().await, None);

    let target = actor.target(1);
    std::fs::remove_file(&target.socket).expect("owned socket");
    let _host = idle_tests::host(&target, true);
    actor.look().await;
    assert!(actor.link.is_some(), "connected again");
    assert_eq!(f.instruction("long").await.state, InstructionState::Queued);
    assert_eq!(record(&f).await.paused, Some(PauseReason::Returned));
}

#[tokio::test]
async fn a_launch_is_not_answered_before_the_arrival() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    sql(&f, HOLD).await;
    let mut actor = actor(&f);
    let _ = actor.arrive(None).await;
    let (reply, answered) = oneshot::channel();
    actor
        .handle(ActorMessage::Launch {
            reply,
            once: None,
            plan: Default::default(),
        })
        .await;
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

/// A conversation whose tool is off and which waits for an answer about its folder.
async fn stopped_for_trust(f: &Fixture) -> tempfile::TempDir {
    let folder = conversation(f).await;
    f.write("a", |_, chat, task| {
        chat.record.process = ChatProcess::Off;
        chat.record.paused = Some(PauseReason::Trust);
        chat.record.tool = "synthetic".into();
        task.profile = "synth".into();
        task.location = TaskLocation::Directory;
        Ok(())
    })
    .await;
    folder
}

#[tokio::test]
async fn a_pending_bound_start_cannot_be_replaced_by_an_automatic_opening() {
    let f = Fixture::new();
    let _folder = stopped_for_trust(&f).await;
    f.write("a", |_, chat, _| {
        chat.record.process = ChatProcess::Unknown;
        chat.record.bound_start_pending = true;
        Ok(())
    })
    .await;
    let mut a = actor(&f);
    for why in [ReopenFor::Instruction, ReopenFor::Setting, ReopenFor::Trust] {
        assert!(matches!(
            a.clear_for(why, None).await,
            Err(Fail::Domain(AgentsError::ResumeUnavailable))
        ));
        assert!(matches!(
            a.raise(Some(why), None).await,
            Err(Fail::Domain(AgentsError::ResumeUnavailable))
        ));
    }
    assert_eq!(f.row("a").await.generation, 1);
    f.apply(
        "a",
        vec![crate::chat::apply::Change::Tool { process: None }],
    )
    .await;
    a.may_reopen(Some(1), ReopenFor::Trust)
        .await
        .expect("started tool may reopen");
}

/// Reserves an instruction as the window that saw generation 1.
async fn reserve(actor: &mut Actor) -> Result<QueuedInstruction> {
    let (reply, answered) = oneshot::channel();
    let request = SubmitInstruction {
        id: "a".into(),
        request_id: "r".into(),
        generation: 1,
        content: ChatContent::Text {
            text: "go".into(),
            images: vec![],
        },
        how: SubmitHow::Queue,
        trust: None,
        stop_running: false,
        confirmed: None,
    };
    actor.handle(ActorMessage::Submit { request, reply }).await;
    answered.await.expect("answer")
}

/// A host of generation 1 that takes nothing it is told.
fn says_nothing(actor: &Actor) -> tokio::task::JoinHandle<()> {
    let socket = actor.target(1).socket;
    std::fs::create_dir_all(socket.parent().expect("parent")).expect("folder");
    let listener = tokio::net::UnixListener::bind(&socket).expect("a host that says nothing");
    tokio::spawn(async move { while listener.accept().await.is_ok() {} })
}

#[tokio::test]
async fn a_host_that_says_nothing_has_the_turn_only_so_long() {
    let f = Fixture::new();
    f.chat("a", AgentState::Preparing).await;
    let mut actor = actor(&f);
    let _left = says_nothing(&actor);
    let opencode = "opencode";
    assert!(actor.has_turn(opencode, false));
    // Its first connection was lost.
    actor.attach(&Scopes::NotAsked).await;
    actor.pass_turn();
    assert!(matches!(actor.watch, Some(Watch::Again(_))), "looked for");
    let mut other = self::actor(&f);
    assert!(!other.has_turn(opencode, false));
    tokio::time::pause();
    tokio::time::advance(f.svc.turn_limit()).await;
    assert!(other.has_turn(opencode, false));
    // It is not taken away from the other by the first one's end.
    actor.watch = None;
    actor.pass_turn();
    assert!(!self::actor(&f).has_turn(opencode, false));
}

#[tokio::test]
async fn a_stopping_daemon_still_starts_a_tool_that_has_opened_before() {
    let f = Fixture::new();
    let opencode = "opencode";
    let mut first = actor(&f);
    assert!(first.has_turn(opencode, false));
    f.svc.stop.cancel();
    // It let go of its turn, but its tool goes on opening.
    first.turn = None;
    assert!(!actor(&f).has_turn(opencode, false));
    let turn = f.svc.chats.firsts.turn(opencode, f.svc.turn_limit(), false);
    turn.expect("nobody has it").over();
    assert!(actor(&f).has_turn(opencode, false));
}

#[tokio::test]
async fn a_change_that_cannot_open_is_still_answered() {
    let f = Fixture::new();
    let _folder = conversation(&f).await;
    f.write("a", |_, chat, task| {
        task.profile = "synth".into();
        chat.record = running();
        changed(&mut chat.record, SettingKey::Permission, Some("wide"));
        Ok(())
    })
    .await;
    let mut actor = actor(&f);
    let left = says_nothing(&actor);
    let (reply, answered) = oneshot::channel();
    actor
        .handle(ActorMessage::ReopenHeld {
            trust: None,
            why: ReopenFor::Setting,
            stop_running: false,
            reply,
        })
        .await;
    // It is stored already, so it is not refused any more.
    answered.await.expect("answer").expect("the change stands");
    left.abort();
    let row = f.row("a").await;
    assert_eq!(row.generation, 1);
    let permission = SettingKey::Permission;
    let waits = (
        permission,
        Some("wide"),
        PendingState::Confirm,
        Some("narrow"),
    );
    assert_eq!(rows(&row.record), [waits]);
}

#[tokio::test]
async fn a_reservation_that_ends_a_trust_stop_opens_beside_no_other_process() {
    let f = Fixture::new();
    let _folder = stopped_for_trust(&f).await;
    let mut actor = actor(&f);
    let left = says_nothing(&actor);
    let refused = reserve(&mut actor).await;
    assert!(
        matches!(refused, Err(Fail::Domain(AgentsError::OldProcess {}))),
        "{refused:?}"
    );
    left.abort();
    let row = f.row("a").await;
    assert_eq!(row.generation, 1);
    assert_eq!(row.record.paused, Some(PauseReason::Trust));
    assert_eq!(f.dump("a").await.len(), 2, "no instruction");

    // With nothing in the way the same reservation opens the next one.
    let f = Fixture::new();
    let _folder = stopped_for_trust(&f).await;
    reserve(&mut self::actor(&f)).await.expect("stored");
    assert_eq!(f.row("a").await.generation, 2);
}

#[tokio::test]
async fn a_repeated_request_of_an_older_generation_gets_what_it_stored() {
    let f = Fixture::new();
    let _folder = stopped_for_trust(&f).await;
    let mut actor = actor(&f);
    let first = reserve(&mut actor).await.expect("stored");
    // The tool of the second generation came and went.
    let gone = f.svc.chat_write("a", 2, |_, chat, task| {
        chat.record.failure = None;
        chat.record.paused = None;
        chat.record.process = ChatProcess::Off;
        task.state = AgentState::Idle;
        Ok(())
    });
    gone.await.expect("owned write");
    let again = reserve(&mut actor).await.expect("the same");
    assert_eq!((again.id, again.at_ms), (first.id, first.at_ms));
    assert_eq!(f.row("a").await.generation, 2);
}

/// A conversation is written, but none of its generations can be raised.
const NO_RAISE: &str = "CREATE TRIGGER nope BEFORE UPDATE ON agents_chats \
    WHEN NEW.generation<>OLD.generation BEGIN SELECT RAISE(ABORT,'nope'); END";

#[tokio::test]
async fn what_is_stored_is_answered_when_the_tool_cannot_be_opened() {
    let f = Fixture::new();
    let _folder = stopped_for_trust(&f).await;
    sql(&f, NO_RAISE).await;
    let mut actor = actor(&f);
    let stored = reserve(&mut actor).await.expect("it is stored");
    assert_eq!(stored.id, "r");
    let row = f.row("a").await;
    assert_eq!(row.generation, 1);
    assert_eq!(row.record.paused, Some(PauseReason::Ended));

    // Going on fails in the same way: the queue is answered as it is afterwards.
    let (reply, answered) = oneshot::channel();
    let request = ChangeQueue {
        id: "a".into(),
        generation: 1,
        change: QueueChange::Resume,
        trust: None,
        stop_running: false,
        confirmed: None,
    };
    actor.handle(ActorMessage::Queue { request, reply }).await;
    let ChatQueue { paused, items, .. } = answered.await.expect("answer").expect("it is stored");
    assert_eq!(paused, Some(PauseReason::Ended));
    assert_eq!(items.len(), 1);

    // The same request once more is no second instruction.
    sql(&f, "DROP TRIGGER nope").await;
    reserve(&mut actor).await.expect("the same");
    assert_eq!(f.dump("a").await.len(), 3);
}
