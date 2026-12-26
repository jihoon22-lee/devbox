//! One notice per verified Codex turn, including pane input that ends before a poll.
use super::*;
use devbox_core::{HubMessage, HubReceiver};
use futures::FutureExt;

const CREATED: &str = "2026-10-13T00:00:01Z";
const STARTED: &str = "2026-10-13T00:00:02Z";

impl Fixture {
    fn reported(&self, turn: &str, message: &str) -> AgentEventParams {
        AgentEventParams {
            agent_id: "a".into(),
            launch_id: None,
            source: HookSource::Codex,
            payload: serde_json::json!({
                "type":"agent-turn-complete","thread-id":"primary","turn-id":turn,
                "cwd":self.workdir,"last-assistant-message":message,
            })
            .to_string(),
            code: None,
        }
    }

    async fn poll(&self) -> Binding {
        let task = self.svc.get("a").await.expect("task");
        self.svc.refresh_binding(&task, false).await.expect("poll")
    }

    async fn expect_ignored(&self, turn: &str) {
        let task = self.svc.get("a").await.expect("task");
        let rev = self.svc.db.rev();
        let mut notices = self.svc.hub.subscribe("agents.attention");
        self.svc
            .event(self.reported(turn, "late wording"))
            .await
            .expect("late notify");
        assert_eq!(self.svc.get("a").await.expect("task"), task);
        assert_eq!(self.svc.db.rev(), rev);
        assert!(notices.recv().now_or_never().is_none());
    }
}

fn exactly_one(notices: &mut HubReceiver, task: &AgentTask, message: &str) {
    let Some(Some(HubMessage::Event { payload, .. })) = notices.recv().now_or_never() else {
        panic!("expected one notice for the completed turn");
    };
    let notice: AgentsAttention = serde_json::from_str(&payload).expect("attention payload");
    let stored = task.attention.as_ref().expect("stored notice");
    assert_eq!(notice.state, AgentState::Idle);
    assert_eq!(notice.id, task.id);
    assert_eq!(notice.message, message);
    assert_eq!(stored.message, message);
    assert_eq!(notice.at_ms, Some(stored.at_ms));
    assert_eq!(notice.seq, Some(task.activity_seq));
    assert_eq!(notice.seq, stored.seq);
    assert!(notices.recv().now_or_never().is_none());
}

#[tokio::test]
async fn each_pane_turn_announces_even_with_identical_messages_and_start_times() {
    let f = Fixture::new().await;
    let path = f.rollout("primary", "user", CREATED, "one", STARTED);
    let mut notices = f.svc.hub.subscribe("agents.attention");
    let mut previous = 0;
    for (turn, text) in [("one", "done"), ("two", "done"), ("three", "changed")] {
        if turn != "one" {
            f.next_turn(&path, turn, STARTED);
        }
        f.svc.event(f.reported(turn, text)).await.expect("complete");
        let task = f.svc.get("a").await.expect("task");
        assert!(task.activity_seq > previous, "turn {turn}");
        previous = task.activity_seq;
        exactly_one(&mut notices, &task, text);
    }
}

#[tokio::test]
async fn concurrent_replays_do_not_replace_a_notice_or_consume_a_dialog_or_instruction() {
    let mut f = Fixture::new().await;
    let path = f.rollout("primary", "user", CREATED, "one", STARTED);
    let mut notices = f.svc.hub.subscribe("agents.attention");
    let (a, b) = tokio::join!(
        f.svc.event(f.reported("one", "first")),
        f.svc.event(f.reported("one", "second")),
    );
    a.expect("complete");
    b.expect("replay");
    let first = f.svc.get("a").await.expect("task");
    exactly_one(
        &mut notices,
        &first,
        &first.attention.as_ref().expect("notice").message,
    );
    f.svc.shutdown().await;
    f.svc = Fixture::service(f.svc.paths.clone());
    f.next_turn(&path, "one", "2026-10-13T00:00:03Z");
    f.expect_ignored("one").await;
    f.svc
        .update("a", |t| {
            apply_event(t, &AgentEvent::OutputWaiting { reason: None }, now_ms())
        })
        .await
        .expect("dialog");
    assert_eq!(f.state().await, AgentState::Waiting);
    f.expect_ignored("one").await;
    f.svc
        .update("a", |t| {
            apply_event(t, &AgentEvent::UserInstructed, now_ms())
        })
        .await
        .expect("send");
    assert_eq!(f.state().await, AgentState::Running);
    f.expect_ignored("one").await;
}

#[tokio::test]
async fn a_late_poll_cannot_reopen_a_completed_turn_or_roll_back_equal_timestamps() {
    let f = Fixture::new().await;
    let path = f.rollout("primary", "user", CREATED, "one", STARTED);
    let earlier = f.poll().await;
    f.complete("primary", "one").await.expect("complete");
    f.next_turn(&path, "two", STARTED);
    let pending = f.poll().await;
    f.complete("primary", "two").await.expect("complete");
    let done = f.svc.get("a").await.expect("task");
    let rev = f.svc.db.rev();
    let late = CodexTurnEnd::Reported {
        candidate: crate::hooks::parse_codex_candidate(&f.reported("one", "late").payload)
            .expect("candidate"),
        verified: Box::new(earlier.clone()),
        from_launch: false,
        instruction: done.codex_instruction(),
    };
    f.svc.complete_codex("a", late).await.expect("late notify");
    assert_eq!(f.svc.db.rev(), rev);
    for stale in [pending, earlier] {
        f.svc
            .save_binding("a", stale, false)
            .await
            .expect("late poll");
        assert_eq!(f.svc.get("a").await.expect("same task"), done);
        assert_eq!(f.svc.db.rev(), rev);
    }
    f.expect_ignored("two").await;
}

#[tokio::test]
async fn legacy_bound_turns_distinguish_a_finished_notice_from_an_unfinished_poll() {
    for completed in [false, true] {
        let f = Fixture::new().await;
        let path = f.rollout("primary", "user", CREATED, "one", STARTED);
        let legacy = serde_json::json!({
            "launch_ms":at("2026-10-13T00:00:00Z"),"thread_id":"primary",
            "rollout":path,"turn_id":"one","turn_started_ms":at(STARTED)
        });
        f.svc
            .db
            .write(move |tx| {
                tx.execute(
                    "UPDATE agents_runtime SET body=?1 WHERE id='a'",
                    [legacy.to_string()],
                )?;
                let mut task = store::get(tx, "a")?.expect("task");
                task.session_id = Some("primary".into());
                if completed {
                    apply_event(
                        &mut task,
                        &AgentEvent::TurnComplete {
                            message: Some("done".into()),
                        },
                        1,
                    );
                }
                store::put(tx, &task)
            })
            .await
            .expect("old row");
        if completed {
            f.expect_ignored("one").await;
        } else {
            let mut notices = f.svc.hub.subscribe("agents.attention");
            f.complete("primary", "one")
                .await
                .expect("finish polled turn");
            exactly_one(&mut notices, &f.svc.get("a").await.expect("task"), "done");
        }
        f.next_turn(&path, "two", "2026-10-13T00:00:04Z");
        let mut notices = f.svc.hub.subscribe("agents.attention");
        f.complete("primary", "two").await.expect("fresh turn");
        exactly_one(&mut notices, &f.svc.get("a").await.expect("task"), "done");
    }
}

#[tokio::test]
async fn discovery_of_a_new_turn_while_idle_does_not_consume_it() {
    let f = Fixture::new().await;
    let path = f.rollout("primary", "user", CREATED, "one", STARTED);
    f.complete("primary", "one").await.expect("complete");
    f.next_turn(&path, "two", "2026-10-13T00:00:04Z");
    let before = f.svc.get("a").await.expect("initial notice");
    f.svc
        .refresh_binding(&before, true)
        .await
        .expect("metadata discovery");
    assert_eq!(f.svc.get("a").await.expect("task"), before);
    let mut notices = f.svc.hub.subscribe("agents.attention");
    f.complete("primary", "two").await.expect("complete");
    exactly_one(&mut notices, &f.svc.get("a").await.expect("task"), "done");
}

#[tokio::test]
async fn in_flight_reports_cannot_finish_a_replacement_launch_or_a_closed_task() {
    let f = Fixture::new().await;
    f.rollout("primary", "user", CREATED, "one", STARTED);
    let old = f.poll().await;
    let report = |verified| CodexTurnEnd::Reported {
        verified: Box::new(verified),
        from_launch: false,
        instruction: (0, None),
        candidate: crate::hooks::parse_codex_candidate(&f.reported("one", "late").payload)
            .expect("candidate"),
    };
    let mut replacement = old.clone();
    replacement.launch_id = Some("restarted".into());
    f.seed(replacement.clone()).await;
    let running = f.svc.get("a").await.expect("restarted");
    let mut notices = f.svc.hub.subscribe("agents.attention");
    f.svc.complete_codex("a", report(old)).await.expect("late");
    assert_eq!(f.svc.get("a").await.expect("unchanged"), running);
    f.svc
        .update("a", |t| {
            apply_event(
                t,
                &AgentEvent::Closed {
                    how: crate::state::CloseHow::Archived,
                },
                now_ms(),
            )
        })
        .await
        .expect("close");
    let closed = f.svc.get("a").await.expect("closed");
    f.svc
        .complete_codex("a", report(replacement))
        .await
        .expect("closed");
    assert_eq!(f.svc.get("a").await.expect("unchanged"), closed);
    assert!(notices.recv().now_or_never().is_none());
}

#[tokio::test]
async fn failed_task_write_rolls_back_the_receipt_so_a_retry_announces_once() {
    let f = Fixture::new().await;
    f.rollout("primary", "user", CREATED, "one", STARTED);
    let before = f.svc.launch_binding("a").await.expect("binding");
    f.svc
        .db
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER fail_notice BEFORE UPDATE ON agents_tasks WHEN NEW.state='idle'
                 BEGIN SELECT RAISE(ABORT, 'fixture'); END;",
            )
        })
        .await
        .expect("install fixture");
    let mut notices = f.svc.hub.subscribe("agents.attention");
    assert!(f.complete("primary", "one").await.is_err());
    assert_eq!(f.svc.launch_binding("a").await.expect("binding"), before);
    assert!(notices.recv().now_or_never().is_none());
    f.svc
        .db
        .write(|tx| tx.execute_batch("DROP TRIGGER fail_notice"))
        .await
        .expect("restore fixture");
    f.complete("primary", "one").await.expect("retry");
    exactly_one(&mut notices, &f.svc.get("a").await.expect("task"), "done");
}

#[tokio::test]
async fn unscoped_notify_can_discover_the_primary_but_cannot_switch_conversations() {
    let f = Fixture::new().await;
    let mut launch = Binding::new(at("2026-10-13T00:00:00Z"));
    launch.launch_id = Some("live".into());
    f.seed(launch).await;
    f.svc
        .update("a", |task| {
            task.worktree_path = Some(task.workdir.clone());
            task.location = crate::model::TaskLocation::Worktree;
            true
        })
        .await
        .expect("dedicated worktree");
    f.rollout("primary", "user", CREATED, "one", STARTED);
    f.complete("automatic-title", "one")
        .await
        .expect("discovery");
    let task = f.svc.get("a").await.expect("task");
    assert_eq!(task.session_id.as_deref(), Some("primary"));
    assert_eq!(task.state, AgentState::Running);
    let mut notices = f.svc.hub.subscribe("agents.attention");
    f.complete("primary", "one")
        .await
        .expect("verified unscoped report");
    let done = f.svc.get("a").await.expect("task");
    exactly_one(&mut notices, &done, "done");
    f.rollout("other", "user", CREATED, "one", "2026-10-13T00:00:04Z");
    f.complete("other", "one")
        .await
        .expect("ignore other conversation");
    assert_eq!(f.svc.get("a").await.expect("task"), done);
    assert!(notices.recv().now_or_never().is_none());

    // A notify from this launch can switch to the newer thread, even when the turn ID
    // and text are the same. A late unscoped read of that thread alone cannot.
    let mut other = f.svc.launch_binding("a").await.expect("current launch");
    other.thread_id = Some("other".into());
    other.rollout = None;
    let verified = tracker::refresh(&f.sessions, &f.workdir, &other).expect("other rollout");
    let report = |from_launch| CodexTurnEnd::Reported {
        instruction: done.codex_instruction(),
        candidate: crate::hooks::CodexCompletionCandidate {
            thread_id: "other".into(),
            turn_id: "one".into(),
            cwd: f.workdir.clone(),
            message: Some("done".into()),
            last_input: None,
        },
        verified: Box::new(verified.clone()),
        from_launch,
    };
    f.svc
        .complete_codex("a", report(false))
        .await
        .expect("unscoped");
    assert_eq!(f.svc.get("a").await.expect("task"), done);
    f.svc
        .complete_codex("a", report(true))
        .await
        .expect("switch");
    let switched = f.svc.get("a").await.expect("task");
    assert_eq!(switched.session_id.as_deref(), Some("other"));
    assert!(switched.activity_seq > done.activity_seq);
    exactly_one(&mut notices, &switched, "done");
}

#[tokio::test]
async fn synthetic_repeat_of_an_older_task_started_cannot_reopen_or_reannounce_it() {
    let mut f = Fixture::new().await;
    let path = f.rollout("primary", "user", CREATED, "one", STARTED);
    f.complete("primary", "one").await.expect("first");
    f.next_turn(&path, "two", "2026-10-13T00:00:03Z");
    f.complete("primary", "two").await.expect("second");
    let ended = f.svc.get("a").await.expect("second notice");
    f.svc.shutdown().await;
    f.svc = Fixture::service(f.svc.paths.clone());
    // Synthetic replay of the first lifecycle entry after the second turn finished.
    f.next_turn(&path, "one", "2026-10-13T00:00:04Z");
    let mut notices = f.svc.hub.subscribe("agents.attention");
    f.complete("primary", "one").await.expect("repeat");
    assert!(notices.recv().now_or_never().is_none());
    f.poll().await;
    f.expect_ignored("one").await;
    assert_eq!(f.svc.get("a").await.expect("unchanged"), ended);
    f.next_turn(&path, "three", "2026-10-13T00:00:04Z");
    f.complete("primary", "three").await.expect("fresh");
    exactly_one(&mut notices, &f.svc.get("a").await.expect("task"), "done");
}

#[tokio::test]
async fn delivery_of_the_same_instruction_is_current_but_reuse_of_its_slot_is_not() {
    for outcome in ["same", "replaced", "unsent"] {
        let f = Fixture::new().await;
        f.rollout("primary", "user", CREATED, "one", STARTED);
        f.svc
            .update("a", |task| {
                task.follow_ups.push(FollowUp {
                    at_ms: at(STARTED),
                    text: "instruction".into(),
                    instruction_id: Some("old".into()),
                    delivery: Some(InstructionDelivery::Pending),
                });
                true
            })
            .await
            .expect("reserved");
        let verified = f.poll().await;
        let old = f.svc.get("a").await.expect("snapshot");
        f.svc
            .update("a", move |task| {
                if outcome == "unsent" {
                    task.follow_ups.pop();
                    return true;
                }
                let entry = task.follow_ups.last_mut().expect("instruction");
                if outcome == "replaced" {
                    entry.instruction_id = Some("new".into());
                }
                entry.delivery = Some(InstructionDelivery::Delivered);
                true
            })
            .await
            .expect("delivered");
        let mut notices = f.svc.hub.subscribe("agents.attention");
        let candidate = crate::hooks::parse_codex_candidate(&f.reported("one", "done").payload)
            .expect("candidate");
        let end = CodexTurnEnd::Reported {
            candidate,
            verified: Box::new(verified),
            from_launch: false,
            instruction: old.codex_instruction(),
        };
        f.svc.complete_codex("a", end).await.expect("complete");
        if outcome == "replaced" {
            assert_eq!(f.state().await, AgentState::Running);
            assert!(notices.recv().now_or_never().is_none());
            f.expect_ignored("one").await;
        } else {
            exactly_one(&mut notices, &f.svc.get("a").await.expect("task"), "done");
        }
    }
}

#[test]
fn handled_turn_history_keeps_only_the_latest_64_pairs_per_launch() {
    let mut binding = Binding::new(1);
    for n in 0..100 {
        binding.remember_turn("primary", &n.to_string());
    }
    let turns = binding.handled_turns.expect("history");
    assert_eq!(turns.len(), 64);
    assert_eq!(turns.front().expect("oldest").1, "36");
    assert_eq!(turns.back().expect("latest").1, "99");
}
