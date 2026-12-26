//! A committed reservation must survive a pause, a replacement and a refused reopening.
use super::{Actor, ActorMessage, Ask, idle_tests::hosted};
use crate::{
    AgentsError, TaskLocation,
    chat::{
        again_tests::{counts, editing, family, folder_seat, rest, send, submit},
        apply_fixture::{event, over, started},
        fault::Fault,
        model::*,
        queue::{Decided, decide},
        queue_tests::{asked, changed, queue, send_next},
        reopen::ReopenFor,
        settings, settings_tests,
        test_fixture::Fixture,
        wire::{PendingState, SettingChange},
    },
    delegation::again,
};
use devbox_harness::{adapter::Event, model::SettingKey};
use devbox_protocol::Fail;
use rusqlite::StatementStatus;
use tokio::sync::{mpsc, oneshot};

pub(super) async fn child(f: &Fixture, process: ChatProcess) -> Actor {
    let dir = f.svc.paths.home.join("a");
    std::fs::create_dir_all(&dir).expect("folder");
    f.write("a", move |tx, chat, task| {
        task.workdir = dir.display().to_string();
        let seat = folder_seat(task.workdir.clone());
        tx.execute(
            "UPDATE agents_children SET body=?1 WHERE task='a'",
            [serde_json::to_string(&seat).expect("seat")],
        )?;
        task.location = TaskLocation::Directory;
        task.profile = "synth".into();
        chat.record = settings_tests::running();
        chat.record.process = process;
        chat.record.started = true;
        chat.record.work = Some(vec![]);
        Ok(())
    })
    .await;
    Actor::new(f.svc.clone(), "a".into(), mpsc::unbounded_channel().1)
}

pub(super) fn resume() -> ChangeQueue {
    ChangeQueue {
        id: "a".into(),
        generation: 1,
        change: QueueChange::Resume,
        trust: None,
        stop_running: false,
        confirmed: None,
    }
}

pub(super) async fn waiting(f: &Fixture, trust: bool) {
    f.write("a", move |_, chat, _| {
        settings_tests::changed(&mut chat.record, SettingKey::Permission, Some("wide"));
        if trust {
            settings::ask_trust(&mut chat.record);
        }
        Ok(())
    })
    .await;
}

pub(super) async fn next(f: &Fixture) -> Decided {
    f.write("a", |tx, chat, task| decide(tx, chat, task, false))
        .await
}

async fn opening(replaced: bool, direct: bool) {
    let f = family().await;
    let mut actor = child(&f, ChatProcess::Off).await;
    asked(&f, "a", "reserved", SubmitHow::Queue).await;
    changed(&f, "a", QueueChange::Pause).await.expect("pause");
    if direct {
        actor
            .asked(Ask::submit(
                send("a"),
                Default::default(),
                f.svc.paths.clone(),
            ))
            .await
            .expect("direct");
    } else {
        actor
            .asked(Ask::change(
                resume(),
                Default::default(),
                f.svc.paths.clone(),
            ))
            .await
            .expect("continue");
    }
    assert!(actor.open_wanted);
    assert_eq!(counts(&f).await, (3, 2));
    f.write("a", |_, chat, _| {
        chat.record.process = ChatProcess::Starting;
        Ok(())
    })
    .await;
    if !replaced {
        changed(&f, "a", QueueChange::Pause)
            .await
            .expect("pause during opening");
    }
    f.apply(
        "a",
        vec![event(Event::Opened {
            conversation: "other".into(),
            version: None,
            replaced,
        })],
    )
    .await;
    if direct {
        assert_eq!(send_next(&f, "a").await.as_deref(), Some("send-a"));
        return;
    }
    assert_eq!(send_next(&f, "a").await, None);
    let held = queue(&f, "a").await;
    assert_eq!(held.direct, None);
    assert_eq!(held.items[0].state, InstructionState::Queued);
    assert_eq!(
        held.paused,
        Some(if replaced {
            PauseReason::Replaced
        } else {
            PauseReason::User
        })
    );
    changed(&f, "a", QueueChange::Resume)
        .await
        .expect("continue");
    assert_eq!(send_next(&f, "a").await.as_deref(), Some("reserved"));
}

#[tokio::test]
async fn a_replacement_keeps_the_reservation() {
    opening(true, true).await;
    opening(true, false).await;
}

#[tokio::test]
async fn a_pause_while_opening_keeps_the_reservation() {
    opening(false, true).await;
    opening(false, false).await;
}

#[tokio::test]
async fn a_setting_alone_can_be_retried_or_cancelled() {
    for off in [false, true] {
        for cancel in [true, false] {
            let f = family().await;
            let mut actor = child(&f, ChatProcess::On).await;
            waiting(&f, false).await;
            f.apply("c", vec![started("busy")]).await;
            assert!(matches!(next(&f).await, Decided::Nothing));
            if off {
                f.apply("a", vec![over(true)]).await;
            }
            let q = queue(&f, "a").await;
            assert!(q.items.is_empty());
            assert!(q.reopening);
            assert_eq!(q.paused, Some(PauseReason::Seats));
            let record = f.row("a").await.record;
            assert_eq!(record.pending[0].shown.state, PendingState::Waiting);
            rest(&f, "c").await;
            assert!(matches!(next(&f).await, Decided::Nothing));
            if cancel {
                let p = settings_tests::request(
                    "a",
                    record.settings_version,
                    SettingChange::Cancel {
                        key: SettingKey::Permission,
                    },
                );
                settings_tests::configure(&f, "a", p, false)
                    .await
                    .expect("cancel");
                assert_eq!(queue(&f, "a").await.paused, None);
                assert!(matches!(next(&f).await, Decided::Nothing));
            } else {
                actor
                    .asked(Ask::change(
                        resume(),
                        Default::default(),
                        f.svc.paths.clone(),
                    ))
                    .await
                    .expect("continue");
                assert_eq!(actor.open_wanted, off);
                assert_eq!(actor.reopen_wanted.is_some(), !off);
                assert!(actor.wake.is_some());
                assert_eq!(queue(&f, "a").await, q);
                assert!(matches!(next(&f).await, Decided::Nothing));
            }
        }
    }
}

#[tokio::test]
async fn a_user_pause_is_separate_from_a_blocked_setting() {
    let f = family().await;
    let mut actor = child(&f, ChatProcess::On).await;
    editing(&f).await;
    asked(&f, "a", "reserved", SubmitHow::Queue).await;
    changed(&f, "a", QueueChange::Pause).await.expect("pause");
    waiting(&f, false).await;
    assert!(matches!(next(&f).await, Decided::Nothing));
    assert_eq!(queue(&f, "a").await.paused, Some(PauseReason::Folder));
    rest(&f, "other").await;
    f.write("a", |_, chat, _| {
        chat.record.version = Some("1.0.1".into());
        Ok(())
    })
    .await;
    assert!(matches!(next(&f).await, Decided::Nothing));
    actor
        .asked(Ask::change(
            resume(),
            Default::default(),
            f.svc.paths.clone(),
        ))
        .await
        .expect("continue setting");
    let ends = actor.reopen_wanted.take().expect("retry");
    let (row, _) = actor
        .reopen_as(ReopenFor::Setting, ends)
        .await
        .expect("reopen");
    assert_eq!(row.record.paused, Some(PauseReason::User));
}

#[tokio::test]
async fn continue_checks_room_after_folder_consent() {
    let f = family().await;
    let mut actor = child(&f, ChatProcess::On).await;
    let _host = hosted(&f, &mut actor, true, true).await;
    waiting(&f, true).await;
    asked(&f, "a", "reserved", SubmitHow::Queue).await;
    f.apply("c", vec![started("busy")]).await;
    let before = queue(&f, "a").await;
    assert_eq!(before.paused, Some(PauseReason::Trust));
    let (reply, answer) = oneshot::channel();
    actor
        .handle(ActorMessage::Queue {
            request: resume(),
            reply,
        })
        .await;
    assert!(matches!(
        answer.await.expect("reply"),
        Err(Fail::Domain(AgentsError::SeatsFull { .. }))
    ));
    assert_eq!(queue(&f, "a").await, before);
    assert!(settings::asks_trust(&f.row("a").await.record));
}

#[tokio::test]
async fn a_setting_holds_the_last_seat_across_shutdown() {
    let f = family().await;
    let mut actor = child(&f, ChatProcess::On).await;
    let _host = hosted(&f, &mut actor, true, true).await;
    waiting(&f, false).await;
    f.apply("c", vec![started("busy")]).await;
    actor.commit(true).await;
    let blocked = queue(&f, "a").await;
    assert!(blocked.reopening);
    assert_eq!(blocked.paused, Some(PauseReason::Seats));
    assert_eq!(
        f.row("a").await.record.pending[0].shown.state,
        PendingState::Waiting
    );
    rest(&f, "c").await;
    actor.commit(true).await;
    assert_eq!(actor.reopen_wanted, None);
    let (reply, answer) = oneshot::channel();
    let cleared = f.svc.gate.stop(Fault::ReopenCleared);
    let stored = f.svc.gate.stop(Fault::ReopenStored);
    let opening = tokio::spawn(async move {
        actor
            .handle(ActorMessage::Queue {
                request: resume(),
                reply,
            })
            .await;
    });
    cleared.reached().await;
    let row = f.row("a").await;
    assert_eq!(row.record.process, ChatProcess::Off);
    assert_eq!(row.generation, 1);
    assert!(matches!(
        submit(&f, "c").await,
        Err(AgentsError::SeatsFull { .. })
    ));
    assert_eq!(queue(&f, "a").await, blocked);
    cleared.release();
    let resumed = answer.await.expect("reply").expect("continue");
    assert!(!resumed.reopening);
    stored.reached().await;
    let row = f.row("a").await;
    assert_eq!(row.generation, 2);
    assert!(row.record.blocked_reopen.is_none());
    assert_eq!(row.record.opening.permission.as_deref(), Some("wide"));
    assert_eq!(counts(&f).await, (3, 2));
    opening.abort();
}

#[tokio::test]
async fn continue_reopens_the_ended_host_without_a_reservation() {
    let f = family().await;
    let mut actor = child(&f, ChatProcess::On).await;
    waiting(&f, false).await;
    f.apply("c", vec![started("busy")]).await;
    assert!(matches!(next(&f).await, Decided::Nothing));
    f.apply("a", vec![over(true)]).await;
    let (reply, answer) = oneshot::channel();
    actor
        .handle(ActorMessage::Queue {
            request: resume(),
            reply,
        })
        .await;
    assert!(matches!(
        answer.await.expect("reply"),
        Err(Fail::Domain(AgentsError::SeatsFull { .. }))
    ));
    assert!(queue(&f, "a").await.reopening);
    rest(&f, "c").await;
    let stored = f.svc.gate.stop(Fault::ReopenStored);
    let (reply, answer) = oneshot::channel();
    let opening = tokio::spawn(async move {
        actor
            .handle(ActorMessage::Queue {
                request: resume(),
                reply,
            })
            .await
    });
    answer.await.expect("reply").expect("continue");
    stored.reached().await;
    let row = f.row("a").await;
    assert_eq!(row.generation, 2);
    assert_eq!(row.record.opening.permission.as_deref(), Some("wide"));
    assert!(row.record.blocked_reopen.is_none());
    opening.abort();
}

#[tokio::test]
async fn cancelling_or_losing_the_opener_frees_its_claim() {
    for restart in [false, true] {
        let f = family().await;
        let mut actor = child(&f, ChatProcess::Off).await;
        let cleared = f.svc.gate.stop(Fault::ReopenCleared);
        let opening = tokio::spawn(async move { actor.reopen_as(ReopenFor::User, false).await });
        cleared.reached().await;
        assert_eq!(counts(&f).await, (3, 2));
        if restart {
            f.svc
                .db
                .write(crate::delegation::seats::restore)
                .await
                .expect("restore");
            assert_eq!(counts(&f).await, (3, 1));
            cleared.release();
            assert!(opening.await.expect("old opener").is_err());
        } else {
            opening.abort();
            assert!(opening.await.is_err());
        }
        f.svc.background.close();
        f.svc.background.wait().await;
        assert_eq!(f.row("a").await.generation, 1);
        assert_eq!(counts(&f).await, (3, 1));
        submit(&f, "c").await.expect("claim released");
    }
}

#[tokio::test]
async fn a_full_confirmed_reopening_leaves_the_host_running() {
    let f = family().await;
    let mut actor = child(&f, ChatProcess::On).await;
    let _host = hosted(&f, &mut actor, true, true).await;
    f.apply("c", vec![started("busy")]).await;
    let result = actor.reopen_as(ReopenFor::Trust, true).await;
    assert!(matches!(
        result,
        Err(Fail::Domain(AgentsError::SeatsFull { .. }))
    ));
    assert_eq!(f.row("a").await.record.process, ChatProcess::On);
    assert!(actor.link.is_some());
}

#[tokio::test]
async fn an_ordinary_off_send_and_resume_check_membership_once() {
    for direct in [true, false] {
        let f = family().await;
        let _actor = child(&f, ChatProcess::Off).await;
        f.write("a", |tx, _, task| {
            task.delegated_by = None;
            tx.execute("DELETE FROM agents_children WHERE task='a'", [])?;
            Ok(())
        })
        .await;
        if !direct {
            asked(&f, "a", "reserved", SubmitHow::Queue).await;
            changed(&f, "a", QueueChange::Pause).await.expect("pause");
        }
        f.write("a", |tx, _, _| {
            tx.prepare_cached(again::CHILD)?
                .reset_status(StatementStatus::Run);
            Ok(())
        })
        .await;
        let gate = f.svc.gate.stop(Fault::ReopenStored);
        if direct {
            f.svc.submit(send("a")).await.expect("send");
        } else {
            f.svc.change_queue(resume()).await.expect("resume");
        }
        gate.reached().await;
        let (calls, _) = f
            .svc
            .db
            .write(|tx| {
                Ok(tx
                    .prepare_cached(again::CHILD)?
                    .get_status(StatementStatus::Run))
            })
            .await
            .expect("count");
        assert_eq!(calls, 1);
        gate.release();
    }
}
