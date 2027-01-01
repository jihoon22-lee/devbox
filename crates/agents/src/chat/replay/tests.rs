use super::super::{
    apply_fixture::{completed, over, said, started},
    store::put_item,
    test_fixture::{Fixture, answer, item},
};
use super::*;
use devbox_harness::model::{ChatImage, NoticeLevel};

async fn seeded() -> Fixture {
    let f = opened().await;
    f.apply("a", vec![completed("t")]).await;
    f
}

async fn opened() -> Fixture {
    let f = Fixture::new();
    f.running("a").await;
    f.apply("a", vec![started("t")]).await;
    f.write("a", |tx, chat, _| {
        let user = item(ChatItemBody::User {
            text: "question".into(),
            instruction: Some("private instruction".into()),
            images: vec![ChatImage {
                id: "private image".into(),
                name: "picture.png".into(),
                mime: "image/png".into(),
                size: 4,
            }],
        });
        let tool = item(ChatItemBody::Tool {
            name: "custom".into(),
            server: Some("private server".into()),
            input: "secret arguments".into(),
            output: Default::default(),
            status: ItemStatus::Done,
        });
        for (key, turn, mut stored) in [
            ("before", "old", answer("earlier")),
            ("user", "t", user),
            (
                "request",
                "t",
                item(ChatItemBody::Request(Default::default())),
            ),
            ("tool", "t", tool),
            ("other", "different", answer("not part of this turn")),
            ("answer", "t", answer("result")),
        ] {
            stored.turn = Some(turn.into());
            put_item(tx, chat, key, false, &stored)?;
        }
        Ok(())
    })
    .await;
    f
}

#[tokio::test]
async fn replay_uses_the_selected_generation_turn_and_position_and_excludes_private_fields() {
    let f = seeded().await;
    for position in [2, 4, 6] {
        let turn = f
            .svc
            .replay_turn("a".into(), 1, "t".into(), position)
            .await
            .expect("closed turn");
        assert!(
            matches!(turn.as_slice(),[ReplayItem::User(q),ReplayItem::Tool(ItemStatus::Done),ReplayItem::Answer(a)]
            if q=="question" && a=="result")
        );
    }
    for (generation, turn, position) in [
        (2, "t", 6),
        (1, "t", 3),
        (1, "t", 5),
        (1, "old", 6),
        (1, "t", 10),
    ] {
        assert!(matches!(
            f.svc
                .replay_turn("a".into(), generation, turn.into(), position)
                .await,
            Err(ReplayFault::Changed)
        ));
    }
}

#[tokio::test]
async fn replay_checks_open_rows_even_when_the_turn_index_excludes_them() {
    let f = seeded().await;
    f.write("a", |tx, chat, _| {
        let mut extra = answer("partial");
        extra.turn = Some("t".into());
        put_item(tx, chat, "open", true, &extra)?;
        Ok(())
    })
    .await;
    assert!(matches!(
        f.svc.replay_turn("a".into(), 1, "t".into(), 6).await,
        Err(ReplayFault::Changed)
    ));
    f.write("a", |tx, chat, _| {
        let mut extra = answer("stale generation");
        extra.turn = Some("t".into());
        extra.generation = 0;
        put_item(tx, chat, "open", false, &extra)?;
        Ok(())
    })
    .await;
    assert!(matches!(
        f.svc.replay_turn("a".into(), 1, "t".into(), 7).await,
        Err(ReplayFault::Changed)
    ));
}

#[tokio::test]
async fn replay_does_not_treat_stopped_or_unfinished_turns_as_success() {
    let f = seeded().await;
    f.write("a", |_, chat, _| {
        chat.record.turn = Some(super::super::model::OpenTurn {
            id: "t".into(),
            by: devbox_harness::adapter::TurnBy::User,
            quiet: false,
            started_ms: 10,
        });
        Ok(())
    })
    .await;
    assert!(matches!(
        f.svc.replay_turn("a".into(), 1, "t".into(), 6).await,
        Err(ReplayFault::Changed)
    ));
    f.write("a", |tx, chat, _| {
        chat.record.turn = None;
        let mut stop = item(ChatItemBody::Notice {
            code: NoticeCode::TurnStopped,
            level: NoticeLevel::Info,
            text: String::new(),
        });
        stop.turn = Some("t".into());
        put_item(tx, chat, "stop", false, &stop)?;
        Ok(())
    })
    .await;
    assert!(matches!(
        f.svc.replay_turn("a".into(), 1, "t".into(), 6).await,
        Err(ReplayFault::Changed)
    ));
}

#[tokio::test]
async fn replay_never_returns_a_truncated_page_as_a_complete_turn() {
    let f = opened().await;
    f.write("a", |tx, chat, _| {
        for n in 0..MAX_ROWS {
            let mut extra = answer("tail");
            extra.turn = Some("t".into());
            put_item(tx, chat, &format!("more-{n}"), false, &extra)?;
        }
        Ok(())
    })
    .await;
    f.apply("a", vec![completed("t")]).await;
    assert!(matches!(
        f.svc.replay_turn("a".into(), 1, "t".into(), 6).await,
        Err(ReplayFault::TooLarge)
    ));
}

async fn refused(f: &Fixture) {
    for position in [2, 6] {
        assert!(matches!(
            f.svc.replay_turn("a".into(), 1, "t".into(), position).await,
            Err(ReplayFault::Changed)
        ));
    }
}

#[tokio::test]
async fn process_over_cannot_promote_a_partial_answer_even_without_a_notice() {
    for asked in [false, true] {
        let f = opened().await;
        f.apply("a", vec![said("answer", "t", true, "partial"), over(asked)])
            .await;
        let rows = f.items("a").await;
        assert!(!rows[5].open);
        assert!(matches!(&rows[5].body,ChatItemBody::Answer{text,..} if text=="partial"));
        assert_eq!(
            rows.iter().any(|r| matches!(
                r.body,
                ChatItemBody::Notice {
                    code: NoticeCode::ToolEnded,
                    ..
                }
            )),
            !asked
        );
        assert!(f.row("a").await.record.turn.is_none());
        refused(&f).await;
    }
}

#[tokio::test]
async fn withdrawal_can_close_the_row_but_cannot_certify_the_turn() {
    let f = opened().await;
    f.apply("a", vec![said("answer", "t", true, "partial")])
        .await;
    let mut task = f.task("a").await;
    f.svc
        .db
        .write(move |tx| super::super::store::withdraw(tx, &mut task))
        .await
        .expect("withdraw");
    assert!(!f.items("a").await[5].open);
    assert!(f.row("a").await.record.turn.is_none());
    refused(&f).await;
}

#[tokio::test]
async fn an_old_closed_transcript_is_not_evidence_and_reopening_revokes_an_old_completion() {
    let f = seeded().await;
    f.svc
        .db
        .write(|tx| tx.execute("DELETE FROM agents_replay_turns WHERE chat='a'", []))
        .await
        .expect("legacy transcript");
    refused(&f).await;

    let f = seeded().await;
    f.apply("a", vec![started("t"), over(true)]).await;
    refused(&f).await;

    let f = opened().await;
    f.apply("a", vec![started("new"), completed("new")]).await;
    refused(&f).await;
}

#[tokio::test]
async fn a_different_turn_preserves_the_proof_but_late_replacement_or_removal_does_not() {
    let f = seeded().await;
    f.apply(
        "a",
        vec![
            started("another"),
            said("later", "another", false, "later"),
            completed("another"),
            over(true),
        ],
    )
    .await;
    assert!(
        f.svc
            .replay_turn("a".into(), 1, "t".into(), 2)
            .await
            .is_ok()
    );
    f.apply(
        "a",
        vec![said("answer", "t", false, "changed after completion")],
    )
    .await;
    refused(&f).await;

    let f = seeded().await;
    f.apply(
        "a",
        vec![said("tool", "elsewhere", false, "different turn")],
    )
    .await;
    refused(&f).await;
}

#[tokio::test]
async fn tool_loss_in_a_turn_blocks_replay_even_if_the_adapter_later_reports_success() {
    let f = opened().await;
    f.write("a", |tx, chat, _| {
        let mut notice = item(ChatItemBody::Notice {
            code: NoticeCode::ToolEnded,
            level: NoticeLevel::Error,
            text: String::new(),
        });
        notice.turn = Some("t".into());
        put_item(tx, chat, "warning", false, &notice)?;
        Ok(())
    })
    .await;
    f.apply("a", vec![completed("t")]).await;
    refused(&f).await;
}

#[tokio::test]
async fn deleting_the_conversation_drops_its_proof_too() {
    let f = seeded().await;
    f.svc
        .db
        .write(|tx| {
            let exists = || {
                tx.prepare("SELECT 1 FROM agents_replay_turns WHERE chat='a'")?
                    .exists([])
            };
            assert!(exists()?);
            tx.execute("DELETE FROM agents_items WHERE chat='a'", [])?;
            tx.execute("DELETE FROM agents_chats WHERE id='a'", [])?;
            assert!(!exists()?);
            Ok(())
        })
        .await
        .expect("delete");
}

#[tokio::test]
async fn accepted_before_start_is_bound_to_its_later_completed_turn() {
    use super::super::{apply_fixture::event, model::InstructionState};
    use devbox_harness::adapter::Event;
    let f = Fixture::new();
    f.running("a").await;
    f.instruct("a", "i", InstructionState::Sending).await;
    f.apply(
        "a",
        vec![
            event(Event::Accepted {
                instruction: "i".into(),
            }),
            started("t"),
            said("answer", "t", false, "finished"),
            completed("t"),
        ],
    )
    .await;
    let entries = f
        .svc
        .replay_turn("a".into(), 1, "t".into(), 1)
        .await
        .expect("completed");
    assert!(
        matches!(entries.as_slice(),[ReplayItem::User(text),ReplayItem::Answer(result)] if text=="go on" && result=="finished")
    );
}

#[tokio::test]
async fn interrupted_failed_and_quiet_turns_cannot_issue_a_completion() {
    use super::super::apply_fixture::ended;
    use devbox_harness::adapter::{FailReason, TurnEnd};
    for cause in [
        TurnEnd::Interrupted,
        TurnEnd::Quiet,
        TurnEnd::Failed {
            reason: FailReason::Other,
            message: "lost".into(),
        },
    ] {
        let f = opened().await;
        f.apply("a", vec![ended("t", cause)]).await;
        refused(&f).await;
    }
}
