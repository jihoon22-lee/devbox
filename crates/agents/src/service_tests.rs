use super::*;
#[test]
fn same_state_session_metadata_and_closed_hooks() {
    let mut t = task();
    t.state = crate::state::AgentState::Running;
    assert!(apply_event(
        &mut t,
        &crate::state::AgentEvent::SessionStarted {
            session_id: "session".into()
        },
        1
    ));
    assert_eq!(t.session_id.as_deref(), Some("session"));
    t.state = crate::state::AgentState::Closed;
    assert!(!apply_event(
        &mut t,
        &crate::state::AgentEvent::SessionStarted {
            session_id: "other".into()
        },
        2
    ));
    assert_eq!(t.session_id.as_deref(), Some("session"));
}
fn task() -> crate::model::AgentTask {
    serde_json::from_str(r#"{"id":"a","projectId":"p","title":"x","profile":"claude","baseBranch":"main","branch":null,"worktreePath":null,"location":"project","workdir":"/tmp","sessionId":null,"terminalId":null,"state":"preparing","reason":null,"attention":null,"port":20000,"prompt":"","followUps":[],"tokens":null,"prUrl":null,"closedHow":null,"createdMs":0,"updatedMs":0,"closedMs":null}"#).expect("owned fixture")
}

#[test]
fn session_metadata_preserves_existing_permission_attention() {
    let mut task = task();
    task.state = AgentState::Running;
    apply_event(
        &mut task,
        &AgentEvent::NeedsInput {
            message: "approve Bash".into(),
        },
        1,
    );
    let original = serde_json::to_string(&task.attention).expect("owned fixture");
    assert!(apply_event(
        &mut task,
        &AgentEvent::SessionStarted {
            session_id: "session".into()
        },
        2
    ));
    assert_eq!(task.state, AgentState::Waiting);
    assert_eq!(task.session_id.as_deref(), Some("session"));
    assert_eq!(
        serde_json::to_string(&task.attention).expect("owned fixture"),
        original
    );
}
#[test]
fn rejected_live_hooks_preserve_failure_attention_and_revision_timestamp() {
    let mut task = task();
    apply_event(&mut task, &AgentEvent::SetupFailed { code: 3 }, 1);
    let before = serde_json::to_string(&task).expect("owned fixture");
    for event in [
        AgentEvent::NeedsInput {
            message: "irrelevant".into(),
        },
        AgentEvent::TurnComplete {
            message: Some("irrelevant".into()),
        },
    ] {
        assert!(!apply_event(&mut task, &event, 2));
        assert_eq!(serde_json::to_string(&task).expect("owned fixture"), before);
    }
}

#[test]
fn tool_exit_is_recorded_independently_of_user_review_state() {
    let mut task = task();
    task.state = AgentState::Idle;
    apply_event(&mut task, &AgentEvent::UserReview, 1);
    assert_eq!(task.state, AgentState::Review);
    assert!(!task.tool_exited, "user review preserves the live tool");
    assert!(apply_event(&mut task, &AgentEvent::Exited { code: 0 }, 2));
    assert!(task.tool_exited);
    assert_eq!(task.state, AgentState::Review);
    assert!(!apply_event(&mut task, &AgentEvent::UserInstructed, 3));
    assert!(!apply_event(
        &mut task,
        &AgentEvent::SessionStarted {
            session_id: "stale".into()
        },
        3
    ));
}

#[test]
fn output_attention_has_provenance_and_hook_promotes_same_state() {
    let mut t = task();
    t.state = AgentState::Running;
    assert!(apply_event(
        &mut t,
        &AgentEvent::OutputWaiting { reason: None },
        1
    ));
    assert_eq!(t.attention.as_ref().expect("owned fixture").kind, "output");
    let message = t.attention.as_ref().expect("owned fixture").message.clone();
    assert!(apply_event(&mut t, &AgentEvent::NeedsInput { message }, 2));
    assert_eq!(t.attention.as_ref().expect("owned fixture").kind, "input");
    assert!(!apply_event(
        &mut t,
        &AgentEvent::OutputWaiting { reason: None },
        3
    ));
    assert_eq!(t.state, AgentState::Waiting);
    // Output observation never sees hook attention (`watch::eligible`); a hook
    // resumption such as Claude's PostToolUse ends the wait.
    assert!(apply_event(&mut t, &AgentEvent::OutputResumed, 4));
    assert_eq!(t.state, AgentState::Running);
    assert!(t.attention.is_none());
}
#[test]
fn attention_order_survives_clock_regression_and_idle_restore() {
    let mut t = task();
    t.state = AgentState::Running;
    assert!(apply_event(
        &mut t,
        &AgentEvent::TurnComplete { message: None },
        42
    ));
    let idle = t.attention.clone();
    assert_eq!(
        idle.as_ref().expect("idle notice").seq,
        Some(t.activity_seq)
    );
    assert!(apply_event(
        &mut t,
        &AgentEvent::OutputWaiting { reason: None },
        41
    ));
    assert_eq!(
        t.attention.as_ref().expect("dialog notice").seq,
        Some(t.activity_seq)
    );
    assert!(apply_event(&mut t, &AgentEvent::IdleDialogDismissed, 41));
    assert_eq!(t.attention, idle);
}

#[test]
fn dismissing_an_idle_dialog_keeps_legacy_tasks_without_an_idle_notice() {
    let mut t = task();
    t.state = AgentState::Idle;
    t.attention = None;
    assert!(apply_event(
        &mut t,
        &AgentEvent::OutputWaiting { reason: None },
        10
    ));
    assert!(apply_event(&mut t, &AgentEvent::IdleDialogDismissed, 12));
    assert_eq!(t.state, AgentState::Idle);
    assert!(t.attention.is_none());

    t.state = AgentState::Running;
    assert!(apply_event(
        &mut t,
        &AgentEvent::OutputWaiting { reason: None },
        14
    ));
    assert!(!apply_event(&mut t, &AgentEvent::IdleDialogDismissed, 16));
    assert!(apply_event(&mut t, &AgentEvent::OutputResumed, 18));
    assert_eq!(t.state, AgentState::Running);
}

#[test]
fn output_resumed_leaves_every_non_waiting_task_state_byte_identical() {
    // PostToolUse follows every tool call. Outside Waiting it must not touch the
    // activity sequence or timestamp, so the row is never rewritten.
    for (state, attention) in [
        (AgentState::Preparing, None),
        (AgentState::Running, None),
        (AgentState::Idle, Some("idle")),
        (AgentState::Failed, Some("failed")),
        (AgentState::Review, None),
        (AgentState::Closed, None),
    ] {
        let mut t = task();
        t.state = state;
        t.attention = attention.map(|kind| Attention {
            previous_idle: None,
            request: None,
            seq: None,
            kind: kind.into(),
            message: "kept".into(),
            at_ms: 1,
        });
        let before = serde_json::to_string(&t).expect("owned fixture");
        assert!(
            !apply_event(&mut t, &AgentEvent::OutputResumed, 2),
            "{state:?}"
        );
        assert_eq!(serde_json::to_string(&t).expect("owned fixture"), before);
    }
    for kind in ["input", "output"] {
        let mut t = task();
        t.state = AgentState::Waiting;
        t.attention = Some(Attention {
            previous_idle: None,
            request: None,
            seq: None,
            kind: kind.into(),
            message: "approve".into(),
            at_ms: 1,
        });
        assert!(apply_event(&mut t, &AgentEvent::OutputResumed, 2), "{kind}");
        assert_eq!(t.state, AgentState::Running);
        assert!(t.attention.is_none());
        assert_eq!((t.activity_seq, t.updated_ms), (1, 2));
    }
}

#[test]
fn a_prompt_alone_neither_completes_a_second_turn_nor_dismisses_a_live_question() {
    let mut t = task();
    t.state = AgentState::Running;
    assert!(apply_event(&mut t, &AgentEvent::Standby, 2));
    assert_eq!(t.attention.as_ref().expect("ready").kind, "standby");
    assert!(apply_event(
        &mut t,
        &AgentEvent::NeedsInput {
            message: "approve".into()
        },
        3
    ));
    assert!(!apply_event(&mut t, &AgentEvent::Standby, 4));
    assert_eq!(t.state, AgentState::Waiting);
    assert!(apply_event(
        &mut t,
        &AgentEvent::TurnComplete {
            message: Some("done".into())
        },
        5
    ));
    let old = t.attention.clone();
    assert!(!apply_event(&mut t, &AgentEvent::Standby, 6));
    assert_eq!(t.attention, old);
}
