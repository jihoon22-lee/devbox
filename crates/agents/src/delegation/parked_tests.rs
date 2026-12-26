//! A reservation left by recovery still belongs to the instruction that made it.
use super::{
    apply,
    apply_fixture::{completed, event, said, started},
    calls_tests::{setup, start},
    fault::Fault,
    model::ChatProcess,
    run_tests::{child, send, status},
    send_tests::delivered,
    test_fixture::Fixture,
};
use crate::{
    GetChild,
    delegation::{result, settings},
};
use devbox_harness::adapter::Event;

async fn restart_and_open(f: &Fixture, id: &str, generation: u32) {
    let write = f
        .svc
        .chat_write(id, generation, |tx, chat, task| {
            apply::restarted(tx, chat, task)?;
            apply::apply(
                tx,
                chat,
                task,
                vec![event(Event::Opened {
                    conversation: "c".into(),
                    version: None,
                    replaced: false,
                })],
            )
        })
        .await
        .expect("opened");
    assert!(matches!(write, super::ChatWrite::Done(())));
    let row = f.row(id).await;
    assert!(row.record.paused.is_some() && row.record.direct.is_none());
    assert_eq!(row.record.process, ChatProcess::On);
}

#[tokio::test]
async fn the_first_instruction_can_be_parked_too() {
    let f = setup().await;
    let prepare = f.svc.gate.stop(Fault::ChildPrepare);
    f.svc.clone().run_call(start(&f, "1").await).await;
    prepare.reached().await;
    let id = f
        .svc
        .db
        .read(|tx| result::child(tx, "p", 1))
        .await
        .expect("read")
        .expect("child");
    restart_and_open(&f, &id, 0).await;
    assert!(status(&f, "2").await.contains(": paused"));
}

#[tokio::test]
async fn a_parked_follow_up_neither_returns_nor_takes_the_previous_answer() {
    let f = child("default").await;
    f.apply(
        "a",
        vec![
            started("A"),
            said("item", "A", false, "previous answer"),
            completed("A"),
        ],
    )
    .await;
    f.write("a", |_, chat, _| {
        chat.record.process = ChatProcess::Off;
        Ok(())
    })
    .await;
    let opened = f.svc.gate.stop(Fault::ReopenStored);
    assert_eq!(send(&f, "1").await, "Sent.");
    opened.reached().await;
    restart_and_open(&f, "a", 2).await;
    let list = f
        .svc
        .children(crate::GetAgent { id: "p".into() })
        .await
        .expect("children");
    assert_eq!(
        serde_json::to_value(&list.children[0]).expect("child")["state"],
        "paused"
    );
    let reply = status(&f, "2").await;
    assert!(
        reply.contains(": paused") && !reply.contains("previous answer"),
        "{reply}"
    );
    delivered(&f, "2").await;
    let news = f
        .svc
        .db
        .read(|tx| {
            tx.query_row(
                "SELECT id FROM agents_news WHERE task='a' AND taken=0",
                [],
                |r| r.get::<_, i64>(0),
            )
        })
        .await
        .expect("still available");
    let result = |news| {
        f.svc.child_result(GetChild {
            id: "p".into(),
            number: 1,
            news,
        })
    };
    assert!(result(None).await.expect("current").text.is_none());
    assert_eq!(
        result(Some(news)).await.expect("old").text.as_deref(),
        Some("previous answer")
    );
}

#[tokio::test]
async fn a_tool_turn_leaves_the_parked_instruction_and_its_own_news_separate() {
    let f = child("default").await;
    f.write("a", |_, chat, _| {
        chat.record.process = ChatProcess::Off;
        Ok(())
    })
    .await;
    let opened = f.svc.gate.stop(Fault::ReopenStored);
    assert_eq!(send(&f, "1").await, "Sent.");
    opened.reached().await;
    restart_and_open(&f, "a", 2).await;
    f.svc
        .chat_write("a", 2, |tx, chat, task| {
            apply::apply(
                tx,
                chat,
                task,
                vec![
                    event(Event::TurnStarted {
                        turn: "extension".into(),
                        by: devbox_harness::adapter::TurnBy::Tool,
                        quiet: false,
                    }),
                    said("extra", "extension", false, "extension answer"),
                    completed("extension"),
                ],
            )
        })
        .await
        .expect("tool turn");
    let reply = status(&f, "2").await;
    delivered(&f, "2").await;
    assert!(
        reply.contains(": paused") && !reply.contains("extension answer"),
        "{reply}"
    );
    assert_eq!(
        f.row("a").await.record.child_instruction.as_deref(),
        Some("delegate-1-1-p")
    );
    let news = f
        .svc
        .db
        .read(|tx| {
            tx.query_row(
                "SELECT id FROM agents_news WHERE task='a' AND turn='extension' AND taken=0",
                [],
                |r| r.get::<_, i64>(0),
            )
        })
        .await
        .expect("no receipt for the tool turn");
    let result = |news| {
        f.svc.child_result(GetChild {
            id: "p".into(),
            number: 1,
            news,
        })
    };
    assert!(result(None).await.expect("current").text.is_none());
    assert_eq!(
        result(Some(news))
            .await
            .expect("separate news")
            .text
            .as_deref(),
        Some("extension answer")
    );
}

#[tokio::test]
async fn removing_a_parked_first_instruction_reports_stopped() {
    let f = setup().await;
    let prepare = f.svc.gate.stop(Fault::ChildPrepare);
    f.svc.clone().run_call(start(&f, "1").await).await;
    prepare.reached().await;
    let id = f
        .svc
        .db
        .read(|tx| result::child(tx, "p", 1))
        .await
        .expect("read")
        .expect("child");
    restart_and_open(&f, &id, 0).await;
    remove_parked(&f, &id, 0).await;
}

#[tokio::test]
async fn removing_a_parked_follow_up_reports_stopped() {
    let f = child("default").await;
    f.apply(
        "a",
        vec![
            started("A"),
            said("item", "A", false, "previous answer"),
            completed("A"),
        ],
    )
    .await;
    f.write("a", |_, chat, _| {
        chat.record.process = ChatProcess::Off;
        Ok(())
    })
    .await;
    let opened = f.svc.gate.stop(Fault::ReopenStored);
    assert_eq!(send(&f, "1").await, "Sent.");
    opened.reached().await;
    restart_and_open(&f, "a", 2).await;
    remove_parked(&f, "a", 2).await;
}

async fn remove_parked(f: &Fixture, task_id: &str, generation: u32) {
    let paths = f.svc.paths.clone();
    let written = f
        .svc
        .chat_write(task_id, generation, move |tx, chat, task| {
            let instruction = chat.record.child_instruction.clone().expect("parked");
            let request = crate::ChangeQueue {
                id: chat.id.clone(),
                generation,
                trust: None,
                stop_running: false,
                confirmed: None,
                change: crate::QueueChange::Remove {
                    instruction,
                    version: 1,
                },
            };
            super::queue::change(tx, chat, task, &request, Default::default(), &paths)
                .expect("remove");
            apply::apply(tx, chat, task, vec![])
        })
        .await
        .expect("write");
    assert!(matches!(written, super::ChatWrite::Done(())));
    let reply = status(f, "removed").await;
    assert!(
        reply.contains(": stopped")
            && reply.contains("removed")
            && !reply.contains("<child_answer_"),
        "{reply}"
    );
    let gave = f
        .svc
        .db
        .read(|tx| {
            Ok(crate::delegation::calls::pending(tx, "p", 1, "removed")?
                .expect("status")
                .gave)
        })
        .await
        .expect("read");
    assert!(gave.is_none());
    let result = f
        .svc
        .child_result(GetChild {
            id: "p".into(),
            number: 1,
            news: None,
        })
        .await
        .expect("result");
    assert!(result.text.is_none());
}

#[tokio::test]
async fn withholding_a_parked_row_keeps_a_newer_turn_result() {
    let f = child("default").await;
    f.write("a", |_, chat, _| {
        chat.record.process = ChatProcess::Off;
        Ok(())
    })
    .await;
    let opened = f.svc.gate.stop(Fault::ReopenStored);
    assert_eq!(send(&f, "1").await, "Sent.");
    opened.reached().await;
    restart_and_open(&f, "a", 2).await;
    f.svc
        .chat_write("a", 2, |tx, chat, task| {
            apply::apply(
                tx,
                chat,
                task,
                vec![
                    started("B"),
                    said("item", "B", false, "new answer"),
                    completed("B"),
                ],
            )
        })
        .await
        .expect("answer");
    f.write("p", |tx, chat, _| {
        settings::disable(tx, chat)?;
        tx.execute_batch("UPDATE agents_delegation SET enabled=1,version=version+1")
    })
    .await;
    f.svc
        .chat_write("a", 2, |_, _, _| Ok(()))
        .await
        .expect("settle");
    assert_eq!(
        f.instruction("delegate-1-1-p").await.state,
        super::model::InstructionState::Refused
    );
    let reply = status(&f, "2").await;
    assert!(reply.contains("new answer"), "{reply}");
}
