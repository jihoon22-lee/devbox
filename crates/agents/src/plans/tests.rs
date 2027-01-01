use super::*;
use crate::{
    chat::{
        apply::{Change, apply},
        store as chat_store,
        test_fixture::{Fixture, answer, item},
    },
    task_info::PlanProgress,
};
use devbox_core::HubMessage;
use devbox_harness::{
    adapter::{Event, ItemUpdate},
    model::{ChatItemBody, ChatPlanProgress, ChatPlanStep},
};

fn query(source: PlanSource, version: Option<u32>) -> GetPlan {
    GetPlan {
        id: "a".into(),
        source,
        version,
    }
}
fn edit(version: u32, text: &str) -> EditPlan {
    EditPlan {
        id: "a".into(),
        version,
        steps: vec![PlanStep {
            text: text.into(),
            status: PlanProgress::Pending,
        }],
    }
}
async fn progress(f: &Fixture, status: ChatPlanProgress, at_ms: i64) {
    f.write("a", move |tx, chat, task| {
        chat.record.started = true;
        let event = Event::Item(ItemUpdate {
            key: "p".into(),
            turn: None,
            open: false,
            body: ChatItemBody::Plan {
                text: match status {
                    ChatPlanProgress::Completed => "[x] first",
                    ChatPlanProgress::InProgress => "[~] first",
                    _ => "[ ] first",
                }
                .into(),
                steps: Some(vec![ChatPlanStep {
                    text: "first".into(),
                    status,
                }]),
            },
        });
        apply(tx, chat, task, vec![Change::Event { at_ms, event }]).expect("receive");
        Ok(())
    })
    .await;
}
#[tokio::test]
async fn tool_and_user_versions_are_independent_and_replay_is_idempotent() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    let mut events = f.svc.hub.subscribe("agents.changed");
    assert_eq!(
        f.svc
            .plan(query(PlanSource::User, None))
            .await
            .expect("empty")
            .latest,
        0
    );
    f.svc.set_plan(edit(0, "user")).await.expect("add");
    assert!(matches!(
        events.recv().await,
        Some(HubMessage::Event { .. })
    ));
    assert!(matches!(
        f.svc.set_plan(edit(0, "racing edit")).await,
        Err(Fail::Domain(AgentsError::ListChanged))
    ));
    progress(&f, ChatPlanProgress::InProgress, 101).await;
    progress(&f, ChatPlanProgress::InProgress, 102).await;
    progress(&f, ChatPlanProgress::Completed, 103).await;
    let first = f
        .svc
        .plan(query(PlanSource::Tool, Some(1)))
        .await
        .expect("first");
    let current = f
        .svc
        .plan(query(PlanSource::Tool, None))
        .await
        .expect("latest");
    assert_eq!(first.latest, 2);
    assert_eq!(first.plan.steps[0].status, PlanProgress::InProgress);
    assert_eq!(current.plan.steps[0].status, PlanProgress::Completed);
    assert_eq!(current.plan.position, first.plan.position);
    assert_eq!(current.plan.generation, Some(1));
    assert_eq!(current.plan.at_ms, 103);
    assert_eq!(
        f.svc
            .plan(query(PlanSource::User, None))
            .await
            .expect("mine")
            .plan
            .steps[0]
            .text,
        "user"
    );
    assert!(f.svc.plan(query(PlanSource::User, Some(9))).await.is_err());
    assert!(f.svc.plan(query(PlanSource::Tool, Some(0))).await.is_err());
}

#[tokio::test]
async fn personal_steps_are_bounded_and_an_old_editor_cannot_write_to_a_closed_task() {
    let f = Fixture::new();
    f.chat("a", AgentState::Idle).await;
    for text in ["  ".to_string(), "a\0b".into(), "한".repeat(350)] {
        assert!(f.svc.set_plan(edit(0, &text)).await.is_err());
    }
    let mut oversized = edit(0, "x");
    oversized.steps = vec![oversized.steps[0].clone(); 65];
    assert!(f.svc.set_plan(oversized).await.is_err());
    f.svc.set_plan(edit(0, "first")).await.expect("add");
    f.write("a", |_, _, task| {
        task.state = AgentState::Closed;
        task.closed_ms = Some(100);
        Ok(())
    })
    .await;
    assert!(f.svc.set_plan(edit(1, "changed")).await.is_err());
    let read = f
        .svc
        .plan(query(PlanSource::User, None))
        .await
        .expect("history");
    assert_eq!(read.plan.steps[0].text, "first");
}

#[tokio::test]
async fn outline_has_only_anchors_with_compact_labels_and_stable_paging() {
    let f = Fixture::new();
    f.chat("a", AgentState::Idle).await;
    f.write("a", |tx, chat, _| {
        for index in 0..57 {
            let row = answer(&format!(
                "항목 {index} {}never-return-this-suffix",
                "가".repeat(130)
            ));
            chat_store::put_item(tx, chat, &format!("answer-{index}"), false, &row)?;
        }
        let private = item(ChatItemBody::Thinking {
            text: "private details".into(),
        });
        chat_store::put_item(tx, chat, "thinking", false, &private)?;
        chat_store::put_item(tx, chat, "long", false, &answer(&"x".repeat(400_000)))?;
        Ok(())
    })
    .await;
    let request = |before| GetOutline {
        id: "a".into(),
        before,
    };
    let recent = f
        .svc
        .outline(request(None), str::to_owned)
        .await
        .expect("recent");
    assert_eq!(recent.rows.len(), 48);
    assert_eq!(recent.rows[0].position, 59);
    assert!(recent.rows[0].label.is_empty());
    assert!(
        recent
            .rows
            .iter()
            .all(|row| row.kind == AnchorKind::Answer && row.label.chars().count() <= 96)
    );
    assert!(recent.rows[1].label.starts_with("항목 56"));
    let page = recent.before.expect("before");
    f.write("a", |tx, chat, _| {
        chat_store::put_item(tx, chat, "new", false, &answer("arrived"))
    })
    .await;
    let old = f
        .svc
        .outline(request(Some(page)), str::to_owned)
        .await
        .expect("earlier");
    assert_eq!(old.rows.len(), 10);
    assert_eq!(old.rows.last().expect("first").position, 1);
    assert!(old.before.is_none());
    assert!(
        f.svc
            .outline(request(Some(0)), str::to_owned)
            .await
            .is_err()
    );
    assert!(
        !serde_json::to_string(&recent)
            .expect("wire")
            .contains("never-return-this-suffix")
    );
}

#[tokio::test]
async fn clearing_a_tool_plan_keeps_the_previous_version_while_prose_does_not_claim_progress() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    progress(&f, ChatPlanProgress::InProgress, 100).await;
    f.write("a", |tx, chat, task| {
        let body = |text: &str, steps| Change::Event {
            at_ms: 102,
            event: Event::Item(ItemUpdate {
                key: "p".into(),
                turn: None,
                open: false,
                body: ChatItemBody::Plan {
                    text: text.into(),
                    steps,
                },
            }),
        };
        apply(
            tx,
            chat,
            task,
            vec![
                body("not machine readable", None),
                body("", Some(Vec::new())),
            ],
        )
        .expect("clear");
        Ok(())
    })
    .await;
    let latest = f
        .svc
        .plan(query(PlanSource::Tool, None))
        .await
        .expect("empty revision");
    assert_eq!(latest.latest, 2);
    assert!(latest.plan.steps.is_empty());
    let first = f
        .svc
        .plan(query(PlanSource::Tool, Some(1)))
        .await
        .expect("progress");
    assert_eq!(first.plan.steps.len(), 1);
}

#[tokio::test]
async fn a_replayed_earlier_turn_cannot_replace_a_later_turn_plan() {
    let f = Fixture::new();
    f.chat("a", AgentState::Running).await;
    f.write("a", |tx, chat, task| {
        chat.record.started = true;
        let row = |name: &str, step: &str| Change::Event {
            at_ms: 170,
            event: Event::Item(ItemUpdate {
                key: name.into(),
                turn: Some(name.into()),
                open: false,
                body: ChatItemBody::Plan {
                    text: format!("[~] {step}"),
                    steps: Some(vec![ChatPlanStep {
                        text: step.into(),
                        status: ChatPlanProgress::InProgress,
                    }]),
                },
            }),
        };
        apply(
            tx,
            chat,
            task,
            vec![
                row("old", "first"),
                row("new", "second"),
                row("old", "first"),
                row("old", "late"),
            ],
        )
        .expect("replay");
        Ok(())
    })
    .await;
    let current = f
        .svc
        .plan(query(PlanSource::Tool, None))
        .await
        .expect("latest");
    assert_eq!(current.latest, 2);
    assert_eq!(current.plan.steps[0].text, "second");
}

#[tokio::test]
async fn an_outline_masks_the_entire_answer_before_shortening_it_and_omits_live_text() {
    let f = Fixture::new();
    f.chat("a", AgentState::Idle).await;
    f.write("a", |tx, chat, _| {
        chat_store::put_item(
            tx,
            chat,
            "earlier",
            false,
            &answer(&format!("{}{}", "a".repeat(92), "private-value")),
        )?;
        chat_store::put_item(tx, chat, "live", true, &answer("streaming"))?;
        Ok(())
    })
    .await;
    let read = || GetOutline {
        id: "a".into(),
        before: None,
    };
    let page = f
        .svc
        .outline(read(), |text| text.replace("private-value", "*"))
        .await
        .expect("masked");
    assert_eq!(page.rows[1].label, format!("{}*", "a".repeat(92)));
    assert!(page.rows[0].label.is_empty());
    let locked = f
        .svc
        .outline(read(), |_| String::new())
        .await
        .expect("positions");
    assert_eq!(locked.rows.len(), 2);
    assert!(locked.rows.iter().all(|r| r.label.is_empty()));
}
