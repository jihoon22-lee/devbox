use super::*;
use devbox_protocol::Topic;
use serde_json::{Value, json};

async fn launched(f: &Fixture) -> String {
    let launch = uuid::Uuid::new_v4().simple().to_string();
    let mut binding = Binding::new(1);
    binding.launch_id = Some(launch.clone());
    f.seed(binding).await;
    launch
}
/// One Claude hook for the fixture task's current launch.
async fn deliver(f: &Fixture, launch: &str, payload: Value) -> Done {
    let params = AgentEventParams {
        agent_id: "a".into(),
        launch_id: Some(launch.into()),
        source: HookSource::Claude,
        payload: payload.to_string(),
        code: None,
    };
    f.svc.event(params).await.expect("owned Claude hook")
}
fn call(event: &str, tool: &str, input: &Value) -> Value {
    json!({"hook_event_name":event,"tool_name":tool,"tool_input":input})
}

async fn first_notice(f: &Fixture) -> crate::task_info::AttentionItem {
    f.svc
        .attention(Default::default())
        .await
        .expect("inbox")
        .items
        .remove(0)
}

#[tokio::test]
async fn another_tool_ending_neither_writes_nor_publishes_during_an_approval_wait() {
    let f = Fixture::new().await;
    let launch = launched(&f).await;
    let make = json!({"command":"make"});
    let mut changed = f.svc.hub.subscribe(crate::AgentsChangedTopic::NAME);
    let mut attention = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
    deliver(&f, &launch, call("PermissionRequest", "Bash", &make)).await;
    assert_eq!(f.state().await, AgentState::Waiting);
    assert!(changed.recv().await.is_some() && attention.recv().await.is_some());
    let before = f.svc.get("a").await.expect("waiting task");
    let revision = f.svc.db.rev();
    let other = json!({"file_path":"/owned/a"});
    for event in ["PostToolUse", "PostToolUseFailure", "PermissionDenied"] {
        let done = deliver(&f, &launch, call(event, "Read", &other)).await;
        assert_eq!(done.rev, revision.to_string(), "{event}");
    }
    assert_eq!(f.svc.db.rev(), revision);
    assert_eq!(f.svc.get("a").await.expect("still waiting"), before);
    // Publication happens before the reply, so an empty queue now stays empty.
    let quiet = std::time::Duration::from_millis(20);
    assert!(tokio::time::timeout(quiet, changed.recv()).await.is_err());
    assert!(tokio::time::timeout(quiet, attention.recv()).await.is_err());
    deliver(&f, &launch, call("PostToolUse", "Bash", &make)).await;
    assert_eq!(f.state().await, AgentState::Running);
    assert_eq!(f.svc.db.rev(), revision + 1);
}

#[tokio::test]
async fn only_a_terminal_stop_with_visible_text_counts_as_a_new_answer() {
    use crate::task_info::AttentionKind;
    for waiting in [false, true] {
        for text in [None, Some("  \n "), Some("answer")] {
            let f = Fixture::new().await;
            let launch = launched(&f).await;
            if waiting {
                deliver(
                    &f,
                    &launch,
                    call("PermissionRequest", "Bash", &json!({"command":"make"})),
                )
                .await;
            }
            let mut event = json!({"hook_event_name":"Stop"});
            if let Some(body) = text {
                event["last_assistant_message"] = json!(body);
            }
            deliver(&f, &launch, event).await;
            let task = f.svc.get("a").await.expect("settled");
            assert_eq!(task.state, AgentState::Idle);
            let items = f
                .svc
                .attention(crate::ListAgents::default())
                .await
                .expect("inbox")
                .items;
            if text == Some("answer") {
                assert!(
                    matches!(items.as_slice(), [answer] if answer.unread && answer.kind == AttentionKind::Result)
                );
            } else {
                assert!(items.is_empty(), "no answer was reported");
                assert!(task.attention.as_ref().is_none_or(|v| v.kind != "idle"));
            }
        }
    }
}

#[tokio::test]
async fn a_late_empty_stop_does_not_replace_an_unread_answer_on_reconnect() {
    let f = Fixture::new().await;
    let launch = launched(&f).await;
    deliver(
        &f,
        &launch,
        json!({"hook_event_name":"Stop","last_assistant_message":"answer"}),
    )
    .await;
    let answer = f
        .svc
        .get("a")
        .await
        .expect("task")
        .attention
        .expect("reply");
    assert_eq!(answer.kind, "idle");
    let rev = f.svc.db.rev();
    for message in ["", "   "] {
        deliver(
            &f,
            &launch,
            json!({"hook_event_name":"Stop","last_assistant_message":message}),
        )
        .await;
        assert_eq!(
            f.svc.get("a").await.expect("task").attention.as_ref(),
            Some(&answer)
        );
    }
    assert_eq!(f.svc.db.rev(), rev);
}

#[tokio::test]
async fn a_pane_dialog_restores_the_saved_kind_and_old_read_receipt_after_restart() {
    use crate::task_info::MarkRead;
    for event in [
        AgentEvent::Standby,
        AgentEvent::ScreenIdle,
        AgentEvent::TurnComplete {
            message: Some("answer".into()),
        },
    ] {
        let mut f = Fixture::new().await;
        let launch = launched(&f).await;
        f.svc
            .update("a", move |t| apply_event(t, &event, 10))
            .await
            .expect("prompt");
        let previous = f
            .svc
            .get("a")
            .await
            .expect("original")
            .attention
            .expect("notice");
        let original = f
            .svc
            .attention(Default::default())
            .await
            .expect("inbox")
            .items;
        if previous.kind == "idle" {
            assert_eq!(original.len(), 1);
            f.svc
                .mark_read(MarkRead {
                    id: "a".into(),
                    mark: original[0].mark.clone(),
                })
                .await
                .expect("seen");
        } else {
            assert!(original.is_empty());
        }
        f.svc
            .update("a", |t| {
                apply_event(t, &AgentEvent::OutputWaiting { reason: None }, 11)
            })
            .await
            .expect("dialog");
        let waiting = f.svc.get("a").await.expect("saved");
        let saved = serde_json::to_value(waiting.attention).expect("stored notice");
        // The old wire format had no kind. A real answer still uses that shape.
        let kind = saved["previousIdle"]["notice"].get("kind");
        if previous.kind == "idle" {
            assert!(kind.is_none());
        } else {
            assert_eq!(kind.and_then(Value::as_str), Some(previous.kind.as_str()));
        }
        let paths = f.svc.paths.clone();
        f.svc.shutdown().await;
        f.svc = Fixture::service(paths);
        f.svc
            .update("a", |t| {
                apply_event(t, &AgentEvent::IdleDialogDismissed, 12)
            })
            .await
            .expect("restored");
        assert_eq!(
            f.svc.get("a").await.expect("reopened").attention,
            Some(previous)
        );
        for check_blank in [false, true] {
            if check_blank {
                deliver(&f, &launch, json!({"hook_event_name":"Stop"})).await;
            }
            let current = f
                .svc
                .attention(Default::default())
                .await
                .expect("inbox")
                .items;
            assert_eq!(current.len(), original.len());
            if let Some(item) = current.first() {
                assert_eq!(item.mark, original[0].mark);
                assert!(!item.unread);
            }
        }
    }
}

#[tokio::test]
async fn a_teammate_question_breaks_a_snooze_and_announces_once_even_on_an_old_wait() {
    use crate::task_info::SnoozeTask;
    for (legacy, late_session) in [(false, false), (true, false), (true, true)] {
        let f = Fixture::new().await;
        let launch = launched(&f).await;
        let make = json!({"command":"make"});
        deliver(&f, &launch, call("PermissionRequest", "Bash", &make)).await;
        if legacy {
            f.svc
                .update("a", |task| {
                    task.attention.as_mut().expect("approval").seq = None;
                    true
                })
                .await
                .expect("earlier format");
        }
        let first = first_notice(&f).await;
        let until = crate::service::now_ms() + 60_000;
        f.svc
            .snooze(SnoozeTask {
                id: first.id,
                mark: first.mark.clone(),
                until_ms: Some(until),
            })
            .await
            .expect("snooze");
        let mut notices = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
        if late_session {
            deliver(
                &f,
                &launch,
                json!({"hook_event_name":"SessionStart","session_id":"late"}),
            )
            .await;
            let task = f.svc.get("a").await.expect("session recorded");
            assert_eq!(task.session_id.as_deref(), Some("late"));
            let original = first_notice(&f).await;
            assert_eq!(original.mark, first.mark);
            assert_eq!(original.until_ms, Some(until));
        }
        let notice = |kind: &str, message: &str| {
            json!({
                "hook_event_name":"Notification","notification_type":kind,"message":message
            })
        };
        deliver(&f, &launch, notice("permission_prompt", "needs Bash")).await;
        let refined = first_notice(&f).await;
        assert_eq!(refined.mark, first.mark);
        assert_eq!(refined.until_ms, Some(until));
        let quiet = std::time::Duration::from_millis(20);
        assert!(tokio::time::timeout(quiet, notices.recv()).await.is_err());
        let ask = notice("agent_needs_input", "tester needs input");
        deliver(&f, &launch, ask.clone()).await;
        let next = first_notice(&f).await;
        assert_ne!(next.mark, first.mark);
        assert_eq!(next.until_ms, None);
        assert!(
            tokio::time::timeout(std::time::Duration::from_secs(2), notices.recv())
                .await
                .expect("teammate notice")
                .is_some()
        );
        deliver(&f, &launch, ask).await;
        deliver(&f, &launch, call("PostToolUse", "Bash", &make)).await;
        assert_eq!(first_notice(&f).await.mark, next.mark);
        assert_eq!(f.state().await, AgentState::Waiting);
        assert!(tokio::time::timeout(quiet, notices.recv()).await.is_err());
    }
}

#[tokio::test]
async fn a_distinct_approval_for_the_same_tool_interrupts_a_snooze() {
    use crate::task_info::SnoozeTask;
    let f = Fixture::new().await;
    let launch = launched(&f).await;
    let make = json!({"command":"make"});
    let check = json!({"command":"make check"});
    deliver(&f, &launch, call("PermissionRequest", "Bash", &make)).await;
    let first = first_notice(&f).await;
    let until = crate::service::now_ms() + 60_000;
    f.svc
        .snooze(SnoozeTask {
            id: first.id,
            mark: first.mark.clone(),
            until_ms: Some(until),
        })
        .await
        .expect("snooze");
    let mut attention = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
    deliver(
        &f,
        &launch,
        json!({"hook_event_name":"Notification",
        "notification_type":"permission_prompt","message":"needs Bash"}),
    )
    .await;
    assert_eq!(first_notice(&f).await.until_ms, Some(until));
    deliver(&f, &launch, call("PermissionRequest", "Bash", &make)).await;
    let repeated = first_notice(&f).await;
    assert_eq!(repeated.mark, first.mark);
    assert_eq!(repeated.until_ms, Some(until));
    let quiet = std::time::Duration::from_millis(20);
    assert!(tokio::time::timeout(quiet, attention.recv()).await.is_err());
    deliver(&f, &launch, call("PermissionRequest", "Bash", &check)).await;
    let current = first_notice(&f).await;
    assert_ne!(current.mark, first.mark);
    assert_eq!(current.until_ms, None);
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(2), attention.recv())
            .await
            .expect("new approval")
            .is_some()
    );
    deliver(&f, &launch, call("PermissionRequest", "Bash", &make)).await;
    assert_eq!(first_notice(&f).await.mark, current.mark);
    assert!(tokio::time::timeout(quiet, attention.recv()).await.is_err());
    for key in [&make, &check, &make, &make] {
        assert_eq!(f.state().await, AgentState::Waiting);
        deliver(&f, &launch, call("PostToolUse", "Bash", key)).await;
    }
    assert_eq!(f.state().await, AgentState::Running);
}

#[tokio::test]
async fn later_approvals_wake_a_restarted_wait_without_making_it_resumable() {
    for refine in [false, true] {
        after_restart(refine).await;
    }
}

async fn after_restart(refine: bool) {
    use crate::task_info::SnoozeTask;
    let mut f = Fixture::new().await;
    let launch = launched(&f).await;
    let original = json!({"command":"first-private-input"});
    let second = json!({"command":"second-private-input"});
    let third = json!({"command":"third-private-input"});
    deliver(&f, &launch, call("PermissionRequest", "Bash", &original)).await;
    let paths = f.svc.paths.clone();
    f.svc.shutdown().await;
    f.svc = Fixture::service(paths);
    deliver(&f, &launch, call("PermissionRequest", "Bash", &second)).await;
    let first_seen = first_notice(&f).await;
    let until = now_ms() + 60_000;
    f.svc
        .snooze(SnoozeTask {
            id: first_seen.id,
            mark: first_seen.mark.clone(),
            until_ms: Some(until),
        })
        .await
        .expect("defer the known request");
    let mut notices = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
    if refine {
        deliver(
            &f,
            &launch,
            json!({"hook_event_name":"Notification",
            "notification_type":"permission_prompt","message":"permission needed"}),
        )
        .await;
    }
    let refined = first_notice(&f).await;
    let quiet = std::time::Duration::from_millis(20);
    assert!(tokio::time::timeout(quiet, notices.recv()).await.is_err());
    deliver(&f, &launch, call("PermissionRequest", "Bash", &third)).await;
    let newer = first_notice(&f).await;
    assert_eq!(refined.mark, first_seen.mark);
    assert_eq!(refined.until_ms, Some(until));
    assert_ne!(newer.mark, first_seen.mark);
    assert_eq!(newer.until_ms, None);
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(2), notices.recv())
            .await
            .expect("new approval announced")
            .is_some()
    );
    let saved = serde_json::to_string(&f.svc.get("a").await.expect("task")).expect("stored");
    assert!(!saved.contains("private-input"));
    for key in [&third, &second, &original] {
        deliver(&f, &launch, call("PostToolUse", "Bash", key)).await;
        assert_eq!(f.state().await, AgentState::Waiting);
    }
    deliver(&f, &launch, json!({"hook_event_name":"Stop"})).await;
    assert_eq!(f.state().await, AgentState::Idle);
}

#[tokio::test]
async fn denying_the_latest_approval_restores_the_other_tool_without_its_snooze() {
    use crate::task_info::SnoozeTask;
    let f = Fixture::new().await;
    let launch = launched(&f).await;
    let bash = json!({"command":"make"});
    let write = json!({"file_path":"owned.txt"});
    deliver(&f, &launch, call("PermissionRequest", "Bash", &bash)).await;
    let first = f
        .svc
        .get("a")
        .await
        .expect("Bash")
        .attention
        .expect("notice");
    deliver(&f, &launch, call("PermissionRequest", "Write", &write)).await;
    let latest = first_notice(&f).await;
    let until = now_ms() + 60_000;
    f.svc
        .snooze(SnoozeTask {
            id: latest.id,
            mark: latest.mark.clone(),
            until_ms: Some(until),
        })
        .await
        .expect("defer Write");
    assert_eq!(first_notice(&f).await.until_ms, Some(until));
    let mut notices = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
    deliver(&f, &launch, call("PermissionDenied", "Write", &write)).await;
    let waiting = f.svc.get("a").await.expect("Bash still waits");
    assert_eq!(waiting.state, AgentState::Waiting);
    let restored = waiting.attention.expect("restored");
    assert_eq!(restored.message, first.message);
    assert_eq!(restored.at_ms, first.at_ms);
    assert_eq!(restored.seq, Some(waiting.activity_seq));
    let current = first_notice(&f).await;
    assert!(current.seq.expect("restored") > latest.seq.expect("Write"));
    assert_eq!(current.at_ms, first.at_ms);
    assert_ne!(current.mark, latest.mark);
    assert_eq!(current.until_ms, None);
    let Some(devbox_core::HubMessage::Event { payload, .. }) =
        tokio::time::timeout(std::time::Duration::from_secs(2), notices.recv())
            .await
            .expect("remaining approval announced")
    else {
        panic!("expected an attention event")
    };
    let event: crate::model::AgentsAttention = serde_json::from_str(&payload).expect("event");
    assert_eq!(event.message, first.message);
    assert_eq!(event.seq, current.seq);
    assert_eq!(event.at_ms, Some(first.at_ms));
    deliver(&f, &launch, call("PermissionRequest", "Bash", &bash)).await;
    assert_eq!(first_notice(&f).await.mark, current.mark);
    deliver(&f, &launch, call("PostToolUse", "Bash", &bash)).await;
    assert_eq!(f.state().await, AgentState::Waiting);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(20), notices.recv())
            .await
            .is_err()
    );
    deliver(&f, &launch, call("PostToolUse", "Bash", &bash)).await;
    assert_eq!(f.state().await, AgentState::Running);
}

#[tokio::test]
async fn a_restarted_daemon_keeps_the_approval_wait_until_the_turn_ends() {
    let mut f = Fixture::new().await;
    let launch = launched(&f).await;
    let (make, check) = (json!({"command":"make"}), json!({"command":"make check"}));
    deliver(&f, &launch, call("PermissionRequest", "Bash", &make)).await;
    let paths = f.svc.paths.clone();
    f.svc.shutdown().await;
    f.svc = Fixture::service(paths);
    let revision = f.svc.db.rev();
    // A request after the restart joins the wait without making it resumable.
    deliver(&f, &launch, call("PermissionRequest", "Bash", &check)).await;
    for input in [&make, &check] {
        deliver(&f, &launch, call("PostToolUse", "Bash", input)).await;
    }
    assert_eq!(f.state().await, AgentState::Waiting);
    assert_eq!(f.svc.db.rev(), revision);
    deliver(&f, &launch, json!({"hook_event_name":"Stop"})).await;
    assert_eq!(f.state().await, AgentState::Idle);
}

#[tokio::test]
async fn a_user_review_ends_the_wait_and_its_approvals() {
    let f = Fixture::new().await;
    let launch = launched(&f).await;
    let make = json!({"command":"make"});
    deliver(&f, &launch, call("PermissionRequest", "Bash", &make)).await;
    assert!(f.svc.approvals.has_pending("a"));
    f.svc
        .update("a", |t| apply_event(t, &AgentEvent::UserReview, now_ms()))
        .await
        .expect("review");
    assert_eq!(f.state().await, AgentState::Review);
    assert!(!f.svc.approvals.has_pending("a"));
}

#[tokio::test]
async fn a_tool_ending_without_a_recorded_approval_opens_no_write() {
    let f = Fixture::new().await;
    let launch = launched(&f).await;
    let make = json!({"command":"make"});
    let prompt = json!({"hook_event_name":"Notification","notification_type":"permission_prompt","message":"needs Bash"});
    // Running, then a notification-only wait: neither has a recorded approval.
    for waiting in [false, true] {
        if waiting {
            deliver(&f, &launch, prompt.clone()).await;
            assert_eq!(f.state().await, AgentState::Waiting);
        }
        let before = f.svc.get("a").await.expect("task");
        let revision = f.svc.db.rev();
        // Another connection holds the write lock, so a write transaction would wait 5 s.
        let lock = rusqlite::Connection::open(&f.svc.paths.db_path).expect("owned database");
        lock.execute_batch("BEGIN IMMEDIATE")
            .expect("owned write lock");
        for event in ["PostToolUse", "PostToolUseFailure", "PermissionDenied"] {
            let ending = deliver(&f, &launch, call(event, "Bash", &make));
            let done = tokio::time::timeout(std::time::Duration::from_secs(1), ending)
                .await
                .expect("no write transaction");
            assert_eq!(done.rev, revision.to_string(), "{waiting} {event}");
        }
        lock.execute_batch("ROLLBACK").expect("owned write lock");
        assert_eq!(f.svc.db.rev(), revision);
        assert_eq!(f.svc.get("a").await.expect("unchanged task"), before);
    }
}

#[tokio::test]
async fn closing_exiting_or_losing_the_session_forgets_the_approvals() {
    let make = json!({"command":"make"});
    for path in ["exited", "session lost", "closed"] {
        let f = Fixture::new().await;
        let launch = launched(&f).await;
        deliver(&f, &launch, call("PermissionRequest", "Bash", &make)).await;
        assert!(f.svc.approvals.has_pending("a"), "{path}");
        match path {
            // The lifecycle hook the tool's shell sends when it exits.
            "exited" => {
                let exit = AgentEventParams {
                    agent_id: "a".into(),
                    launch_id: None,
                    source: HookSource::Exit,
                    payload: launch.clone(),
                    code: Some(0),
                };
                f.svc.event(exit).await.expect("exit hook");
            }
            // How session reconciliation applies a missing tmux session.
            "session lost" => {
                let lost = |t: &mut AgentTask| apply_event(t, &AgentEvent::SessionLost, now_ms());
                f.svc.update("a", lost).await.expect("session lost");
            }
            _ => {
                let review = crate::closed_review::ClosedReview {
                    changes: AgentChanges {
                        base: "main".into(),
                        ahead: 0,
                        behind: 0,
                        head_oid: "head".into(),
                        base_oid: "base".into(),
                        prefix: String::new(),
                        files: vec![],
                    },
                    commits: vec![],
                };
                let usage = AgentUsage {
                    tokens: None,
                    truncated: false,
                };
                let how = crate::closed_review::Closure::Discarded;
                let closed = f.svc.close_record("a", how, "head".into(), usage, review);
                closed.await.expect("closed record");
            }
        }
        assert_ne!(f.state().await, AgentState::Waiting, "{path}");
        assert!(!f.svc.approvals.has_pending("a"), "{path}");
        deliver(&f, &launch, call("PostToolUse", "Bash", &make)).await;
        assert_ne!(f.state().await, AgentState::Running, "{path}");
    }
}
