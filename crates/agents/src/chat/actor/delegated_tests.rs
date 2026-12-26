//! The last handoff to the adapter after the child's actor catches up.
#[path = "delivery_tests.rs"]
mod delivery;
use super::{Actor, idle_tests, link::Link};
use crate::chat::{
    again_tests,
    apply::Change,
    apply_fixture::{event, said, started},
    fault::Fault,
    model::{ChatProcess, InstructionState},
    news_tests,
    run_tests::{child, instructions, send, status},
    send_tests::confirmed_file,
    settings_tests::changed,
    test_fixture::Fixture,
    wire::PendingState,
};
use devbox_harness::{
    adapter::{self, Adapter, Command, Event, Family, Input, Open, Saved, Step},
    client::HostClient,
    model::{ReportedPermission, ReportedSettings, SettingKey},
};
use std::time::Duration;
use tokio::sync::mpsc;

struct Recording(mpsc::UnboundedSender<String>);

impl Adapter for Recording {
    fn step(&mut self, input: Input<'_>) -> Step {
        if let Input::Do(Command::Instruct { id, .. }) = input {
            self.0.send(id).expect("recorded");
        }
        Step::default()
    }

    fn save(&self) -> Saved {
        Saved {
            version: 1,
            state: "{}".into(),
        }
    }

    fn wake(&self) -> Option<Duration> {
        None
    }
}

fn reported(value: &str) -> Change {
    event(Event::Reported(ReportedSettings {
        permission: Some(ReportedPermission {
            value: Some(value.into()),
            ..Default::default()
        }),
        ..Default::default()
    }))
}

async fn recording(f: &Fixture) -> (Actor, mpsc::UnboundedReceiver<String>) {
    let (_, messages) = mpsc::unbounded_channel();
    let mut actor = Actor::new(f.svc.clone(), "a".into(), messages);
    let row = f.row("a").await;
    let target = actor.target(row.generation);
    let _host = idle_tests::host(&target, true);
    let (client, _) = HostClient::connect(&target, 0).await.expect("connected");
    let open = Open {
        generation: row.generation,
        ..Default::default()
    };
    let mut link = Link::new(
        (client, None),
        &row,
        row.generation,
        true,
        adapter::tool(Family::Claude),
        open,
    );
    let (sent, received) = mpsc::unbounded_channel();
    link.adapter = Some(Box::new(Recording(sent)));
    actor.link = Some(Box::new(link));
    (actor, received)
}

// Use the real records write, including any changes not yet in the stored row.
async fn commit(f: &Fixture, changes: Vec<Change>) -> Vec<String> {
    let (mut actor, mut received) = recording(f).await;
    actor.link.as_mut().expect("connected").changes = changes;
    actor.transact::<()>(true, None).await.expect("records");
    std::iter::from_fn(|| received.try_recv().ok()).collect()
}

#[tokio::test]
async fn a_refused_setting_cannot_hold_a_parent_send_for_wider_rights() {
    for state in [PendingState::Refused, PendingState::Waiting] {
        let f = child("plan").await;
        f.write("a", move |_, chat, _| {
            changed(&mut chat.record, SettingKey::Model, Some("model"));
            chat.record.pending[0].shown.state = state;
            Ok(())
        })
        .await;
        let (mut actor, mut received) = recording(&f).await;
        let (post, mut messages) = mpsc::unbounded_channel();
        crate::chat::locked(&f.svc.chats.actors).insert("a".into(), post);
        let call = send(&f, "1");
        tokio::pin!(call);
        let reply = tokio::select! {
            reply = &mut call => reply,
            message = messages.recv() => {
                actor.handle(message.expect("delegate")).await;
                call.await
            }
        };
        f.write("a", |_, chat, _| {
            chat.record.pending.clear();
            chat.record.chosen.permission = Some("acceptEdits".into());
            Ok(())
        })
        .await;
        actor
            .link
            .as_mut()
            .expect("connected")
            .changes
            .push(reported("acceptEdits"));
        actor.transact::<()>(true, None).await.expect("updated");
        assert!(
            received.try_recv().is_err(),
            "delegated instruction reached the tool"
        );
        assert!(reply.contains("Wait with child_status"));
        assert_eq!(instructions(&f).await, 0);
    }
}

#[tokio::test]
async fn a_reopened_child_rechecks_the_target_files_and_live_report() {
    for (change, reason) in [
        ("target", "target"),
        ("file", "settings"),
        ("permission", "permission"),
        ("off", "switched off"),
        ("parent", "permission"),
        ("current-cap", "permission"),
        ("bound-cap", "permission"),
        ("same", ""),
    ] {
        let mode = if matches!(change, "parent" | "current-cap" | "bound-cap") {
            "acceptEdits"
        } else {
            "default"
        };
        let f = child(mode).await;
        let file = if matches!(change, "file" | "same") {
            Some(confirmed_file(&f).await)
        } else {
            None
        };
        f.write("a", |_, chat, _| {
            chat.record.process = ChatProcess::Off;
            Ok(())
        })
        .await;
        let opened = f.svc.gate.stop(Fault::ReopenStored);
        assert_eq!(send(&f, "1").await, "Sent.");
        opened.reached().await;
        let id = f
            .row("a")
            .await
            .record
            .direct
            .expect("waiting for the new tool");
        let mut permission = mode;
        match change {
            "target" => {
                f.write("p", |tx, _, _| {
                    tx.execute_batch(
                        "UPDATE agents_delegation SET body=json_set(body,'$.pairs',json('[]'))",
                    )
                })
                .await
            }
            "file" => {
                std::fs::write(file.expect("confirmed file"), r#"{"changed":true}"#).expect("edit")
            }
            "permission" => permission = "acceptEdits",
            "parent" => {
                f.write("p", |_, chat, _| {
                    chat.record.chosen.permission = Some("read-only".into());
                    Ok(())
                })
                .await
            }
            "current-cap" | "bound-cap" => {
                f.write("p", move |tx, _, _| {
                    tx.execute_batch(if change == "current-cap" {
                    "UPDATE agents_delegation SET body=json_set(body,'$.pairs[0].pair.cap','reads')"
                } else {
                    "UPDATE agents_children SET body=json_set(body,'$.confirmed.pair.cap','reads')"
                })
                })
                .await
            }
            "off" => {
                f.write("p", |tx, chat, _| {
                    crate::delegation::settings::disable(tx, chat)
                })
                .await
            }
            _ => {}
        }
        let sent = commit(
            &f,
            vec![
                event(Event::Opened {
                    conversation: "c".into(),
                    version: Some("2.1.357".into()),
                    replaced: false,
                }),
                reported(permission),
            ],
        )
        .await;
        if change == "same" {
            assert_eq!(sent, vec![id]);
            continue;
        }
        assert!(sent.is_empty(), "{change}");
        assert_eq!(f.instruction(&id).await.state, InstructionState::Refused);
        assert!(f.row("a").await.record.direct.is_none());
        let reply = status(&f, "status").await;
        assert!(
            reply.contains("not sent") && reply.contains(reason),
            "{change}"
        );
    }
}

#[tokio::test]
async fn a_newer_host_leaves_one_loss_for_the_generation_that_failed() {
    let f = again_tests::family().await;
    f.apply(
        "b",
        vec![started("t"), said("a", "t", false, "original answer")],
    )
    .await;
    let (_, messages) = mpsc::unbounded_channel();
    let mut actor = Actor::new(f.svc.clone(), "b".into(), messages);
    actor.stale(1, 2, true).await.expect("loss");
    let rows = news_tests::news(&f).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].what, crate::NewsKind::Failed);
    assert_eq!(
        f.write("p", |tx, _, _| tx.query_row(
            "SELECT mark FROM agents_news",
            [],
            |r| r.get::<_, String>(0)
        ))
        .await,
        "1:end"
    );
    let result = f
        .svc
        .child_result(crate::GetChild {
            id: "p".into(),
            number: 2,
            news: None,
        })
        .await
        .expect("result");
    assert_eq!(result.text.as_deref(), Some("original answer"));
    f.apply("p", vec![started("parent")]).await;
    assert!(
        news_tests::status(&f, "status")
            .await
            .contains("original answer")
    );
    news_tests::told(&f, "status").await;
    assert!(
        f.write("p", |tx, _, _| tx.query_row(
            "SELECT taken FROM agents_news",
            [],
            |r| r.get::<_, bool>(0)
        ))
        .await
    );
}

#[tokio::test]
async fn the_users_own_send_needs_no_target_or_parent_permission() {
    let f = child("plan").await;
    f.write("p", |tx, chat, _| {
        crate::delegation::settings::disable(tx, chat)
    })
    .await;
    again_tests::submit(&f, "a").await.expect("own instruction");
    assert_eq!(
        commit(&f, vec![reported("acceptEdits")]).await,
        vec!["send-a"]
    );
}

#[tokio::test]
async fn a_changed_file_that_prevents_opening_also_settles_the_send() {
    let f = child("default").await;
    let file = confirmed_file(&f).await;
    f.write("a", |_, chat, _| {
        chat.record.process = ChatProcess::Off;
        Ok(())
    })
    .await;
    let opened = f.svc.gate.stop(Fault::ReopenStored);
    assert_eq!(send(&f, "1").await, "Sent.");
    opened.reached().await;
    let id = f.row("a").await.record.direct.expect("direct");
    std::fs::write(file, r#"{"changed":true}"#).expect("edit");
    let (_, messages) = mpsc::unbounded_channel();
    let mut actor = Actor::new(f.svc.clone(), "a".into(), messages);
    actor
        .start_failed(2, crate::chat::launch::LaunchError::refused())
        .await;
    assert_eq!(f.instruction(&id).await.state, InstructionState::Refused);
    assert!(f.row("a").await.record.child_trust);
    let reply = status(&f, "status").await;
    assert!(reply.contains("not sent") && reply.contains("settings"));
}

#[tokio::test]
async fn a_replaying_child_does_not_buffer_a_parent_instruction() {
    let f = child("default").await;
    f.write("a", |_, chat, _| {
        chat.record.process = ChatProcess::Off;
        Ok(())
    })
    .await;
    let opened = f.svc.gate.stop(Fault::ReopenStored);
    assert_eq!(send(&f, "1").await, "Sent.");
    opened.reached().await;
    let id = f.row("a").await.record.direct.expect("parent instruction");
    let (mut actor, mut commands) = recording(&f).await;
    let link = actor.link.as_mut().expect("connected");
    link.replay = Some(super::link::Replay {
        next_seq: 4,
        last_write: 0,
        sent: 0,
        held: vec![],
    });
    link.changes = vec![
        event(Event::Opened {
            conversation: "c".into(),
            version: Some("2.1.357".into()),
            replaced: false,
        }),
        reported("default"),
    ];
    actor
        .transact::<()>(true, None)
        .await
        .expect("partial replay");
    assert!(
        commands.try_recv().is_err(),
        "an Instruct was prepared during replay"
    );
    f.write("p", |tx, chat, _| {
        crate::delegation::stop::stop_with_children(tx, chat, crate::service::now_ms())?;
        Ok(())
    })
    .await;
    actor.link.as_mut().expect("connected").reached.seq = 3;
    actor.caught_up().await;
    assert!(
        commands.try_recv().is_err(),
        "a stopped instruction was sent"
    );
    assert_eq!(f.instruction(&id).await.state, InstructionState::Refused);
}

#[tokio::test]
async fn split_replay_waits_for_the_last_record_and_recovers_after_disconnect() {
    use crate::chat::{
        apply_fixture::{completed, record},
        calls_tests,
    };
    use devbox_harness::{
        delegate::Delegate,
        wire::{AskerState, Entry},
    };
    for ending in ["cancel", "death", "turn", "survive"] {
        let f = calls_tests::setup().await;
        let (_, messages) = mpsc::unbounded_channel();
        let mut actor = Actor::new(f.svc.clone(), "p".into(), messages);
        let row = f.row("p").await;
        let target = actor.target(1);
        let _host = idle_tests::host(&target, true);
        let (client, _) = HostClient::connect(&target, 0).await.expect("connected");
        let open = Open {
            generation: 1,
            delegate: Some(Delegate {
                file: None,
                server: "mine".into(),
                program: "fixture".into(),
                arguments: vec![],
            }),
            ..Default::default()
        };
        let mut link = Link::new(
            (client, None),
            &row,
            1,
            false,
            adapter::tool(Family::Synthetic),
            open.clone(),
        );
        link.replay = Some(super::link::Replay {
            next_seq: 4,
            last_write: 0,
            sent: 0,
            held: vec![],
        });
        actor.link = Some(Box::new(link));
        f.write("p", move |_, chat, _| {
            chat.record.open = Some(open);
            chat.record.delegate = crate::delegation::settings::DelegateLink::On;
            Ok(())
        })
        .await;
        let link = actor.link.as_mut().expect("link");
        link.changes.push(Change::Entry(record(
            1,
            Entry::Asked {
                call: "one".into(),
                name: "start_child".into(),
            },
            r#"{"target":"t1","instruction":"inspect"}"#,
        )));
        link.reached.seq = 1;
        let dispatched = f.svc.gate.stop(Fault::CallsStored);
        tokio::select! {
            result=actor.transact::<()>(true,None)=>{result.expect("first batch");},
            _=dispatched.reached()=>panic!("a worker started in a partial replay"),
        }
        dispatched.release();
        // Drop all in-memory handoff state between the batches.
        let mut link = actor.link.take().expect("connected");
        let (_, messages) = mpsc::unbounded_channel();
        let mut actor = Actor::new(f.svc.clone(), "p".into(), messages);
        link.replay = Some(super::link::Replay {
            next_seq: 4,
            last_write: 0,
            sent: 0,
            held: vec![],
        });
        let turn = row.record.turn.expect("turn").id;
        if ending == "cancel" || ending == "death" {
            link.changes.push(Change::Entry(record(
                2,
                Entry::AskOver { call: "one".into() },
                "",
            )));
        }
        if ending == "death" {
            link.changes.push(Change::Entry(record(
                3,
                Entry::Asker {
                    state: AskerState::Left,
                },
                "",
            )));
        }
        if ending == "turn" {
            link.changes.push(completed(&turn));
        }
        let gate = f.svc.gate.stop(Fault::SeatHeld);
        link.reached.seq = 3;
        actor.link = Some(link);
        actor.caught_up().await;
        if ending == "survive" {
            gate.reached().await;
            gate.release();
        } else {
            f.write("p", |tx, _, _| {
                assert!(
                    !tx.prepare("SELECT 1 FROM agents_calls WHERE state='asked'")?
                        .exists([])?
                );
                assert!(!tx.prepare("SELECT 1 FROM agents_children")?.exists([])?);
                Ok(())
            })
            .await;
        }
    }
}
