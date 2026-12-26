//! Interruptions between the admission of a retry and the new generation.
use super::{
    Actor, ActorMessage, Ask,
    idle_tests::hosted,
    wake_tests::{child, next, resume, waiting},
};
use crate::{
    AgentsError,
    chat::{
        again_tests::{counts, family, rest, send, submit},
        apply::apply,
        apply_fixture::{completed, event, over, started},
        fault::Fault,
        model::*,
        queue::{Decided, change, chat_queue, decide, mark_sending},
        queue_tests::{asked, queue},
        reopen::ReopenFor,
        settings_tests,
        test_fixture::Fixture,
        wire::{PendingState, SettingChange},
        write::ChatWrite,
    },
    state::AgentState,
};
use devbox_harness::{adapter::Event, model::SettingKey};
use devbox_protocol::Fail;
use tokio::sync::oneshot;

async fn blocked() -> (Fixture, Actor) {
    let f = family().await;
    let actor = child(&f, ChatProcess::On).await;
    waiting(&f, false).await;
    f.apply("c", vec![started("busy")]).await;
    assert!(matches!(next(&f).await, Decided::Nothing));
    f.apply("a", vec![over(true)]).await;
    rest(&f, "c").await;
    assert_eq!(counts(&f).await, (3, 1));
    let before = queue(&f, "a").await;
    assert!(before.items.is_empty() && before.reopening);
    assert_eq!(before.paused, Some(PauseReason::Seats));
    (f, actor)
}

fn move_folder(f: &Fixture) {
    let home = &f.svc.paths.home;
    std::fs::rename(home.join("a"), home.join("moved")).expect("move work folder");
}

async fn unchanged(f: &Fixture, state: AgentState, before: (u32, usize)) {
    let row = f.row("a").await;
    assert_eq!(row.generation, 1);
    assert_eq!(row.record.process, ChatProcess::Off);
    assert_eq!(row.record.pending[0].shown.state, PendingState::Waiting);
    assert_eq!(row.record.blocked_reopen, Some(PauseReason::Seats));
    assert_eq!(f.task("a").await.state, state);
    assert_eq!(counts(f).await, before);
    submit(f, "c").await.expect("seat released");
}

#[tokio::test]
async fn failed_continue_reports_the_error_and_keeps_continue() {
    let (f, mut actor) = blocked().await;
    let before = queue(&f, "a").await;
    let state = f.task("a").await.state;
    let gate = f.svc.gate.stop(Fault::ReopenCleared);
    let (reply, answer) = oneshot::channel();
    let job = tokio::spawn(async move {
        actor
            .handle(ActorMessage::Queue {
                request: resume(),
                reply,
            })
            .await;
    });
    gate.reached().await;
    move_folder(&f);
    gate.release();
    job.await.expect("opener");
    assert!(matches!(
        answer.await.expect("reply"),
        Err(Fail::Domain(AgentsError::FolderInvalid { .. }))
    ));
    assert_eq!(queue(&f, "a").await, before);
    unchanged(&f, state, (3, 1)).await;
}

#[tokio::test]
async fn startup_at_cleared_preserves_the_setting_and_releases_the_seat() {
    let (f, mut actor) = blocked().await;
    rest(&f, "b").await;
    let seats = counts(&f).await;
    for id in ["p", "b", "c"] {
        f.write(id, |_, chat, _| {
            chat.record.process = ChatProcess::Off;
            Ok(())
        })
        .await;
    }
    let before = queue(&f, "a").await;
    let state = f.task("a").await.state;
    let gate = f.svc.gate.stop(Fault::ReopenCleared);
    let (reply, _answer) = oneshot::channel();
    let job = tokio::spawn(async move {
        actor
            .handle(ActorMessage::Queue {
                request: resume(),
                reply,
            })
            .await;
    });
    gate.reached().await;
    assert_eq!(counts(&f).await, (seats.0, seats.1 + 1));
    f.again().restore_chats().await.expect("startup");
    assert_eq!(queue(&f, "a").await, before);
    unchanged(&f, state, seats).await;
    job.abort();
    assert!(job.await.is_err());
}

#[tokio::test]
async fn a_direct_send_that_never_opens_keeps_no_seat() {
    for restart in [false, true] {
        let (f, mut actor) = blocked().await;
        let state = f.task("a").await.state;
        let gate = f.svc.gate.stop(Fault::ReopenCleared);
        let (reply, answer) = oneshot::channel();
        let job = tokio::spawn(async move {
            actor
                .handle(ActorMessage::Submit {
                    request: send("a"),
                    reply,
                })
                .await;
        });
        gate.reached().await;
        let during = f.task("a").await.state;
        assert_eq!(counts(&f).await, (3, 2));
        if restart {
            // Also repair a forecast left by an earlier version of the daemon.
            f.write("a", |_, _, task| {
                task.state = AgentState::Running;
                Ok(())
            })
            .await;
            f.svc
                .db
                .write(crate::delegation::seats::restore)
                .await
                .expect("startup");
            job.abort();
            assert!(job.await.is_err());
        } else {
            move_folder(&f);
            gate.release();
            job.await.expect("opener");
            answer.await.expect("reply").expect("stored instruction");
        }
        let q = queue(&f, "a").await;
        assert_eq!(q.direct, None);
        assert_eq!(q.items[0].state, InstructionState::Queued);
        assert!(f.row("a").await.record.paused.is_some());
        assert_eq!(counts(&f).await, (3, 1));
        assert_ne!(during, AgentState::Running);
        unchanged(&f, state, (3, 1)).await;
    }
}

#[path = "end_check_tests.rs"]
mod end_check_tests;
#[path = "continue_tests.rs"]
mod revision_tests;

async fn reserved(direct: bool, trust: bool) {
    let f = family().await;
    let mut actor = child(&f, ChatProcess::On).await;
    let _host = hosted(&f, &mut actor, true, true).await;
    asked(&f, "a", "reserved", SubmitHow::Queue).await;
    if trust {
        f.write("a", |_, chat, _| {
            chat.record.paused = Some(PauseReason::Trust);
            Ok(())
        })
        .await;
    }
    waiting(&f, false).await;
    f.apply("c", vec![started("busy")]).await;
    actor.commit(true).await;
    assert_eq!(queue(&f, "a").await.paused, Some(PauseReason::Seats));
    rest(&f, "c").await;
    let paths = f.svc.paths.clone();
    if direct {
        let ask = actor
            .way_for(Ask::submit(send("a"), Default::default(), paths.clone()))
            .await
            .expect("trust");
        actor.asked(ask).await.expect("direct");
        let ends = actor.reopen_wanted.take().expect("retry");
        actor
            .reopen_as(ReopenFor::Setting, ends)
            .await
            .expect("reopen");
    } else {
        let version = f.row("a").await.record.settings_version;
        actor
            .configure(
                settings_tests::request(
                    "a",
                    version,
                    SettingChange::Cancel {
                        key: SettingKey::Permission,
                    },
                ),
                false,
            )
            .await
            .expect("cancel");
        actor.commit(true).await;
    }
    let generation = if direct { 2 } else { 1 };
    let written = f
        .svc
        .chat_write("a", generation, move |tx, chat, task| {
            if direct {
                apply(
                    tx,
                    chat,
                    task,
                    vec![event(Event::Opened {
                        conversation: "c".into(),
                        version: None,
                        replaced: false,
                    })],
                )?;
                assert_eq!(chat.record.direct.as_deref(), Some("send-a"));
                let decision = decide(tx, chat, task, false).expect("decision");
                let Decided::Send(mut row) = decision else {
                    panic!("expected direct send, got {decision:?} in {:?}", task.state)
                };
                assert_eq!(row.id, "send-a");
                mark_sending(tx, chat, &mut row).expect("send");
                apply(
                    tx,
                    chat,
                    task,
                    vec![
                        event(Event::Accepted {
                            instruction: row.id,
                        }),
                        started("turn"),
                        completed("turn"),
                    ],
                )?;
            }
            let q = chat_queue(tx, chat).expect("read");
            assert_eq!(q.paused, Some(PauseReason::Seats));
            assert_eq!(q.items[0].id, "reserved");
            assert_eq!(q.items[0].state, InstructionState::Queued);
            assert!(matches!(
                decide(tx, chat, task, false),
                Ok(Decided::Nothing)
            ));
            let request = ChangeQueue {
                generation,
                ..resume()
            };
            change(tx, chat, task, &request, Default::default(), &paths).expect("continue");
            assert!(
                matches!(decide(tx, chat, task, false), Ok(Decided::Send(row)) if row.id == "reserved")
            );
            Ok(())
        })
        .await
        .expect("check queue");
    assert!(matches!(written, ChatWrite::Done(())));
}

#[tokio::test]
async fn cancelling_the_setting_keeps_the_reservation_stopped() {
    reserved(false, false).await;
}

#[tokio::test]
async fn a_direct_turn_keeps_the_reservation_stopped() {
    reserved(true, false).await;
}

#[tokio::test]
async fn dropping_the_retry_retries_a_transient_release_error() {
    let (f, mut actor) = blocked().await;
    let state = f.task("a").await.state;
    let gate = f.svc.gate.stop(Fault::ReopenCleared);
    let (reply, _answer) = oneshot::channel();
    let job = tokio::spawn(async move {
        actor
            .handle(ActorMessage::Queue {
                request: resume(),
                reply,
            })
            .await;
    });
    gate.reached().await;
    // SQLite counts even rolled-back inserts. Setup adds the probe and the
    // database revision. The trigger adds one more, so only attempt one fails.
    f.svc
        .db
        .write(|tx| {
            tx.execute_batch(
                "CREATE TEMP TABLE probe(first INTEGER);
         INSERT INTO probe VALUES(total_changes()+2);
         CREATE TEMP TRIGGER refuse_once BEFORE UPDATE OF waking ON agents_children
         WHEN NEW.waking IS NULL AND total_changes()=(SELECT first FROM probe)
         BEGIN
           INSERT INTO probe VALUES(0);
           SELECT RAISE(FAIL,'first release');
         END;",
            )
        })
        .await
        .expect("interrupt release");
    job.abort();
    assert!(job.await.is_err());
    f.svc.background.close();
    f.svc.background.wait().await;
    unchanged(&f, state, (3, 1)).await;
}

#[tokio::test]
async fn a_live_setting_retry_waits_for_the_generation_to_answer() {
    let f = family().await;
    let mut actor = child(&f, ChatProcess::On).await;
    let _host = hosted(&f, &mut actor, true, true).await;
    waiting(&f, false).await;
    f.apply("c", vec![started("busy")]).await;
    actor.commit(true).await;
    rest(&f, "c").await;
    let before = queue(&f, "a").await;
    let state = f.task("a").await.state;
    let gate = f.svc.gate.stop(Fault::ReopenCleared);
    let (reply, answer) = oneshot::channel();
    let job = tokio::spawn(async move {
        actor
            .handle(ActorMessage::Queue {
                request: resume(),
                reply,
            })
            .await;
        if let Some(ends) = actor.reopen_wanted.take() {
            actor.open_for_setting(ends).await;
        }
    });
    gate.reached().await;
    move_folder(&f);
    gate.release();
    job.await.expect("opener");
    assert!(matches!(
        answer.await.expect("reply"),
        Err(Fail::Domain(AgentsError::FolderInvalid { .. }))
    ));
    assert_eq!(queue(&f, "a").await, before);
    unchanged(&f, state, (3, 1)).await;
}

#[tokio::test]
async fn only_continue_lifts_the_seat_pause_in_the_new_generation() {
    let (f, mut actor) = blocked().await;
    asked(&f, "a", "later", SubmitHow::Queue).await;
    let cleared = f.svc.gate.stop(Fault::ReopenCleared);
    let stored = f.svc.gate.stop(Fault::ReopenStored);
    let (reply, answer) = oneshot::channel();
    let job = tokio::spawn(async move {
        actor
            .handle(ActorMessage::Queue {
                request: resume(),
                reply,
            })
            .await;
    });
    cleared.reached().await;
    let row = f.row("a").await;
    assert_eq!(row.record.capacity_pause, Some(PauseReason::Seats));
    assert_eq!(row.record.blocked_reopen, Some(PauseReason::Seats));
    cleared.release();
    let q = answer.await.expect("reply").expect("continue");
    stored.reached().await;
    assert_eq!(f.row("a").await.generation, 2);
    assert_eq!(q.paused, None);
    assert!(!q.reopening);
    assert_eq!(q.items[0].id, "later");
    assert_eq!(q.items[0].state, InstructionState::Queued);
    job.abort();
}
