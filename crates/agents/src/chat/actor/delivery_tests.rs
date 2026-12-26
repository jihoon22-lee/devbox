//! A caller or an instruction can already be waiting when a grant changes.
use super::*;
use crate::chat::{apply, apply_fixture::record, calls_tests, model::SubmitHow, queue_tests};
use crate::delegation::{calls, settings};
use devbox_harness::{delegate::Delegate, wire::Entry};
use serde_json::json;

#[tokio::test]
async fn a_waiting_send_cannot_claim_between_two_replayed_cancellations() {
    let f = child("default").await;
    let (mut child_actor, mut delivered) = recording(&f).await;
    let (post, mut messages) = mpsc::unbounded_channel();
    crate::chat::locked(&f.svc.chats.actors).insert("a".into(), post);
    let parent = Actor::new(f.svc.clone(), "p".into(), mpsc::unbounded_channel().1);
    let target = parent.target(1);
    let _host = idle_tests::host(&target, true);
    let (client, _) = HostClient::connect(&target, 0).await.expect("connection");
    f.write("p", |_, chat, _| {
        chat.record.delegate = settings::DelegateLink::On;
        chat.record.open = Some(Open {
            generation: 1,
            delegate: Some(Delegate {
                file: None,
                server: "test".into(),
                program: "fixture".into(),
                arguments: vec![],
            }),
            ..Default::default()
        });
        Ok(())
    })
    .await;
    let held = f.svc.gate.stop(Fault::SeatHeld);
    let first = tokio::spawn(f.svc.clone().run_call(calls_tests::start(&f, "A").await));
    held.reached().await;
    let waiting = f.svc.gate.stop(Fault::CallWaiting);
    let from = calls_tests::ask(
        &f,
        "B",
        "send_child",
        json!({"child":"child-1","instruction":"never"}),
    )
    .await;
    let mut second = tokio::spawn(f.svc.clone().run_connected(from, client.connected()));
    waiting.reached().await;
    drop(client);
    let cancel =
        |seq, call: &str| Change::Entry(record(seq, Entry::AskOver { call: call.into() }, ""));
    f.apply("p", vec![cancel(1, "A")]).await;
    waiting.release();
    tokio::select! {
        result=&mut second=>result.expect("retired waiter"),
        message=messages.recv()=>{
            child_actor.handle(message.expect("delegation")).await;
            second.await.expect("second");
        }
    }
    assert!(
        delivered.try_recv().is_err(),
        "a cancelled send reached the child"
    );
    assert_eq!(instructions(&f).await, 0);
    f.apply("p", vec![cancel(2, "B")]).await;
    held.release();
    first.await.expect("cancelled start");
    f.write("p", |tx, _, _| {
        assert!(calls::pending(tx, "p", 1, "B")?.is_none());
        assert_eq!(
            tx.query_row(
                "SELECT count(*) FROM agents_calls WHERE state='over'",
                [],
                |r| r.get::<_, usize>(0)
            )?,
            2
        );
        Ok(())
    })
    .await;
}

async fn queue_parent(f: &Fixture, id: &str) {
    queue_tests::asked(f, "a", id, SubmitHow::Send).await;
    let id = id.to_owned();
    f.write("a",move|tx,_,_|{
        tx.execute("UPDATE agents_instructions SET body=json_set(body,'$.byParent',json('true')) WHERE id=?1",[id])?;
        Ok(())
    }).await;
}

async fn revoke_at_handoff(change: &'static str) {
    let f = child("acceptEdits").await;
    if change == "two" {
        queue_parent(&f, "older").await;
        f.write("a", |tx, chat, task| {
            apply::restarted(tx, chat, task).expect("restart");
            assert!(chat.record.direct.is_none() && chat.record.paused.is_some());
            Ok(())
        })
        .await;
    }
    queue_parent(&f, "newer").await;
    let mut actor = Actor::new(f.svc.clone(), "a".into(), mpsc::unbounded_channel().1);
    let row = f.row("a").await;
    let target = actor.target(1);
    let mut host = idle_tests::host(&target, true);
    let (client, _) = HostClient::connect(&target, 0).await.expect("child");
    let open = Open {
        generation: 1,
        ..Default::default()
    };
    let mut link = Link::new(
        (client, None),
        &row,
        1,
        true,
        adapter::tool(Family::Claude),
        open.clone(),
    );
    let mut adapter = adapter::tool(Family::Synthetic).open(open);
    adapter.step(Input::Line{stream:adapter::Stream::Out,bytes:br#"{"event":{"type":"opened","value":{"conversation":"c","version":"1.0.0","replaced":false}}}"#});
    link.adapter = Some(adapter);
    actor.link = Some(Box::new(link));
    let gate = f.svc.gate.stop(Fault::ChildWrite);
    tokio::join!(actor.commit(true), async {
        gate.reached().await;
        assert_eq!(
            f.instruction("newer").await.state,
            InstructionState::Sending
        );
        f.write("p", move |tx, chat, _| {
            match change {
                "rights" => chat.record.chosen.permission = Some("read-only".into()),
                "two" => {
                    settings::disable(tx, chat)?;
                    tx.execute_batch("UPDATE agents_delegation SET enabled=1,version=version+1")?;
                }
                _ => unreachable!(),
            }
            Ok(())
        })
        .await;
        gate.release();
    });
    assert!(actor.link.is_none(), "an unauthorized write was queued");
    assert!(host.lines.recv().await.is_none(), "sent to host");
    f.apply(
        "a",
        vec![event(Event::Returned {
            instruction: "newer".into(),
        })],
    )
    .await;
    assert_eq!(
        f.instruction("newer").await.state,
        InstructionState::Refused
    );
    if change == "two" {
        assert_eq!(
            f.instruction("older").await.state,
            InstructionState::Refused
        );
    }
    assert!(status(&f, "result").await.contains("not sent"));
}

#[tokio::test]
async fn lower_rights_at_child_write_withhold_the_send() {
    revoke_at_handoff("rights").await;
}

#[tokio::test]
async fn withdrawal_covers_a_paused_prompt_and_a_newer_send() {
    revoke_at_handoff("two").await;
}
