use super::*;
use crate::{chat::test_fixture::Fixture, inbox::remember_result};
use devbox_core::HubMessage;
use devbox_harness::{
    adapter::{Event, FailReason, ItemUpdate, TurnBy, TurnEnd},
    model::ChatItemBody,
};
use std::sync::atomic::{AtomicUsize, Ordering};

fn item(label: &str, source: CriterionSource) -> CompletionCriterion {
    CompletionCriterion {
        label: label.into(),
        source,
    }
}

fn change(version: u32) -> TaskCriteria {
    TaskCriteria {
        id: "a".into(),
        version,
        items: vec![
            item("Manual", CriterionSource::Manual { checked: true }),
            item("Review", CriterionSource::Review { reviewed: false }),
            item(
                "Job",
                CriterionSource::Check {
                    definition: "lint".into(),
                },
            ),
            item("Result", CriterionSource::Result { task: "b".into() }),
        ],
    }
}

fn get() -> GetAgent {
    GetAgent { id: "a".into() }
}

async fn missing(_: CheckTarget) -> CheckEvidence {
    CheckEvidence::default()
}

async fn apply(f: &Fixture, at_ms: i64, events: Vec<Event>) {
    use crate::chat::apply::{Change, apply};
    f.write("b", move |tx, chat, task| {
        chat.record.started = true;
        let changes = events
            .into_iter()
            .map(|event| Change::Event { at_ms, event })
            .collect();
        apply(tx, chat, task, changes).expect("conversation events");
        Ok(())
    })
    .await;
}

fn started(turn: &str) -> Event {
    Event::TurnStarted {
        turn: turn.into(),
        by: TurnBy::User,
        quiet: false,
    }
}

async fn answered(f: &Fixture) {
    apply(
        f,
        100,
        vec![
            started("first"),
            Event::Item(ItemUpdate {
                key: "reply".into(),
                open: false,
                turn: Some("first".into()),
                body: ChatItemBody::Answer {
                    text: "ok".into(),
                    questions: vec![],
                },
            }),
            Event::TurnEnded {
                turn: "first".into(),
                end: TurnEnd::Completed,
            },
        ],
    )
    .await;
}

#[tokio::test]
async fn only_committed_criteria_advance_the_version_or_publish() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    f.chat("b", AgentState::Idle).await;
    let mut events = f.svc.hub.subscribe("agents.changed");
    let empty = f.svc.criteria(get(), missing).await.expect("initial");
    assert_eq!(empty.version, 0);
    assert!(empty.items.is_empty());
    let initial = f.dump("a").await;
    let done = f.svc.set_criteria(change(0)).await.expect("write");
    assert!(
        matches!(events.recv().await, Some(HubMessage::Event {rev, ..}) if rev.to_string()==done.rev)
    );
    assert_eq!(initial, f.dump("a").await);
    let rev = f.svc.db.rev();
    let stale = f.svc.set_criteria(change(0)).await;
    assert!(matches!(stale, Err(Fail::Domain(AgentsError::ListChanged))));
    for label in ["", "  ", "task\nline", &"a".repeat(1025)] {
        let mut bad = change(1);
        bad.items[0].label = label.into();
        assert!(f.svc.set_criteria(bad).await.is_err());
    }
    let mut bad = change(1);
    bad.items[2].source = CriterionSource::Check {
        definition: "".into(),
    };
    assert!(f.svc.set_criteria(bad).await.is_err());
    assert_eq!(f.svc.db.rev(), rev);
    let mut clear = change(1);
    clear.items.clear();
    let done = f
        .svc
        .set_criteria(clear)
        .await
        .expect("remove every condition");
    assert!(
        matches!(events.recv().await, Some(HubMessage::Event {rev, ..}) if rev.to_string()==done.rev)
    );
    let cleared = f.again().criteria(get(), missing).await.expect("restart");
    assert_eq!(cleared.version, 2);
    assert!(cleared.items.is_empty());
    assert!(f.svc.set_criteria(change(0)).await.is_err());
}

#[tokio::test]
async fn repeated_checks_share_one_live_lookup_and_results_require_a_receipt() {
    use CriterionStatus::*;
    let f = Fixture::new();
    let a = f.chat("a", AgentState::Running).await;
    f.chat("b", AgentState::Idle).await;
    let mut p = change(0);
    p.items.push(item("Same check", p.items[2].source.clone()));
    f.svc.set_criteria(p).await.expect("write");
    let calls = AtomicUsize::new(0);
    let view = f
        .svc
        .criteria(get(), |target| {
            calls.fetch_add(1, Ordering::Relaxed);
            assert_eq!(target.task, "a");
            assert_eq!(target.workdir, a.workdir);
            assert_eq!(target.definition, "lint");
            async {
                CheckEvidence {
                    run_id: Some("r".into()),
                    status: ChangedAfter,
                }
            }
        })
        .await
        .expect("resolve");
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert_eq!(view.items[2].run_id.as_deref(), Some("r"));
    assert_eq!(
        view.items.iter().map(|i| i.status).collect::<Vec<_>>(),
        [Passed, Pending, ChangedAfter, Pending, ChangedAfter]
    );
    answered(&f).await;
    let row = f
        .svc
        .criteria(get(), missing)
        .await
        .expect("current")
        .items
        .remove(3);
    assert_eq!(row.status, Passed);
    assert!(
        row.result_mark
            .as_deref()
            .expect("receipt")
            .starts_with("answer:1:")
    );
    assert_eq!(row.result_ms, Some(100));
    f.svc
        .db
        .write(|tx| tx.execute_batch("UPDATE agents_chats SET generation=2 WHERE id='b'"))
        .await
        .expect("new generation");
    assert_eq!(
        f.svc
            .criteria(get(), missing)
            .await
            .expect("unknown generation")
            .items[3]
            .status,
        Unknown
    );
}

#[tokio::test]
async fn a_recovered_child_answer_counts_for_its_last_turn_only() {
    use CriterionStatus::*;
    let f = Fixture::new();
    f.chat("a", AgentState::Idle).await;
    f.chat("b", AgentState::Idle).await;
    f.svc.set_criteria(change(0)).await.expect("write");
    f.write("b", |tx, chat, _| {
        chat.record.last_child_turn = Some((1, "last".into()));
        tx.execute_batch(
            "INSERT INTO agents_news(id,parent,number,task,generation,turn,answer,what,mark,at_ms)
            VALUES (1,'a',1,'b',1,'last','answer','finished','1:last',123)",
        )?;
        remember_result(tx, "b", "news:1", 123, "pending")
    })
    .await;
    assert_eq!(
        f.svc.criteria(get(), missing).await.expect("pending").items[3].status,
        Pending
    );
    f.svc
        .db
        .write(|tx| remember_result(tx, "b", "news:1", 123, "result"))
        .await
        .expect("recover");
    assert_eq!(
        f.svc.criteria(get(), missing).await.expect("receipt").items[3].status,
        Passed
    );
    f.write("b", |_, chat, _| {
        chat.record.last_child_turn = Some((1, "next".into()));
        Ok(())
    })
    .await;
    assert_eq!(
        f.svc.criteria(get(), missing).await.expect("next").items[3].status,
        Unknown
    );
}

#[tokio::test]
async fn a_terminal_result_is_bound_to_the_activity_that_reported_it() {
    use CriterionStatus::*;
    let f = Fixture::new();
    f.chat("a", AgentState::Idle).await;
    let mut b = crate::chat::test_fixture::task("b", "cli", AgentState::Idle);
    b.activity_seq = 4;
    b.attention = Some(crate::Attention {
        kind: "idle".into(),
        message: "ok".into(),
        at_ms: 5,
        seq: Some(4),
        previous_idle: None,
        request: None,
    });
    let original = b.clone();
    f.svc
        .db
        .write(move |tx| {
            store::put(tx, &original)?;
            crate::inbox::terminal_result(tx, &original)
        })
        .await
        .expect("receipt");
    f.svc.set_criteria(change(0)).await.expect("write");
    assert_eq!(
        f.svc
            .criteria(get(), missing)
            .await
            .expect("terminal")
            .items[3]
            .status,
        Passed
    );
    b.activity_seq += 1;
    f.svc
        .db
        .write(move |tx| store::put(tx, &b))
        .await
        .expect("new activity");
    assert_eq!(
        f.svc
            .criteria(get(), missing)
            .await
            .expect("unconfirmed")
            .items[3]
            .status,
        Unknown
    );
}

#[tokio::test]
async fn a_closed_task_keeps_its_unmet_review_and_result_without_claiming_a_check() {
    use CriterionStatus::*;
    let f = Fixture::new();
    let mut a = f.chat("a", AgentState::Running).await;
    f.chat("b", AgentState::Idle).await;
    f.svc.set_criteria(change(0)).await.expect("write");
    a.state = AgentState::Closed;
    a.closed_ms = Some(200);
    answered(&f).await;
    let closing = a.clone();
    let failed = f
        .svc
        .db
        .write(move |tx| {
            store::put(tx, &closing)?;
            tx.execute_batch("INSERT INTO missing VALUES(1)")
        })
        .await;
    assert!(failed.is_err());
    assert_eq!(
        f.svc
            .criteria(get(), missing)
            .await
            .expect("rolled back")
            .closed_ms,
        None
    );
    f.svc
        .db
        .write(move |tx| {
            store::put(tx, &a)?;
            remember_result(tx, "b", "news:2", 300, "failed")?;
            a.title = "later".into();
            store::put(tx, &a)
        })
        .await
        .expect("close and rename");
    let view = f
        .again()
        .criteria(get(), |_| async { panic!("never probe a closed worktree") })
        .await
        .expect("history");
    assert_eq!(view.closed_ms, Some(200));
    assert_eq!(
        view.items.iter().map(|i| i.status).collect::<Vec<_>>(),
        [Passed, Pending, Unknown, Passed]
    );
    assert!(
        view.items[3]
            .result_mark
            .as_deref()
            .expect("first receipt")
            .starts_with("answer:1:")
    );
    assert!(matches!(
        f.svc.set_criteria(change(1)).await,
        Err(Fail::Domain(AgentsError::BadState { .. }))
    ));
}

#[tokio::test]
async fn new_user_work_supersedes_a_completed_result_even_when_it_fails_or_stops() {
    use CriterionStatus::*;
    for (end, status) in [
        (
            TurnEnd::Failed {
                reason: FailReason::Other,
                message: "error".into(),
            },
            Failed,
        ),
        (TurnEnd::Interrupted, Unknown),
    ] {
        let f = Fixture::new();
        let mut a = f.chat("a", AgentState::Idle).await;
        f.chat("b", AgentState::Idle).await;
        f.svc.set_criteria(change(0)).await.expect("write");
        answered(&f).await;
        assert_eq!(
            f.svc.criteria(get(), missing).await.expect("first").items[3].status,
            Passed
        );
        apply(&f, 200, vec![started("second")]).await;
        assert_eq!(
            f.svc.criteria(get(), missing).await.expect("running").items[3].status,
            Pending
        );
        apply(
            &f,
            201,
            vec![Event::TurnEnded {
                turn: "second".into(),
                end,
            }],
        )
        .await;
        assert_eq!(
            f.svc.criteria(get(), missing).await.expect("second").items[3].status,
            status
        );
        a.state = AgentState::Closed;
        a.closed_ms = Some(210);
        f.svc
            .db
            .write(move |tx| store::put(tx, &a))
            .await
            .expect("closed");
        let row = f
            .svc
            .criteria(get(), missing)
            .await
            .expect("history")
            .items
            .remove(3);
        assert_eq!(row.status, status);
        assert!(row.result_mark.is_none());
    }
}

#[tokio::test]
async fn stored_verdicts_are_not_live_evidence_and_damaged_json_cannot_block_closing() {
    let f = Fixture::new();
    let mut a = f.chat("a", AgentState::Idle).await;
    f.svc.set_criteria(change(0)).await.expect("write");
    f.svc.db.write(|tx| tx.execute_batch("UPDATE agents_criteria SET body=json_set(body,'$.closedMs',50,'$.items[2].status','passed','$.items[2].runId','made-up')")).await.expect("stale");
    let view = f
        .svc
        .criteria(get(), missing)
        .await
        .expect("current sources");
    assert_eq!(view.closed_ms, None);
    assert_eq!(view.items[2].status, CriterionStatus::Unknown);
    assert_eq!(view.items[2].run_id, None);
    f.svc
        .db
        .write(|tx| tx.execute_batch("UPDATE agents_criteria SET body='broken'"))
        .await
        .expect("damaged");
    assert!(f.svc.criteria(get(), missing).await.is_err());
    a.state = AgentState::Closed;
    a.closed_ms = Some(300);
    f.svc
        .db
        .write(move |tx| store::put(tx, &a))
        .await
        .expect("close despite unreadable criteria");
    assert_eq!(
        f.svc.get("a").await.expect("closed").state,
        AgentState::Closed
    );
}

#[tokio::test(start_paused = true)]
async fn one_eight_second_budget_for_every_definition() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    let mut p = change(0);
    p.items = (0..32)
        .map(|n| {
            item(
                "Job",
                CriterionSource::Check {
                    definition: n.to_string(),
                },
            )
        })
        .collect();
    f.svc.set_criteria(p).await.expect("write");
    let calls = AtomicUsize::new(0);
    let view = f
        .svc
        .criteria(get(), |_| {
            calls.fetch_add(1, Ordering::Relaxed);
            async {
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                CheckEvidence {
                    run_id: Some("r".into()),
                    status: CriterionStatus::Passed,
                }
            }
        })
        .await
        .expect("partial");
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    assert_eq!(view.items[0].status, CriterionStatus::Passed);
    assert!(
        view.items[1..]
            .iter()
            .all(|row| row.status == CriterionStatus::Unknown && row.run_id.is_none())
    );
}

#[tokio::test]
async fn bad_reference_values_do_not_roll_back_an_unrelated_close() {
    for sql in [
        "UPDATE agents_tasks SET body='bad json' WHERE id='b'",
        "UPDATE agents_tasks SET body=json_set(body,'$.id','wrong') WHERE id='b'",
        "UPDATE agents_tasks SET body=x'0102' WHERE id='b'",
        "UPDATE agents_attention SET result_ms='bad' WHERE task='b'",
    ] {
        let f = Fixture::new();
        let mut a = f.chat("a", AgentState::Idle).await;
        f.chat("b", AgentState::Idle).await;
        answered(&f).await;
        f.svc.set_criteria(change(0)).await.expect("write");
        f.svc
            .db
            .write(move |tx| tx.execute_batch(sql))
            .await
            .expect("damaged reference");
        assert_eq!(
            f.svc.criteria(get(), missing).await.expect("read").items[3].status,
            CriterionStatus::Unknown
        );
        a.state = AgentState::Closed;
        a.closed_ms = Some(230);
        f.svc
            .db
            .write(move |tx| store::put(tx, &a))
            .await
            .expect("close");
        let saved = f.again().criteria(get(), missing).await.expect("history");
        assert_eq!(saved.closed_ms, Some(230));
        assert_eq!(saved.items[3].status, CriterionStatus::Unknown);
    }
}

#[tokio::test]
async fn a_database_failure_still_rolls_back_close_and_criteria_together() {
    let f = Fixture::new();
    let mut a = f.chat("a", AgentState::Idle).await;
    f.chat("b", AgentState::Idle).await;
    answered(&f).await;
    f.svc.set_criteria(change(0)).await.expect("write");
    a.state = AgentState::Closed;
    a.closed_ms = Some(230);
    let result = f
        .svc
        .db
        .write(move |tx| {
            tx.execute_batch("DROP TABLE agents_attention")?;
            store::put(tx, &a)
        })
        .await;
    assert!(result.is_err());
    let view = f.svc.criteria(get(), missing).await.expect("rollback");
    assert_eq!(view.closed_ms, None);
    assert_eq!(view.items[3].status, CriterionStatus::Passed);
}
