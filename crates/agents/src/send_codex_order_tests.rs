//! Codex notifies synchronously, including while a send is awaiting tmux.
use super::*;
use crate::service::CodexTurnEnd;
use std::{io::Write, time::Duration};

const READY: &str = include_str!("../tests/fixtures/codex-0.167.0/resume-ready.txt");

struct Pane {
    f: Ended,
    idle: AgentTask,
    binding: Binding,
}

impl Pane {
    async fn new() -> Self {
        let f = idle_pane::idle_showing(READY).await;
        settle(&f).await;
        let idle = f.task().await;
        let binding = f.binding().await;
        let pane = Self { f, idle, binding };
        pane.append("pane-two");
        pane
    }

    // The clock alone cannot order the turns. Their times are equal and ahead of the send.
    fn append(&self, turn: &str) {
        let row = serde_json::json!({"type":"event_msg","timestamp":"2099-01-01T00:00:00Z",
            "payload":{"type":"task_started","turn_id":turn}});
        let mut file = fs::OpenOptions::new()
            .append(true)
            .open(self.binding.rollout.as_ref().expect("rollout"))
            .expect("owned file");
        writeln!(file, "{row}").expect("new turn");
        let total = if turn == "pane-two" { 2000 } else { 3000 };
        let tokens = serde_json::json!({"type":"event_msg","payload":{"type":"token_count",
            "info":{"total_token_usage":{"input_tokens":total}}}});
        writeln!(file, "{tokens}").expect("token count");
    }

    fn notice(&self, turn: &str) -> AgentEventParams {
        AgentEventParams {
            agent_id: "a".into(),
            source: HookSource::Codex,
            launch_id: self.binding.launch_id.clone(),
            payload: serde_json::json!({"type":"agent-turn-complete","thread-id":"primary",
                "turn-id":turn,"cwd":self.idle.workdir,"last-assistant-message":turn})
            .to_string(),
            code: None,
        }
    }

    async fn verified(&self) -> CodexTurnEnd {
        let candidate = crate::hooks::parse_codex_candidate(&self.notice("pane-two").payload)
            .expect("complete candidate");
        let verified = self
            .f
            .svc
            .refresh_binding_inner(
                &self.idle,
                true,
                None,
                Some((self.binding.launch_id.as_deref(), &candidate)),
            )
            .await
            .expect("metadata")
            .expect("turn");
        CodexTurnEnd::Reported {
            candidate,
            verified: Box::new(verified),
            from_launch: true,
            instruction: self.idle.codex_instruction(),
        }
    }
}

async fn settle(f: &Ended) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !f.svc.background.is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("all token refreshes finished");
}

async fn delayed_report(retry_first: bool) {
    let pane = Pane::new().await;
    let f = &pane.f;
    let end = pane.verified().await;
    let sent = f.send().await;
    assert!(f.binding().await.codex_send.is_none());
    assert_eq!(sent.state, AgentState::Running);
    assert_eq!(
        sent.follow_ups[0].delivery,
        Some(InstructionDelivery::Delivered)
    );
    let mut attention = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
    if retry_first {
        f.svc
            .event(pane.notice("pane-two"))
            .await
            .expect("retry first");
    }
    f.svc
        .complete_codex("a", end)
        .await
        .expect("deferred report");
    assert_eq!(
        (f.task().await.state, notices(&mut attention)),
        (AgentState::Running, 0)
    );
    f.svc
        .event(pane.notice("pane-two"))
        .await
        .expect("late retry");
    f.svc
        .refresh_binding(&sent, false)
        .await
        .expect("late poll");
    assert_eq!(f.task().await, sent);
    assert_eq!(notices(&mut attention), 0);
    pane.append("new-instruction");
    f.svc
        .event(pane.notice("new-instruction"))
        .await
        .expect("new completion");
    assert_eq!(
        (f.task().await.state, notices(&mut attention)),
        (AgentState::Idle, 1)
    );
    f.close().await;
}

#[test]
fn verified_pane_turn_cannot_finish_an_instruction_sent_before_commit() {
    with_fake_tmux(
        "codex_order::verified_pane_turn_cannot_finish_an_instruction_sent_before_commit",
        || delayed_report(false),
    );
}

#[test]
fn old_report_after_delivery_cannot_overtake_a_deferred_report() {
    with_fake_tmux(
        "codex_order::old_report_after_delivery_cannot_overtake_a_deferred_report",
        || delayed_report(true),
    );
}

async fn report_during_send(unsent: bool, new_turn: bool) {
    let pane = Pane::new().await;
    let f = &pane.f;
    let end = pane.verified().await;
    let step = if unsent { "load-buffer" } else { "send-keys" };
    let hold = idle_pane::fake(&format!("pause-{step}"));
    let paused = idle_pane::fake(&format!("paused-{step}"));
    fs::write(&hold, "").expect("hold paste");
    if unsent {
        fail_tmux(Some(step));
    }
    let mut attention = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
    let hook = async {
        tokio::time::timeout(Duration::from_secs(5), async {
            while !paused.exists() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("paste started");
        let pending = f.task().await;
        assert_eq!(
            pending.follow_ups[0].delivery,
            Some(InstructionDelivery::Pending)
        );
        let reported = tokio::time::timeout(Duration::from_secs(2), async {
            if !unsent {
                // This report first reaches the daemon during the paste itself. The marker
                // after the excerpt and another input field must not enter the binding.
                let mut old = pane.notice("pane-two");
                old.payload =
                    serde_json::json!({"type":"agent-turn-complete","thread-id":"primary",
                    "turn-id":"pane-two","cwd":pane.idle.workdir,
                    "last-assistant-message":format!("{}TAIL_SENTINEL", "가".repeat(2048)),
                    "input-messages":["OTHER_SENTINEL"]})
                    .to_string();
                f.svc.event(old).await.expect("hold the old report");
                let binding = f.binding().await;
                let held = serde_json::to_value(binding.codex_send).expect("held metadata");
                let text = held.to_string();
                assert!(!text.contains("SENTINEL") && !text.contains(&pane.idle.workdir));
                assert!(!text.contains("owned next instruction"));
                assert!(
                    held["held"]["message"]
                        .as_str()
                        .expect("excerpt")
                        .contains("생략")
                );
                assert!(
                    held["held"]["message"].to_string().len() <= crate::limits::ATTENTION_BYTES
                );
                assert_eq!(f.task().await, pending);
            }
            if new_turn {
                pane.append("new-instruction");
                f.svc.event(pane.notice("new-instruction")).await
            } else {
                f.svc.complete_codex("a", end).await
            }
        })
        .await;
        fs::remove_file(&hold).expect("finish paste");
        reported
            .expect("hook must not wait for tmux")
            .expect("hook reply");
    };
    let (sent, ()) = tokio::join!(f.try_send(), hook);
    assert_eq!(sent.is_err(), unsent);
    settle(f).await;
    let after = f.task().await;
    assert!(f.binding().await.codex_send.is_none());
    assert_eq!(after.follow_ups.len(), usize::from(!unsent));
    if new_turn || unsent {
        assert_eq!(
            (after.state, notices(&mut attention)),
            (AgentState::Idle, 1)
        );
        assert_eq!(
            after.attention.expect("notice").message,
            if new_turn {
                "new-instruction"
            } else {
                "pane-two"
            }
        );
        assert_eq!(
            after.tokens.expect("refresh").input,
            if new_turn { 3000 } else { 2000 }
        );
    } else {
        assert_eq!(
            (after.state, notices(&mut attention)),
            (AgentState::Running, 0)
        );
        assert!(after.tokens.is_none());
    }
    f.close().await;
}

#[test]
fn unsent_instruction_releases_the_previous_completion() {
    with_fake_tmux(
        "codex_order::unsent_instruction_releases_the_previous_completion",
        || report_during_send(true, false),
    );
}

#[test]
fn synchronous_completion_of_the_instruction_being_sent_is_kept() {
    with_fake_tmux(
        "codex_order::synchronous_completion_of_the_instruction_being_sent_is_kept",
        || report_during_send(false, true),
    );
}

#[test]
fn older_completion_while_pasting_does_not_displace_the_delivery() {
    with_fake_tmux(
        "codex_order::older_completion_while_pasting_does_not_displace_the_delivery",
        || report_during_send(false, false),
    );
}

#[test]
fn restart_never_replays_a_pending_paste_and_a_new_turn_releases_held_metadata() {
    with_fake_tmux(
        "codex_order::restart_never_replays_a_pending_paste_and_a_new_turn_releases_held_metadata",
        || async {
            let mut pane = Pane::new().await;
            let before = pane
                .f
                .svc
                .codex_before_send(&pane.idle, &pane.binding)
                .await;
            let mut binding = pane.binding.clone();
            binding.codex_send = Some(before.reserve("pending".into()));
            let mut task = pane.idle.clone();
            task.follow_ups.push(FollowUp {
                at_ms: now_ms(),
                text: "prior instruction".into(),
                instruction_id: Some("pending".into()),
                delivery: Some(InstructionDelivery::Pending),
            });
            crate::service::apply_event(&mut task, &AgentEvent::UserInstructed, now_ms());
            pane.f
                .svc
                .db
                .write(move |tx| {
                    crate::store::put_binding(tx, "a", &binding)?;
                    crate::store::put(tx, &task)
                })
                .await
                .expect("interrupted reservation");
            pane.f
                .svc
                .event(pane.notice("pane-two"))
                .await
                .expect("held report");
            let pending = pane.f.task().await;
            assert_eq!(pending.state, AgentState::Running);
            pane.f.restart().await;
            pane.f
                .svc
                .settle_first_instructions()
                .await
                .expect("restart");
            pane.f
                .svc
                .event(pane.notice("pane-two"))
                .await
                .expect("late retry");
            assert_eq!(pane.f.task().await, pending);
            assert!(idle_pane::calls().is_empty());
            pane.append("new-instruction");
            let mut notices_rx = pane.f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
            pane.f
                .svc
                .event(pane.notice("new-instruction"))
                .await
                .expect("new completion");
            assert_eq!(notices(&mut notices_rx), 1);
            assert_eq!(pane.f.task().await.follow_ups, pending.follow_ups);
            assert!(pane.f.binding().await.codex_send.is_none());
            pane.f.close().await;
        },
    );
}

// Codex 0.164's working screen is a string-derived fixture, not a live capture.
const WORKING: &str = include_str!("../tests/fixtures/codex-0.164.0/working.txt");

async fn steer_current_turn(poll: bool, synchronous: bool) {
    let pane = Pane::new().await;
    let f = &pane.f;
    if poll {
        f.svc
            .refresh_binding(&pane.idle, false)
            .await
            .expect("turn start");
        assert_eq!(f.task().await.state, AgentState::Running);
        assert!(f.binding().await.matches("primary", "pane-two"));
    }
    fs::write(
        idle_pane::fake("screen"),
        WORKING.split_once("\n---\n").expect("fixture").1,
    )
    .expect("working Codex pane");
    let mut attention = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
    if synchronous {
        let pause = idle_pane::fake("pause-send-keys");
        fs::write(&pause, "").expect("hold Enter");
        let hook = async {
            tokio::time::timeout(Duration::from_secs(5), async {
                while !idle_pane::fake("paused-send-keys").exists() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .expect("Enter started");
            let result =
                tokio::time::timeout(Duration::from_secs(2), f.svc.event(pane.notice("pane-two")))
                    .await;
            fs::remove_file(&pause).expect("finish Enter");
            result.expect("no deadlock").expect("current turn");
        };
        let (sent, ()) = tokio::join!(f.try_send(), hook);
        sent.expect("steer");
    } else {
        let sent = f.send().await;
        assert_eq!(sent.state, AgentState::Running);
        f.svc
            .event(pane.notice("pane-two"))
            .await
            .expect("current turn");
    }
    settle(f).await;
    let after = f.task().await;
    assert_eq!(
        after.follow_ups[0].delivery,
        Some(InstructionDelivery::Delivered)
    );
    assert_eq!(
        (after.state, notices(&mut attention)),
        (AgentState::Idle, 1)
    );
    assert_eq!(
        after.attention.as_ref().expect("completion").message,
        "pane-two"
    );
    assert_eq!(after.tokens.as_ref().expect("refresh").input, 2000);
    f.svc.event(pane.notice("pane-two")).await.expect("replay");
    assert_eq!(notices(&mut attention), 0);
    assert_eq!(f.task().await, after);
    f.close().await;
}

#[test]
fn a_steered_working_turn_can_finish_after_the_send() {
    with_fake_tmux(
        "codex_order::a_steered_working_turn_can_finish_after_the_send",
        || steer_current_turn(true, false),
    );
}

#[test]
fn a_steered_working_turn_can_finish_while_enter_is_pending() {
    with_fake_tmux(
        "codex_order::a_steered_working_turn_can_finish_while_enter_is_pending",
        || steer_current_turn(true, true),
    );
}

#[test]
fn live_working_pane_before_the_start_poll_keeps_the_turn() {
    with_fake_tmux(
        "codex_order::live_working_pane_before_the_start_poll_keeps_the_turn",
        || steer_current_turn(false, false),
    );
}

#[test]
fn a_ready_pane_ends_the_previous_turn_even_before_its_notify_arrives() {
    with_fake_tmux(
        "codex_order::a_ready_pane_ends_the_previous_turn_even_before_its_notify_arrives",
        || async {
            let pane = Pane::new().await;
            let f = &pane.f;
            f.svc
                .refresh_binding(&pane.idle, false)
                .await
                .expect("turn start");
            assert_eq!(f.task().await.state, AgentState::Running);
            let sent = f.send().await;
            let mut attention = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
            f.svc
                .event(pane.notice("pane-two"))
                .await
                .expect("old notify");
            assert_eq!(f.task().await, sent);
            assert_eq!(notices(&mut attention), 0);
            pane.append("new-instruction");
            f.svc
                .event(pane.notice("new-instruction"))
                .await
                .expect("new turn");
            assert_eq!(
                (f.task().await.state, notices(&mut attention)),
                (AgentState::Idle, 1)
            );
            f.close().await;
        },
    );
}

#[test]
fn a_status_redraw_with_the_same_draft_uses_the_final_pane_for_turn_ownership() {
    with_fake_tmux(
        "codex_order::a_status_redraw_with_the_same_draft_uses_the_final_pane_for_turn_ownership",
        || async {
            let pane = Pane::new().await;
            let f = &pane.f;
            f.svc
                .refresh_binding(&pane.idle, false)
                .await
                .expect("turn start");
            fs::write(
                idle_pane::fake("redraw"),
                WORKING.split_once("\n---\n").expect("fixture").1,
            )
            .expect("show working during recheck");
            let sent = f.send().await;
            assert_eq!(
                sent.follow_ups[0].delivery,
                Some(InstructionDelivery::Delivered)
            );
            let mut attention = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
            f.svc
                .event(pane.notice("pane-two"))
                .await
                .expect("working turn's only notify");
            assert_eq!(
                (f.task().await.state, notices(&mut attention)),
                (AgentState::Idle, 1)
            );
            f.close().await;
        },
    );
}
