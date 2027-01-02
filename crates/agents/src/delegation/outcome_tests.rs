//! Outcomes belong to the task that produced them, even across a seat transfer.
use super::{
    again_tests::family,
    apply_fixture::{completed, ended, over, said, started},
    news_tests::{close, news, status, take, told},
    test_fixture::Fixture,
};
use crate::{GetChild, KeptReason, NewsKind, state::AgentState};
use devbox_harness::adapter::TurnEnd;
use serde_json::json;
use std::sync::Arc;

async fn result(f: &Fixture) -> Option<String> {
    let request = serde_json::from_value(json!({"id":"p","number":2})).expect("get child");
    f.svc.child_result(request).await.expect("result").text
}

async fn original(f: &Fixture, number: u32, id: i64) -> crate::service::Result<crate::ChildResult> {
    let request: GetChild =
        serde_json::from_value(json!({"id":"p","number":number,"news":id})).expect("get this news");
    f.svc.child_result(request).await
}

#[tokio::test]
async fn moving_a_seat_keeps_the_original_result_until_its_own_receipt() {
    for taken in [true, false] {
        let f = family().await;
        f.apply(
            "b",
            vec![
                started("same"),
                said("a", "same", false, "first answer"),
                completed("same"),
            ],
        )
        .await;
        let first = news(&f).await[0].id;
        if taken {
            take(&f, vec![first]).await;
        }
        close(&f, "b").await;
        f.chat("later", AgentState::Idle).await;
        f.write("later", |tx, chat, task| {
            task.delegated_by = Some("p".into());
            chat.record.started = true;
            tx.execute("UPDATE agents_children SET task='later' WHERE task='b'", [])?;
            Ok(())
        })
        .await;
        f.apply(
            "later",
            vec![
                started("same"),
                said("a", "same", false, "second answer"),
                completed("same"),
            ],
        )
        .await;
        let all = news(&f).await;
        assert_eq!(all.len(), if taken { 1 } else { 2 });
        assert_eq!(all.last().expect("new seat").task, "later");
        if !taken {
            assert_eq!(all[0].task, "b");
        }
        let second = all.last().expect("new seat").id;
        assert_ne!(first, second);
        assert_eq!(
            original(&f, 2, first)
                .await
                .expect("previous")
                .text
                .as_deref(),
            Some("first answer")
        );
        assert!(original(&f, 1, first).await.is_err());
        assert!(
            f.svc
                .child_result(GetChild {
                    id: "a".into(),
                    number: 2,
                    news: Some(first)
                })
                .await
                .is_err()
        );
        assert_eq!(result(&f).await.as_deref(), Some("second answer"));
        f.apply("p", vec![started("parent")]).await;
        let reply = status(&f, "1").await;
        assert!(reply.contains("second answer") && !reply.contains("first answer"));
        told(&f, "1").await;
        f.apply("p", vec![completed("parent")]).await;
        close(&f, "later").await;
        assert_eq!(
            f.svc
                .delete_one("later", false)
                .await
                .expect("delete moved task"),
            Ok(())
        );
        if !taken {
            assert_eq!(
                f.svc.delete_one("b", false).await.expect("blocked"),
                Err(KeptReason::Result)
            );
            assert_eq!(news(&f).await[0].id, first);
            assert_eq!(
                original(&f, 2, first)
                    .await
                    .expect("old task")
                    .text
                    .as_deref(),
                Some("first answer")
            );
            take(&f, vec![first]).await;
        }
        assert_eq!(
            f.svc.delete_one("b", false).await.expect("delete old task"),
            Ok(())
        );
    }
}

#[tokio::test]
async fn a_lost_tool_leaves_its_answer_and_the_locked_store_keeps_it() {
    let mut f = family().await;
    f.apply(
        "b",
        vec![
            started("t"),
            said("a", "t", false, "stored before exit"),
            over(false),
        ],
    )
    .await;
    let rows = news(&f).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].what, NewsKind::Failed);
    assert_eq!(result(&f).await.as_deref(), Some("stored before exit"));
    let mut locked = f.again();
    Arc::get_mut(&mut locked).expect("unique").mask = Arc::new(|_| Box::pin(async { None }));
    f.svc = locked;
    f.apply("p", vec![started("parent")]).await;
    let reply = status(&f, "locked").await;
    assert!(
        reply.contains("failed")
            && reply.contains("held back")
            && !reply.contains("stored before exit")
    );
    told(&f, "locked").await;
    f.apply("p", vec![completed("parent")]).await;
    assert_eq!(news(&f).await, rows);
    f.svc = f.again();
    f.apply("p", vec![started("parent2")]).await;
    assert!(status(&f, "unlocked").await.contains("stored before exit"));
    close(&f, "b").await;
    assert_eq!(
        f.svc.delete_one("b", false).await.expect("held"),
        Err(KeptReason::Result)
    );
    told(&f, "unlocked").await;
    assert_eq!(
        f.svc.delete_one("b", false).await.expect("released"),
        Ok(())
    );
}

#[tokio::test]
async fn a_requested_exit_records_only_a_remaining_open_turn() {
    for explicit in [false, true] {
        let f = family().await;
        f.apply(
            "b",
            vec![started("t"), said("a", "t", false, "before stop")],
        )
        .await;
        if explicit {
            f.apply("b", vec![ended("t", TurnEnd::Interrupted)]).await;
        }
        f.apply("b", vec![over(true)]).await;
        f.apply("a", vec![over(true)]).await;
        let rows = news(&f).await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].what, NewsKind::Stopped);
        assert_eq!(result(&f).await.as_deref(), Some("before stop"));
        f.apply("p", vec![started("parent")]).await;
        let reply = status(&f, "stopped").await;
        assert!(reply.contains("stopped") && reply.contains("before stop"));
        close(&f, "b").await;
        assert_eq!(
            f.svc.delete_one("b", false).await.expect("held"),
            Err(KeptReason::Result)
        );
        told(&f, "stopped").await;
        assert_eq!(
            f.svc.delete_one("b", false).await.expect("released"),
            Ok(())
        );
    }
}

#[tokio::test]
async fn withdrawing_a_live_chat_also_records_a_stopped_turn() {
    let f = family().await;
    f.apply("b", vec![started("t"), said("a", "t", false, "last words")])
        .await;
    f.svc
        .db
        .write(|tx| {
            let mut task = crate::store::get(tx, "b")?.expect("task");
            super::store::withdraw(tx, &mut task)?;
            crate::store::put(tx, &task)
        })
        .await
        .expect("withdraw");
    let rows = news(&f).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].what, NewsKind::Stopped);
    assert_eq!(result(&f).await.as_deref(), Some("last words"));
}

#[tokio::test]
async fn a_missing_or_unreadable_answer_is_not_an_empty_turn() {
    for damage in ["unknown", "gone", "wrong turn", "wrong generation", "empty"] {
        let f = family().await;
        f.apply("b", vec![started("t")]).await;
        if damage != "empty" {
            f.apply(
                "b",
                vec![
                    said("a", "t", false, "first"),
                    said("b", "t", false, "last"),
                ],
            )
            .await;
        }
        f.apply("b", vec![completed("t")]).await;
        f.write("b", move |tx,_,_| {
            let sql=match damage {
                "unknown"=>"UPDATE agents_items SET body='{}' WHERE chat='b' AND kind='answer' AND key='b'",
                "gone"=>"DELETE FROM agents_items WHERE chat='b' AND kind='answer' AND key='b'",
                "wrong turn"=>"UPDATE agents_items SET body=json_set(body,'$.turn','other') WHERE chat='b' AND kind='answer' AND key='b'",
                "wrong generation"=>"UPDATE agents_items SET body=json_set(body,'$.generation',8) WHERE chat='b' AND kind='answer' AND key='b'",
                _=>return Ok(()),
            };
            assert_eq!(tx.execute(sql,[])?,1);
            Ok(())
        }).await;
        f.apply("p", vec![started("parent")]).await;
        let reply = status(&f, "1").await;
        assert_eq!(
            reply.contains("could not be read"),
            damage != "empty",
            "{damage}"
        );
        assert!(!reply.contains("first") && !reply.contains("last"));
        told(&f, "1").await;
        f.apply("p", vec![completed("parent")]).await;
        close(&f, "b").await;
        let deleted = f.svc.delete_one("b", false).await.expect("delete");
        if damage == "empty" {
            assert!(news(&f).await.is_empty());
            assert_eq!(deleted, Ok(()));
        } else {
            assert_eq!(deleted, Err(KeptReason::Result));
            assert_eq!(news(&f).await.len(), 1);
        }
    }
}

#[tokio::test]
async fn awaiting_a_turn_is_not_an_open_turn() {
    let f = family().await;
    f.apply("b", vec![started("one"), completed("one")]).await;
    f.write("p", |_, chat, _| {
        chat.record.awaiting_turn = Some("instruction".into());
        Ok(())
    })
    .await;
    assert_eq!(news(&f).await.len(), 1);
}

#[tokio::test]
async fn recovery_reopens_only_its_turn_and_invalidates_earlier_receipts() {
    for delivered in [false, true] {
        for partial in [false, true] {
            let f = family().await;
            f.apply("b", vec![started("t")]).await;
            if partial {
                f.apply("b", vec![said("a", "t", false, "partial")]).await;
            }
            f.apply("b", vec![completed("t")]).await;
            let previous = news(&f).await[0].id;
            f.apply("p", vec![started("parent")]).await;
            assert_eq!(status(&f, "early").await.contains("partial"), partial);
            if delivered {
                told(&f, "early").await;
            }
            f.apply("b", vec![said("a", "t", false, "recovered")]).await;
            if !delivered {
                told(&f, "early").await;
            }
            take(&f, vec![previous]).await;
            f.apply("p", vec![completed("parent")]).await;
            assert_eq!(result(&f).await.as_deref(), Some("recovered"));
            let rows = news(&f).await;
            let items = f
                .svc
                .attention(crate::ListAgents::default())
                .await
                .expect("recovered inbox")
                .items;
            let item = items
                .iter()
                .find(|item| item.id == "b")
                .expect("current answer");
            assert!(item.unread);
            assert_eq!(item.news_id, Some(rows[0].id.to_string()));
            assert_eq!(rows.len(), 1);
            assert_eq!(
                original(&f, 2, rows[0].id)
                    .await
                    .expect("original")
                    .text
                    .as_deref(),
                Some("recovered")
            );
            assert_eq!(
                f.write("p", |tx, _, _| tx.query_row(
                    "SELECT count(*) FROM agents_news",
                    [],
                    |r| r.get::<_, u32>(0)
                ))
                .await,
                1
            );
            f.apply("p", vec![started("again")]).await;
            assert!(status(&f, "final").await.contains("recovered"));
            close(&f, "b").await;
            assert_eq!(
                f.svc.delete_one("b", false).await.expect("held"),
                Err(KeptReason::Result)
            );
            told(&f, "final").await;
            assert_eq!(
                f.svc.delete_one("b", false).await.expect("released"),
                Ok(())
            );
        }
    }
}

#[tokio::test]
async fn late_items_do_not_replace_another_tasks_generation_or_turn() {
    let f = family().await;
    f.apply("a", vec![started("one"), completed("one")]).await;
    f.apply(
        "b",
        vec![
            started("one"),
            completed("one"),
            started("two"),
            completed("two"),
        ],
    )
    .await;
    let rows = news(&f).await;
    take(&f, rows.iter().map(|row| row.id).collect()).await;
    f.apply("b", vec![said("late", "one", false, "for one")])
        .await;
    let pending = news(&f).await;
    assert_eq!(pending.len(), 1);
    let id = pending[0].id;
    assert_eq!(pending[0].task, "b");
    assert_eq!(
        original(&f, 2, id)
            .await
            .expect("first turn")
            .text
            .as_deref(),
        Some("for one")
    );
    assert_eq!(result(&f).await, None);
    take(&f, vec![id]).await;
    f.apply("b", vec![said("late", "one", false, "for one")])
        .await;
    assert!(news(&f).await.is_empty());
    f.write("b", |tx, chat, task| {
        chat.generation = 2;
        super::apply::apply(
            tx,
            chat,
            task,
            vec![said("later", "one", false, "different generation")],
        )
        .expect("apply");
        Ok(())
    })
    .await;
    assert!(news(&f).await.is_empty());
    assert_eq!(
        original(&f, 2, id)
            .await
            .expect("first turn")
            .text
            .as_deref(),
        Some("for one")
    );
}

#[tokio::test]
async fn recovery_of_progress_keeps_the_final_answer_and_its_receipt() {
    for reversed in [false, true] {
        let mut f = family().await;
        let final_item = || said("b", "t", false, "final answer");
        f.apply(
            "b",
            vec![
                started("t"),
                said("a", "t", true, "partial progress"),
                final_item(),
                completed("t"),
            ],
        )
        .await;
        let first = news(&f).await[0].id;
        f.apply("p", vec![started("parent")]).await;
        assert!(status(&f, "early").await.contains("final answer"));
        let mut recovered = vec![said("a", "t", false, "completed progress"), final_item()];
        if reversed {
            recovered.reverse();
        }
        f.apply("b", recovered).await;
        assert_eq!(result(&f).await.as_deref(), Some("final answer"));
        assert_eq!(
            original(&f, 2, first)
                .await
                .expect("unchanged receipt")
                .text
                .as_deref(),
            Some("final answer")
        );
        // A newly discovered later answer really does supersede the old receipt.
        f.apply("b", vec![said("c", "t", false, "last answer")])
            .await;
        told(&f, "early").await;
        take(&f, vec![first]).await;
        let mut locked = f.again();
        Arc::get_mut(&mut locked).expect("unique").mask = Arc::new(|_| Box::pin(async { None }));
        f.svc = locked;
        assert!(status(&f, "locked").await.contains("held back"));
        told(&f, "locked").await;
        f.apply("p", vec![completed("parent")]).await;
        let pending = news(&f).await;
        assert_eq!(pending.len(), 1);
        assert_ne!(pending[0].id, first);
        assert_eq!(result(&f).await.as_deref(), Some("last answer"));
        assert_eq!(
            original(&f, 2, pending[0].id)
                .await
                .expect("updated")
                .text
                .as_deref(),
            Some("last answer")
        );
        close(&f, "b").await;
        assert_eq!(
            f.svc.delete_one("b", false).await.expect("held"),
            Err(KeptReason::Result)
        );
    }
}

#[tokio::test]
async fn earlier_progress_cannot_take_the_last_position_in_a_live_turn() {
    let f = family().await;
    f.apply(
        "b",
        vec![
            started("t"),
            said("a", "t", true, "progress"),
            said("b", "t", false, "final"),
            said("a", "t", false, "finished progress"),
            completed("t"),
        ],
    )
    .await;
    assert_eq!(result(&f).await.as_deref(), Some("final"));
    f.apply("b", vec![super::apply_fixture::text("a", 1, " more")])
        .await;
    assert_eq!(result(&f).await.as_deref(), Some("final"));
}
