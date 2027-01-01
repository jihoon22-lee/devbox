//! Workflows must follow the receipt and the actual end of its own turn.
mod automatic;
use super::{
    apply_fixture::{approval, completed, ended, event, over, said, started},
    model::{InstructionState, PauseReason},
    store as chats,
    test_fixture::Fixture,
};
use crate::{store, workflow::WorkStatus};
use devbox_harness::adapter::{Event, FailReason, TurnEnd};

async fn begin(f: &Fixture, request: &str, turn: &str) {
    f.instruct("a", request, InstructionState::Sending).await;
    let request_id = request.to_owned();
    f.write("a", move |tx, chat, _| {
        let (_, mut row) = chats::instruction(tx, &request_id)?.expect("sent");
        let body = row.stored.as_mut().expect("readable");
        body.sent_with = Some((chat.generation, Default::default()));
        row.hash = chats::content_hash(&body.content, &crate::SubmitHow::Send)?;
        chats::put_instruction(tx, chat, &row)
    })
    .await;
    f.apply(
        "a",
        vec![
            event(Event::Accepted {
                instruction: request.into(),
            }),
            started(turn),
        ],
    )
    .await;
}

#[tokio::test]
async fn workflow_status_needs_a_real_end_and_remembers_the_first_request_after_recovery() {
    let f = Fixture::new();
    f.running("a").await;
    f.write("a", |tx, _, task| {
        task.prompt = "go on".into();
        store::set_request(tx, "a", "first", "hash")
    })
    .await;
    let before = f.dump("a").await;
    assert_eq!(
        f.svc.workflow_status("a", None).await.expect("status"),
        WorkStatus::Unconfirmed
    );
    assert_eq!(
        f.svc.workflow_first("a").await.expect("status"),
        WorkStatus::Unconfirmed
    );
    assert_eq!(before, f.dump("a").await);
    begin(&f, "first", "one").await;
    f.apply("a", vec![approval("ask", Some("one"), "confirm")])
        .await;
    assert_eq!(
        f.svc.workflow_first("a").await.expect("status"),
        WorkStatus::Running
    );
    f.apply(
        "a",
        vec![said("answer", "one", false, "done"), completed("one")],
    )
    .await;
    assert_eq!(
        f.svc.workflow_first("a").await.expect("status"),
        WorkStatus::Success
    );
    assert_eq!(
        f.svc.workflow_status("a", None).await.expect("status"),
        WorkStatus::Success
    );
    begin(&f, "later", "two").await;
    f.apply(
        "a",
        vec![ended(
            "two",
            TurnEnd::Failed {
                reason: FailReason::Server,
                message: "unavailable".into(),
            },
        )],
    )
    .await;
    let restarted = f.again();
    assert_eq!(
        restarted.workflow_first("a").await.expect("status"),
        WorkStatus::Success
    );
    assert_eq!(
        restarted
            .workflow_status("a", Some("later"))
            .await
            .expect("status"),
        WorkStatus::Failure
    );
    assert_eq!(
        restarted.workflow_status("a", None).await.expect("status"),
        WorkStatus::Failure
    );
    assert_eq!(
        restarted
            .workflow_status("a", Some("missing"))
            .await
            .expect("status"),
        WorkStatus::Unconfirmed
    );
}

#[tokio::test]
async fn workflow_status_does_not_borrow_an_idle_state_or_a_newer_turn() {
    let f = Fixture::new();
    f.running("a").await;
    begin(&f, "stopped", "stopped-turn").await;
    f.apply("a", vec![ended("stopped-turn", TurnEnd::Interrupted)])
        .await;
    assert_eq!(
        f.svc
            .workflow_status("a", Some("stopped"))
            .await
            .expect("status"),
        WorkStatus::Unknown
    );
    begin(&f, "lost", "old").await;
    f.apply(
        "a",
        vec![said("answer", "old", true, "partial"), over(false)],
    )
    .await;
    assert_eq!(
        f.svc
            .workflow_status("a", Some("lost"))
            .await
            .expect("status"),
        WorkStatus::Unconfirmed
    );
    assert_eq!(
        f.svc.workflow_status("a", None).await.expect("uncertain"),
        WorkStatus::Unconfirmed
    );
    f.running("b").await;
    assert_ne!(
        f.svc
            .workflow_status("b", Some("lost"))
            .await
            .expect("status"),
        WorkStatus::Success
    );
    f.instruct("b", "unknown", InstructionState::Unknown).await;
    assert_eq!(
        f.svc
            .workflow_status("b", Some("unknown"))
            .await
            .expect("status"),
        WorkStatus::Unconfirmed
    );
}

#[tokio::test]
async fn workflow_submission_will_not_reopen_an_unattached_actor_or_reserve_a_stale_prompt() {
    let f = Fixture::new();
    f.running("a").await;
    f.write("a", |_, chat, _| {
        chat.record.paused = Some(PauseReason::User);
        Ok(())
    })
    .await;
    let before = f.dump("a").await;
    assert!(f.svc.workflow_target("a").await.is_err());
    let permit = follow_up_claim(&f.svc).await;
    let id = permit.request().to_string();
    for text in [
        "go on",
        "  /restart",
        "\u{feff}/model",
        "bad\0input",
        "bad\u{1b}",
    ] {
        assert!(
            f.svc
                .workflow_submit("a", &"a".repeat(64), &id, text, permit.clone())
                .await
                .is_err()
        );
    }
    assert_eq!(f.dump("a").await, before);
    assert!(super::locked(&f.svc.chats.actors).is_empty());
}

pub(crate) async fn claim(
    svc: &crate::AgentsService,
    action: devbox_workflows::WorkflowAction,
) -> devbox_workflows::DeliveryPermit {
    use devbox_workflows::*;
    let project_id = match &action {
        WorkflowAction::Agent { project_id, .. } => Some(project_id.clone()),
        _ => None,
    };
    svc.db
        .write(|tx| tx.execute_batch(MIGRATIONS[0].sql))
        .await
        .expect("fixture workflow schema");
    let store = WorkflowStore::new(svc.db.clone(), svc.hub.clone());
    let key = || uuid::Uuid::new_v4().to_string();
    let definition = store
        .save(WorkflowDefinition {
            id: key(),
            version: 0,
            name: "fixture".into(),
            steps: vec![WorkflowStep {
                id: "step".into(),
                label: "owned".into(),
                needs: vec![],
                action,
            }],
        })
        .await
        .expect("definition");
    let binding = WorkflowBinding {
        step: "step".into(),
        marker: "a".repeat(64),
        project_id,
        path: None,
        branch: None,
        profile: None,
        model: None,
        permission: None,
        detail: "fixture".into(),
    };
    let mut run = store
        .create(new_run(key(), definition, vec![binding], 1))
        .await
        .expect("run");
    run.steps[0].request_id = Some(key());
    run.steps[0].state = StepState::Dispatching;
    run.steps[0].cause = Some("user".into());
    let saved = store.update(run, 2).await.expect("durable claim");
    DeliveryPermit::for_claim(&saved, 0).expect("delivery")
}

pub(super) async fn follow_up_claim(
    svc: &crate::AgentsService,
) -> devbox_workflows::DeliveryPermit {
    claim(
        svc,
        devbox_workflows::WorkflowAction::FollowUp {
            task: "a".into(),
            instruction: "fixed".into(),
            share: vec![],
        },
    )
    .await
}

#[tokio::test]
async fn workflow_wait_pins_one_request_across_completion_but_not_a_later_instruction() {
    let f = Fixture::new();
    f.running("a").await;
    assert!(f.svc.workflow_wait("a").await.is_err());
    begin(&f, "before", "one").await;
    let (marker, state) = f.svc.workflow_wait("a").await.expect("selected");
    assert_eq!(marker.len(), 64);
    assert_eq!(state, WorkStatus::Running);
    f.apply(
        "a",
        vec![said("answer", "one", false, "complete"), completed("one")],
    )
    .await;
    let after = f.again().workflow_wait("a").await.expect("recovered");
    assert_eq!(after, (marker.clone(), WorkStatus::Success));
    assert_eq!(
        f.svc
            .workflow_follow_up("a", "before")
            .await
            .expect("not a delivery"),
        WorkStatus::Unconfirmed
    );
    begin(&f, "after", "two").await;
    let (new, state) = f.svc.workflow_wait("a").await.expect("newer");
    assert_ne!(new, marker);
    assert_eq!(state, WorkStatus::Running);
    f.write("a", |_, _, task| {
        task.delegated_by = Some("parent".into());
        Ok(())
    })
    .await;
    assert!(f.svc.workflow_wait("a").await.is_err());
}

#[tokio::test]
async fn workflow_first_is_bound_to_the_initial_prompt_hash_and_unedited_version() {
    let f = Fixture::new();
    f.running("a").await;
    f.write("a", |tx, _, task| {
        task.prompt = "go on".into();
        store::set_request(tx, "a", "first", "hash")
    })
    .await;
    begin(&f, "first", "one").await;
    f.apply("a", vec![completed("one")]).await;
    assert_eq!(
        f.svc.workflow_first("a").await.expect("original"),
        WorkStatus::Success
    );
    for reason in ["version", "content", "hash", "task"] {
        f.write("a", move |tx, chat, task| {
            let (_, mut row) = chats::instruction(tx, "first")?.expect("first");
            row.version = if reason == "version" { 2 } else { 1 };
            let stored = row.stored.as_mut().expect("body");
            stored.content = devbox_harness::adapter::ChatContent::Text {
                text: if reason == "content" {
                    "edited"
                } else {
                    "go on"
                }
                .into(),
                images: vec![],
            };
            row.hash = chats::content_hash(&stored.content, &crate::SubmitHow::Send)?;
            if reason == "hash" {
                row.hash = "other".into();
            }
            if reason == "task" {
                task.prompt = "other".into();
            }
            chats::put_instruction(tx, chat, &row)
        })
        .await;
        assert_eq!(
            f.svc.workflow_first("a").await.expect("edited"),
            WorkStatus::Unconfirmed,
            "{reason}"
        );
    }
}

#[tokio::test]
async fn workflow_reply_loss_after_mailbox_acceptance_is_not_a_definitive_rejection() {
    let f = Fixture::new();
    f.running("a").await;
    let permit = follow_up_claim(&f.svc).await;
    let request = permit.request().to_string();
    let marker = "a".repeat(64);
    let (sender, mut messages) = tokio::sync::mpsc::unbounded_channel();
    super::locked(&f.svc.chats.actors).insert("a".into(), sender);
    let answer = f
        .svc
        .workflow_submit("a", &marker, &request, "fixed", permit);
    let (lost, ()) = tokio::join!(answer, async {
        drop(messages.recv().await.expect("accepted"));
    });
    assert!(matches!(lost, Err(devbox_protocol::Fail::Internal(_))));
}
