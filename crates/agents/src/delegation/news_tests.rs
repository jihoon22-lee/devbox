//! Endings are facts of the child write, never messages to the parent actor.
use super::{
    again_tests::family,
    apply_fixture::{completed, said, started},
    test_fixture::Fixture,
};

async fn finish(f: &Fixture, id: &str, turn: &str) {
    f.apply(
        id,
        vec![
            started(turn),
            said(turn, turn, false, "the answer"),
            completed(turn),
        ],
    )
    .await;
}

#[tokio::test]
async fn news_comes_once() {
    let f = family().await;
    for _ in 0..2 {
        finish(&f, "b", "one").await;
    }
    let rows = f
        .svc
        .db
        .read(|tx| {
            tx.query_row(
                "SELECT count(*) FROM agents_news WHERE parent='p' AND number=2
             AND what='finished' AND mark='1:one' AND taken=0",
                [],
                |r| r.get::<_, u32>(0),
            )
        })
        .await
        .expect("news");
    assert_eq!(rows, 1);
}

use super::{
    apply_fixture::{approval, ended, over},
    calls_tests::run,
    model::{ChatProcess, PauseReason, QueueChange, SubmitHow},
    queue_tests::{asked, changed, queue},
};
use crate::{
    ChildNews, GetAgent, GetChild, KeptReason, NewsKind, TakeNews, delegation::calls,
    state::AgentState,
};
use devbox_harness::adapter::{FailReason, TurnEnd};
use serde_json::json;
use std::sync::Arc;

pub(super) async fn news(f: &Fixture) -> Vec<ChildNews> {
    f.svc
        .children(GetAgent { id: "p".into() })
        .await
        .expect("list")
        .news
}

pub(super) async fn take(f: &Fixture, ids: Vec<i64>) {
    f.svc
        .news_taken(TakeNews {
            id: "p".into(),
            news: ids,
        })
        .await
        .expect("taken");
}

pub(super) async fn status(f: &Fixture, id: &str) -> String {
    run(f, id, "child_status", json!({"child":"child-2"})).await
}

pub(super) async fn told(f: &Fixture, id: &str) {
    let id = id.to_owned();
    f.write("p", move |tx, chat, _| calls::told(tx, chat, 1, &id))
        .await;
}

pub(super) async fn close(f: &Fixture, id: &str) {
    f.write(id, |_, chat, task| {
        chat.record.process = ChatProcess::Off;
        chat.record.turn = None;
        task.state = AgentState::Closed;
        Ok(())
    })
    .await;
}

#[tokio::test]
async fn news_starts_nothing() {
    for paused in [true, false] {
        let f = family().await;
        if paused {
            for id in ["first", "second"] {
                asked(&f, "p", id, SubmitHow::Queue).await;
            }
            changed(&f, "p", QueueChange::Pause).await.expect("paused");
            assert_eq!(queue(&f, "p").await.paused, Some(PauseReason::User));
        }
        let before = f.dump("p").await;
        let row = f.row("p").await;
        let (send, mut messages) = tokio::sync::mpsc::unbounded_channel();
        super::locked(&f.svc.chats.actors).insert("p".into(), send);
        for id in ["a", "b", "c"] {
            finish(&f, id, id).await;
        }
        assert_eq!(news(&f).await.len(), 3);
        assert_eq!(row, f.row("p").await);
        assert_eq!(before, f.dump("p").await);
        assert!(matches!(
            messages.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty)
        ));
    }
}

#[tokio::test]
async fn news_waits_for_the_turn() {
    for received in [false, true] {
        let f = family().await;
        f.apply("p", vec![started("parent")]).await;
        finish(&f, "b", "answer").await;
        assert!(news(&f).await.is_empty());
        if received {
            assert!(status(&f, "1").await.contains("the answer"));
            told(&f, "1").await;
        }
        f.apply("p", vec![completed("parent")]).await;
        assert_eq!(news(&f).await.len(), usize::from(!received));
        let after = f
            .again()
            .children(GetAgent { id: "p".into() })
            .await
            .expect("after restart");
        assert_eq!(after.news, news(&f).await);
    }
}

#[tokio::test]
async fn an_answer_that_did_not_arrive_leaves_the_news() {
    let f = family().await;
    finish(&f, "b", "answer").await;
    f.apply("p", vec![started("parent")]).await;
    assert!(status(&f, "1").await.contains("the answer"));
    f.write("p", |tx, chat, _| calls::over(tx, chat, 1, Some("1")))
        .await;
    told(&f, "1").await;
    f.apply("p", vec![completed("parent")]).await;
    assert_eq!(news(&f).await.len(), 1);
}

#[tokio::test]
async fn a_held_back_answer_is_still_news() {
    let mut f = family().await;
    let mut svc = f.again();
    Arc::get_mut(&mut svc).expect("owned").mask = Arc::new(|_| Box::pin(async { None }));
    f.svc = svc;
    finish(&f, "b", "answer").await;
    f.apply("p", vec![started("parent")]).await;
    assert!(status(&f, "1").await.contains("held back"));
    told(&f, "1").await;
    f.apply("p", vec![completed("parent")]).await;
    assert_eq!(news(&f).await.len(), 1);
    let app = f
        .svc
        .child_result(GetChild {
            news: None,
            id: "p".into(),
            number: 2,
        })
        .await
        .expect("app");
    assert_eq!(app.text.as_deref(), Some("the answer"));
    f.svc = f.again();
    f.apply("p", vec![started("retry")]).await;
    assert!(status(&f, "2").await.contains("the answer"));
    close(&f, "b").await;
    assert_eq!(
        f.svc.delete_one("b", false).await.expect("blocked"),
        Err(KeptReason::Result)
    );
    told(&f, "2").await;
    f.apply("p", vec![completed("retry")]).await;
    assert!(news(&f).await.is_empty());
    assert_eq!(f.svc.delete_one("b", false).await.expect("delete"), Ok(()));
}

fn announcements(events: &mut devbox_core::HubReceiver) -> usize {
    use futures::FutureExt;
    let mut count = 0;
    while let Some(Some(devbox_core::HubMessage::Event { payload, .. })) =
        events.recv().now_or_never()
    {
        let event = serde_json::from_str::<crate::AgentsChanged>(&payload).expect("event");
        if event.id == "p" {
            count += 1;
        }
    }
    count
}

#[tokio::test]
async fn taken_in_one_window_is_gone_in_the_other() {
    let f = family().await;
    let mut events = f.svc.hub.subscribe("agents.changed");
    finish(&f, "b", "one").await;
    assert_eq!(announcements(&mut events), 1);
    let id = news(&f).await[0].id;
    f.svc
        .news_taken(TakeNews {
            id: "a".into(),
            news: vec![id],
        })
        .await
        .expect("other parent");
    assert_eq!(news(&f).await.len(), 1);
    take(&f, vec![id, id]).await;
    take(&f, vec![id]).await;
    assert!(news(&f).await.is_empty());
    assert_eq!(announcements(&mut events), 1);
    finish(&f, "b", "two").await;
    f.apply("p", vec![started("parent")]).await;
    status(&f, "1").await;
    announcements(&mut events);
    told(&f, "1").await;
    told(&f, "1").await;
    assert_eq!(announcements(&mut events), 1);
    f.apply("p", vec![completed("parent")]).await;
    assert!(news(&f).await.is_empty());
}

#[tokio::test]
async fn silence_is_not_a_confirmed_finish() {
    let f = family().await;
    f.apply("p", vec![started("parent")]).await;
    f.apply(
        "b",
        vec![
            started("one"),
            said("text", "one", false, "partial answer"),
            ended("one", TurnEnd::Quiet),
        ],
    )
    .await;
    let text = status(&f, "quiet").await;
    assert!(
        text.contains("inferred") && text.contains("partial answer"),
        "{text}"
    );
}

#[tokio::test]
async fn a_parent_in_the_terminal_cannot_keep_a_child_for_unread_news() {
    let f = family().await;
    f.write("p", |tx, _, task| {
        task.mode = crate::AgentMode::Cli;
        task.was_chat = true;
        crate::delegation::ends::moved(tx, task)
    })
    .await;
    finish(&f, "b", "after").await;
    close(&f, "b").await;
    assert_eq!(f.svc.delete_one("b", false).await.expect("delete"), Ok(()));
}

#[tokio::test]
async fn a_result_nobody_took_keeps_its_record() {
    for how in ["dismiss", "close", "tell"] {
        let f = family().await;
        finish(&f, "b", "one").await;
        let id = news(&f).await[0].id;
        if how == "tell" {
            f.apply("p", vec![started("read")]).await;
            assert!(status(&f, "1").await.contains("the answer"));
        }
        close(&f, "b").await;
        assert_eq!(
            f.svc.delete_one("b", false).await.expect("blocked"),
            Err(KeptReason::Result)
        );
        match how {
            "dismiss" => take(&f, vec![id]).await,
            "close" => close(&f, "p").await,
            _ => told(&f, "1").await,
        }
        assert_eq!(
            f.svc
                .child_result(GetChild {
                    news: None,
                    id: "p".into(),
                    number: 2
                })
                .await
                .expect("still readable")
                .text
                .as_deref(),
            Some("the answer")
        );
        assert_eq!(f.svc.delete_one("b", false).await.expect("delete"), Ok(()));
    }
}

#[tokio::test]
async fn a_parent_with_a_running_child_is_kept() {
    let f = family().await;
    close(&f, "p").await;
    assert_eq!(
        f.svc.delete_one("p", false).await.expect("blocked"),
        Err(KeptReason::Children)
    );
    finish(&f, "b", "one").await;
    assert_eq!(f.svc.delete_one("p", false).await.expect("delete"), Ok(()));
}

#[tokio::test]
async fn failures_interruptions_and_empty_answers_have_distinct_marks() {
    let f = family().await;
    f.apply(
        "a",
        vec![started("a"), approval("question", Some("a"), "ok")],
    )
    .await;
    assert!(news(&f).await.is_empty());
    f.apply("a", vec![ended("a", TurnEnd::Interrupted)]).await;
    f.apply(
        "b",
        vec![
            started("b"),
            ended(
                "b",
                TurnEnd::Failed {
                    reason: FailReason::Other,
                    message: "failed".into(),
                },
            ),
        ],
    )
    .await;
    f.apply("c", vec![started("c"), over(false)]).await;
    let all = news(&f).await;
    let inbox = f
        .svc
        .attention(crate::ListAgents::default())
        .await
        .expect("failures")
        .items;
    for row in all.iter().filter(|n| n.what == NewsKind::Failed) {
        let item = inbox
            .iter()
            .find(|i| i.id == row.task)
            .expect("child failure");
        assert_eq!(item.news_id, Some(row.id.to_string()));
    }
    assert_eq!(
        all.iter().map(|n| n.what).collect::<Vec<_>>(),
        [NewsKind::Stopped, NewsKind::Failed, NewsKind::Failed]
    );
    assert_eq!(
        f.svc
            .db
            .read(
                |tx| tx.query_row("SELECT mark FROM agents_news WHERE number=3", [], |r| {
                    r.get::<_, String>(0)
                })
            )
            .await
            .expect("end"),
        "1:end"
    );
    f.apply("p", vec![started("parent")]).await;
    for n in 1..=3 {
        let id = n.to_string();
        let reply = run(
            &f,
            &id,
            "child_status",
            json!({"child":format!("child-{n}")}),
        )
        .await;
        assert!(reply.contains(if n == 1 { "stopped" } else { "failed" }));
        told(&f, &id).await;
    }
    f.apply("p", vec![completed("parent")]).await;
    assert!(news(&f).await.is_empty());
}

#[tokio::test]
async fn a_follow_up_without_a_turn_does_not_return_the_previous_answer() {
    use super::{apply_fixture::event, calls_tests::run, model::SubmitHow, queue_tests};
    use devbox_harness::adapter::Event;
    use serde_json::json;
    for refused in [true, false] {
        let f = family().await;
        finish(&f, "b", "first").await;
        queue_tests::asked(&f, "b", "more", SubmitHow::Send).await;
        assert_eq!(
            queue_tests::send_next(&f, "b").await.as_deref(),
            Some("more")
        );
        let end = if refused {
            Event::Refused {
                instruction: "more".into(),
                message: "cannot send".into(),
            }
        } else {
            Event::Finished {
                instruction: "more".into(),
            }
        };
        f.apply("b", vec![event(end)]).await;
        f.apply("p", vec![started("parent")]).await;
        let response = run(&f, "1", "child_status", json!({"child":"child-2"})).await;
        assert!(!response.contains("the answer"));
        f.write("p", |tx, _, _| {
            assert!(
                crate::delegation::calls::pending(tx, "p", 1, "1")?
                    .expect("response")
                    .gave
                    .is_none()
            );
            Ok(())
        })
        .await;
    }
}

#[tokio::test]
async fn a_quiet_compaction_preserves_the_answer() {
    use super::apply_fixture::event;
    use devbox_harness::adapter::{Event, TurnBy};
    let f = family().await;
    finish(&f, "b", "first").await;
    f.apply(
        "b",
        vec![
            event(Event::TurnStarted {
                turn: "compact".into(),
                by: TurnBy::User,
                quiet: true,
            }),
            completed("compact"),
        ],
    )
    .await;
    assert_eq!(
        f.row("b").await.record.last_child_turn,
        Some((1, "first".to_owned()))
    );
}

#[tokio::test]
async fn an_unreadable_reply_never_takes_news_or_blocks_its_neighbors() {
    for receipt_first in [false, true] {
        let f = family().await;
        finish(&f, "b", "answer").await;
        f.apply("p", vec![started("parent")]).await;
        assert!(status(&f, "bad").await.contains("the answer"));
        let good = status(&f, "good").await;
        f.write("p", move |tx, chat, _| {
            tx.execute("UPDATE agents_calls SET body='broken' WHERE call='bad'", [])?;
            if !receipt_first {
                let reply = calls::pending(tx, "p", 1, "bad")?.expect("settled");
                assert!(reply.error && reply.text.contains("uncertain"));
                assert!(reply.gave.is_none());
                let body: String =
                    tx.query_row("SELECT body FROM agents_calls WHERE call='bad'", [], |r| {
                        r.get(0)
                    })?;
                assert!(body.contains("uncertain"));
            }
            calls::told(tx, chat, 1, "bad")?;
            assert!(calls::pending(tx, "p", 1, "bad")?.is_none());
            assert_eq!(
                calls::pending(tx, "p", 1, "good")?.expect("other").text,
                good
            );
            Ok(())
        })
        .await;
        f.apply("p", vec![completed("parent")]).await;
        assert_eq!(news(&f).await.len(), 1);
        told(&f, "good").await;
        assert!(news(&f).await.is_empty());
    }
}

#[tokio::test]
async fn inbox_receipts_are_per_answer_even_if_turns_share_a_timestamp() {
    let f = family().await;
    finish(&f, "b", "one").await;
    finish(&f, "b", "two").await;
    let before = news(&f).await;
    assert_eq!(before.len(), 2);
    let current = f
        .svc
        .attention(crate::ListAgents::default())
        .await
        .expect("items")
        .items
        .into_iter()
        .find(|i| i.id == "b")
        .expect("child");
    assert_eq!(current.mark, format!("news:{}", before[1].id));
    assert_eq!(current.parent_id.as_deref(), Some("p"));
    assert!(current.unread);
    let read = crate::task_info::MarkRead {
        id: "b".into(),
        mark: current.mark,
    };
    f.svc.mark_read(read.clone()).await.expect("first read");
    f.svc.mark_read(read).await.expect("second window");
    assert_eq!(news(&f).await, vec![before[0].clone()]);
    finish(&f, "b", "three").await;
    let receipt = news(&f).await[1].id;
    take(&f, vec![receipt]).await;
    let items = f
        .svc
        .attention(crate::ListAgents::default())
        .await
        .expect("items")
        .items;
    assert!(items.iter().any(|item| item.id == "b" && !item.unread));
}
