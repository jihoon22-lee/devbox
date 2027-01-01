use super::*;
use crate::chat::{
    again_tests::family,
    apply::Change,
    model::UsedTrust,
    news_tests::{news, take},
};
use devbox_harness::adapter::{Open, QuotaSignal};

const RESET: i64 = 12_000;
fn quota(signal: QuotaSignal) -> Change {
    Change::Quota { at_ms: 7, signal }
}
fn window(turn: &str) -> Change {
    quota(QuotaSignal::Window {
        turn: turn.into(),
        earliest_ms: 8_000,
        reset_ms: RESET,
    })
}
fn usage(turn: &str) -> Change {
    quota(QuotaSignal::Reached { turn: turn.into() })
}
fn failed(turn: &str, reason: FailReason) -> Change {
    ended(
        turn,
        TurnEnd::Failed {
            reason,
            message: "usageLimitExceeded 429".into(),
        },
    )
}

async fn active() -> Fixture {
    let f = Fixture::new();
    f.running("a").await;
    f.write("a", |_, chat, task| {
        chat.record.folder = task.workdir.clone();
        chat.record.open = Some(Open {
            folder: task.workdir.clone().into(),
            generation: 1,
            ..Default::default()
        });
        chat.record.trust = Some(UsedTrust::default());
        chat.record.sends = 1;
        Ok(())
    })
    .await;
    begin(&f, "request", "one").await;
    f
}

#[tokio::test]
async fn workflow_reset_is_the_confirmed_usage_turn_and_remains_readable_after_its_time() {
    let f = active().await;
    f.apply("a", vec![window("one")]).await;
    assert_eq!(f.svc.workflow_reset("a").await.expect("no failure"), None);
    assert!(f.svc.workflow_automatic("a", Some(RESET)).await.is_err());
    f.apply(
        "a",
        vec![usage("one"), failed("one", FailReason::UsageLimit)],
    )
    .await;
    let before = f.dump("a").await;
    assert_eq!(
        f.again().workflow_reset("a").await.expect("confirmed"),
        Some(RESET)
    );
    f.svc
        .workflow_automatic("a", Some(RESET))
        .await
        .expect("same grant");
    assert!(
        f.svc
            .workflow_automatic("a", Some(RESET + 1))
            .await
            .is_err()
    );
    assert!(f.svc.workflow_automatic("a", None).await.is_err());
    assert_eq!(before, f.dump("a").await);
    f.apply("a", vec![quota(QuotaSignal::Clear)]).await;
    assert_eq!(f.svc.workflow_reset("a").await.expect("cleared"), None);
    assert!(f.svc.workflow_automatic("a", Some(RESET)).await.is_err());
}

#[tokio::test]
async fn workflow_reset_never_uses_other_turns_generations_budget_or_login_failures() {
    for (observations, reason) in [
        (vec![window("one")], FailReason::UsageLimit),
        (vec![usage("one")], FailReason::UsageLimit),
        (vec![window("other"), usage("one")], FailReason::UsageLimit),
        (vec![window("one"), usage("other")], FailReason::UsageLimit),
        (
            vec![window("one"), quota(QuotaSignal::Clear), usage("one")],
            FailReason::UsageLimit,
        ),
        (vec![window("one"), usage("one")], FailReason::SignIn),
        (vec![window("one"), usage("one")], FailReason::Server),
        (
            vec![
                Change::Quota {
                    at_ms: 8_000,
                    signal: QuotaSignal::Window {
                        turn: "one".into(),
                        earliest_ms: 8_000,
                        reset_ms: RESET,
                    },
                },
                usage("one"),
            ],
            FailReason::UsageLimit,
        ),
    ] {
        let f = active().await;
        f.apply("a", observations).await;
        f.apply("a", vec![failed("one", reason)]).await;
        assert_eq!(f.svc.workflow_reset("a").await.expect("read"), None);
        assert!(f.svc.workflow_automatic("a", None).await.is_err());
        assert!(f.svc.workflow_automatic("a", Some(RESET)).await.is_err());
    }
    let f = active().await;
    f.apply(
        "a",
        vec![
            usage("one"),
            failed("one", FailReason::UsageLimit),
            window("one"),
        ],
    )
    .await;
    assert_eq!(
        f.svc.workflow_reset("a").await.expect("late snapshot"),
        Some(RESET)
    );
    f.svc
        .db
        .write(|tx| tx.execute("UPDATE agents_chats SET generation=2 WHERE id='a'", []))
        .await
        .expect("replacement");
    assert_eq!(f.svc.workflow_reset("a").await.expect("stale"), None);
    assert!(f.svc.workflow_automatic("a", Some(RESET)).await.is_err());
}

#[tokio::test]
async fn workflow_automatic_rejects_an_unresolved_turn_pause_or_intervention() {
    let f = active().await;
    assert!(f.svc.workflow_automatic("a", None).await.is_err());
    f.apply(
        "a",
        vec![said("answer", "one", false, "done"), completed("one")],
    )
    .await;
    f.svc.workflow_automatic("a", None).await.expect("success");
    assert!(
        f.svc
            .workflow_latest_is("a", "request")
            .await
            .expect("latest")
    );
    assert!(!f.svc.workflow_latest_is("a", "other").await.expect("other"));
    f.write("a", |_, chat, _| {
        chat.record.paused = Some(PauseReason::User);
        Ok(())
    })
    .await;
    assert!(f.svc.workflow_automatic("a", None).await.is_err());
    assert!(
        !f.svc
            .workflow_latest_is("a", "request")
            .await
            .expect("paused")
    );
    f.write("a", |_, chat, _| {
        chat.record.paused = None;
        Ok(())
    })
    .await;
    begin(&f, "user", "two").await;
    f.apply("a", vec![ended("two", TurnEnd::Interrupted)]).await;
    assert!(
        !f.svc
            .workflow_latest_is("a", "request")
            .await
            .expect("replaced")
    );
    assert!(f.svc.workflow_automatic("a", None).await.is_err());
}

#[tokio::test]
async fn workflow_news_is_bound_to_the_direct_child_and_does_not_consume_unread_results() {
    let f = family().await;
    assert_eq!(f.svc.workflow_news("p", "b").await.expect("owned"), None);
    assert!(f.svc.workflow_news("a", "b").await.is_err());
    f.apply(
        "b",
        vec![
            started("one"),
            said("a1", "one", false, "answer"),
            completed("one"),
        ],
    )
    .await;
    let first = f
        .svc
        .workflow_news("p", "b")
        .await
        .expect("owned")
        .expect("finished");
    assert_eq!(first.1, 7);
    assert_eq!(news(&f).await[0].id, first.0);
    take(&f, vec![first.0]).await;
    assert_eq!(
        f.svc.workflow_news("p", "b").await.expect("taken"),
        Some(first)
    );
    f.apply("b", vec![said("late", "one", false, "revision")])
        .await;
    let revised = f
        .svc
        .workflow_news("p", "b")
        .await
        .expect("owned")
        .expect("revision");
    assert!(revised.0 > first.0);
    f.apply("b", vec![started("two"), failed("two", FailReason::Server)])
        .await;
    let failure = f
        .svc
        .workflow_news("p", "b")
        .await
        .expect("owned")
        .expect("failure");
    assert!(failure.0 > revised.0);
    f.apply(
        "a",
        vec![started("stop"), ended("stop", TurnEnd::Interrupted)],
    )
    .await;
    f.apply("c", vec![started("quiet"), ended("quiet", TurnEnd::Quiet)])
        .await;
    assert_eq!(f.svc.workflow_news("p", "a").await.expect("stopped"), None);
    assert_eq!(f.svc.workflow_news("p", "c").await.expect("quiet"), None);
    f.apply("c", vec![started("unknown"), over(false)]).await;
    assert_eq!(f.svc.workflow_news("p", "c").await.expect("lost"), None);
    f.svc
        .db
        .write(|tx| {
            tx.execute(
                "UPDATE agents_children SET state='returned' WHERE task='b'",
                [],
            )
        })
        .await
        .expect("unbound");
    assert!(f.svc.workflow_news("p", "b").await.is_err());
}

async fn allowed(f: &Fixture, marker: &str) -> bool {
    let cause = Some(("a".into(), marker.to_owned()));
    f.write("a", move |tx, chat, task| {
        crate::chat::workflow::admit(
            tx,
            chat,
            task,
            devbox_workflows::DeliveryCondition {
                reset_ms: None,
                prerequisite: cause,
                delegation: None,
            },
        )
    })
    .await
}

#[tokio::test]
async fn a_queued_instruction_cannot_supply_the_current_turn_for_automatic_approval() {
    use crate::chat::queue_tests::{asked, send_next};
    let f = active().await;
    let first = f.svc.workflow_prerequisite("a").await.expect("live turn");
    assert_eq!(first.1, WorkStatus::Running);
    asked(&f, "a", "queued", crate::SubmitHow::Queue).await;
    let inspected = f.svc.workflow_prerequisite("a").await;
    assert!(inspected.is_err());
    // Ordinary workflow waits can still follow the most recent reservation.
    let queued = f.svc.workflow_wait("a").await.expect("ordinary wait");
    assert_ne!(queued.0, first.0);
    assert_eq!(queued.1, WorkStatus::Running);
    f.apply("a", vec![completed("one")]).await;
    assert_eq!(send_next(&f, "a").await.as_deref(), Some("queued"));
    f.write("a", |tx, chat, _| {
        let (_, mut row) = chats::instruction(tx, "queued")?.expect("sending");
        row.stored.as_mut().expect("body").sent_with = Some((chat.generation, Default::default()));
        chats::put_instruction(tx, chat, &row)
    })
    .await;
    f.apply(
        "a",
        vec![
            event(Event::Accepted {
                instruction: "queued".into(),
            }),
            started("two"),
            completed("two"),
        ],
    )
    .await;
    assert_eq!(
        f.svc.workflow_wait("a").await.expect("completed"),
        (queued.0.clone(), WorkStatus::Success)
    );
    assert!(allowed(&f, &queued.0).await, "the later turn did succeed");
    assert!(!allowed(&f, &first.0).await);
}

#[tokio::test]
async fn automatic_approval_needs_the_accepted_instruction_of_the_current_user_turn() {
    let f = active().await;
    let original = f.row("a").await.record;
    for mode in [
        "paused",
        "quiet",
        "tool",
        "unrelated",
        "unconfirmed",
        "pending",
    ] {
        let saved = original.clone();
        f.write("a", move |_, chat, _| {
            chat.record = saved;
            let turn = chat.record.turn.as_mut().expect("active");
            match mode {
                "paused" => chat.record.paused = Some(PauseReason::User),
                "quiet" => turn.quiet = true,
                "tool" => turn.by = devbox_harness::adapter::TurnBy::Tool,
                "unrelated" => turn.id = "another".into(),
                "unconfirmed" => chat.record.lost_turn = true,
                _ => chat.record.awaiting_turn = Some("request".into()),
            }
            Ok(())
        })
        .await;
        assert!(f.svc.workflow_prerequisite("a").await.is_err(), "{mode}");
    }
}

#[tokio::test]
async fn workflow_automatic_rechecks_the_prerequisite_in_the_delivery_transaction() {
    let f = active().await;
    let (marker, status) = f.svc.workflow_wait("a").await.expect("pending");
    assert_eq!(status, WorkStatus::Running);
    assert!(!allowed(&f, &marker).await);
    f.apply("a", vec![completed("one")]).await;
    assert!(allowed(&f, &marker).await);
    f.write("a", |_, chat, _| {
        chat.record.paused = Some(PauseReason::User);
        Ok(())
    })
    .await;
    assert!(!allowed(&f, &marker).await);
    f.write("a", |_, chat, _| {
        chat.record.paused = None;
        Ok(())
    })
    .await;
    begin(&f, "newer", "two").await;
    f.apply("a", vec![completed("two")]).await;
    let next = f.svc.workflow_wait("a").await.expect("new selection").0;
    assert!(!allowed(&f, &marker).await);
    assert!(allowed(&f, &next).await);
    begin(&f, "other", "three").await;
    f.apply("a", vec![failed("three", FailReason::SignIn)])
        .await;
    let latest = f.svc.workflow_wait("a").await.expect("failed selection").0;
    assert!(!allowed(&f, &latest).await);
}

#[tokio::test]
async fn workflow_automatic_reserves_a_future_reset_but_cannot_dispatch_early() {
    let f = active().await;
    let future = crate::service::now_ms() + 86_400_000;
    let observation = quota(QuotaSignal::Window {
        turn: "one".into(),
        earliest_ms: future,
        reset_ms: future,
    });
    f.apply(
        "a",
        vec![
            observation,
            usage("one"),
            failed("one", FailReason::UsageLimit),
        ],
    )
    .await;
    f.svc
        .workflow_automatic("a", Some(future))
        .await
        .expect("can review");
    assert!(
        !f.write("a", move |tx, chat, task| crate::chat::workflow::admit(
            tx,
            chat,
            task,
            devbox_workflows::DeliveryCondition {
                reset_ms: Some(future),
                prerequisite: None,
                delegation: None,
            }
        ))
        .await
    );
}

#[tokio::test]
async fn workflow_automatic_cannot_borrow_an_older_success_after_an_unmatched_failure() {
    let f = active().await;
    f.apply("a", vec![completed("one")]).await;
    assert!(
        f.svc
            .workflow_latest_is("a", "request")
            .await
            .expect("complete")
    );
    f.apply(
        "a",
        vec![
            started("unexpected"),
            failed("unexpected", FailReason::SignIn),
        ],
    )
    .await;
    assert!(
        !f.svc
            .workflow_latest_is("a", "request")
            .await
            .expect("replaced")
    );
    assert!(f.svc.workflow_automatic("a", None).await.is_err());
}

async fn delegated(f: &Fixture, condition: devbox_workflows::DelegationCondition) -> bool {
    f.write("a", move |tx, chat, task| {
        crate::chat::workflow::admit(
            tx,
            chat,
            task,
            devbox_workflows::DeliveryCondition {
                reset_ms: None,
                prerequisite: None,
                delegation: Some(condition),
            },
        )
    })
    .await
}

#[tokio::test]
async fn workflow_automatic_rechecks_the_direct_child_revision_and_generation_at_delivery() {
    use crate::workflow::news_cause;
    use devbox_workflows::DelegationCondition;
    let f = active().await;
    f.apply("a", vec![completed("one")]).await;
    f.running("b").await;
    f.write("b",|tx,_,task| {
        task.delegated_by=Some("a".into());
        tx.execute_batch(r#"INSERT INTO agents_lines VALUES ('l',1);
            INSERT INTO agents_delegation VALUES ('a','l',1,0,'{"next":2,"pairs":[],"refused":null}');
            INSERT INTO agents_children(parent,number,line,state,task,request,body)
            VALUES ('a',1,'l','bound','b','two','{}');"#)
    }).await;
    f.apply(
        "b",
        vec![
            started("one"),
            said("ans", "one", false, "response"),
            completed("one"),
        ],
    )
    .await;
    let first = f
        .svc
        .workflow_news("a", "b")
        .await
        .expect("direct")
        .expect("finished")
        .0;
    let grant = |id| DelegationCondition {
        child: "b".into(),
        point: 0,
        accepted_ms: 7,
        cause: news_cause("a", "b", id),
    };
    assert!(delegated(&f, grant(first)).await);
    assert!(
        !delegated(
            &f,
            DelegationCondition {
                point: first,
                ..grant(first)
            }
        )
        .await
    );
    assert!(
        !delegated(
            &f,
            DelegationCondition {
                accepted_ms: 8,
                ..grant(first)
            }
        )
        .await
    );
    assert!(
        !delegated(
            &f,
            DelegationCondition {
                child: "c".into(),
                ..grant(first)
            }
        )
        .await
    );
    assert!(
        !delegated(
            &f,
            DelegationCondition {
                cause: news_cause("other", "b", first),
                ..grant(first)
            }
        )
        .await
    );
    f.apply("b", vec![said("late", "one", false, "revision")])
        .await;
    let next = f
        .svc
        .workflow_news("a", "b")
        .await
        .expect("direct")
        .expect("recovered")
        .0;
    assert!(next > first);
    assert!(!delegated(&f, grant(first)).await);
    assert!(delegated(&f, grant(next)).await);
    f.apply("b", vec![started("two"), failed("two", FailReason::Server)])
        .await;
    let failure = f
        .svc
        .workflow_news("a", "b")
        .await
        .expect("direct")
        .expect("failure")
        .0;
    assert!(!delegated(&f, grant(next)).await);
    assert!(delegated(&f, grant(failure)).await);
    f.svc
        .db
        .write(|tx| tx.execute("UPDATE agents_chats SET generation=2 WHERE id='b'", []))
        .await
        .expect("later generation");
    assert!(!delegated(&f, grant(failure)).await);
    f.svc
        .db
        .write(|tx| tx.execute("DELETE FROM agents_news WHERE task='b'", []))
        .await
        .expect("removed");
    assert!(!delegated(&f, grant(failure)).await);
}

#[test]
fn workflow_news_cause_cannot_move_to_another_typed_tuple() {
    use crate::workflow::news_cause;
    let cause = news_cause("ab", "c", 21);
    let digest = cause.strip_prefix("auto-").expect("automatic");
    assert_eq!(digest.len(), 64);
    assert!(
        digest
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    assert_eq!(cause, news_cause("ab", "c", 21));
    assert_ne!(cause, news_cause("a", "bc", 21));
    assert_ne!(cause, news_cause("ab", "c", 22));
}
