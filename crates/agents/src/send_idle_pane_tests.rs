//! A send checks the live pane even before the idle output watcher confirms a dialog.
//! The fake tmux serves `$live.screen` and records every command in `$live.calls`.
use super::*;
use crate::{hooks::CodexCompletionCandidate, service::CodexTurnEnd};

/// /feedback's list of kinds, open over the prompt box of an Idle task (real capture): Enter
/// would pick "1. bug".
const FEEDBACK_LIST: &str = include_str!("../tests/fixtures/codex-0.172.0/feedback-list.txt");
/// Codex at its prompt with nothing running (real capture).
const READY: &str = include_str!("../tests/fixtures/codex-0.167.0/resume-ready.txt");

/// The fake `tmux`'s file `kind`: `screen` or `calls`.
pub(super) fn fake(kind: &str) -> PathBuf {
    let live = std::env::var("DEVBOX_RESUME_READY_LIVE").expect("fake");
    PathBuf::from(format!("{live}.{kind}"))
}

/// The tmux command of every call since the task became Idle, in order.
pub(super) fn calls() -> Vec<String> {
    let calls = fs::read_to_string(fake("calls")).unwrap_or_default();
    calls.lines().map(str::to_owned).collect()
}

/// Task `a` of the builtin Codex profile, Idle after its turn ended, in a live terminal whose
/// tool runs and whose pane shows the fixture `shown`. The service published its waiting
/// patterns, as a started daemon has (`watch::spawn`).
pub(super) async fn idle_showing(shown: &str) -> Ended {
    let f = Ended::new("codex", Some("primary")).await;
    crate::watch::Watcher::new(&f.svc).expect("builtin waiting patterns");
    f.svc.resume("a").await.expect("resume");
    f.tool_started().await;
    // The tracker saw the launch's turn begin, and Codex's notify reported its end.
    let mut binding = f.binding().await;
    binding.turn_id = Some("owned-turn".into());
    binding.turn_started_ms = Some(binding.launch_ms + 1);
    f.svc
        .save_binding("a", binding, false)
        .await
        .expect("tracker save");
    let reported = CodexCompletionCandidate {
        thread_id: "primary".into(),
        turn_id: "owned-turn".into(),
        cwd: f.task().await.workdir,
        message: Some("Paused.".into()),
        last_input: None,
    };
    f.svc
        .complete_codex(
            "a",
            CodexTurnEnd::Reported {
                candidate: reported,
                verified: Box::new(f.binding().await),
                from_launch: true,
                instruction: f.task().await.codex_instruction(),
            },
        )
        .await
        .expect("reported turn end");
    let idle = f.task().await;
    assert_eq!(idle.state, AgentState::Idle);
    assert_eq!(idle.attention.as_ref().expect("attention").kind, "idle");
    assert!(idle.terminal_id.is_some() && idle.session_id.is_some() && !idle.tool_exited);
    let pane = shown
        .split_once("\n---\n")
        .expect("fixture header ends with a --- line")
        .1;
    fs::write(fake("screen"), pane).expect("owned screen");
    fs::remove_file(fake("calls")).expect("the resume's tmux calls");
    f
}

#[test]
fn a_send_to_an_idle_codex_task_cannot_answer_the_feedback_list_on_its_pane() {
    with_fake_tmux(
        "idle_pane::a_send_to_an_idle_codex_task_cannot_answer_the_feedback_list_on_its_pane",
        || async {
            let f = idle_showing(FEEDBACK_LIST).await;
            let idle = (f.task().await, f.binding().await);
            let refused = f.try_send().await;
            assert!(
                matches!(
                    refused,
                    Err(devbox_protocol::Fail::Domain(AgentsError::AwaitingInput))
                ),
                "{refused:?}"
            );
            // The send read the pane and stopped there: tmux loaded and pasted no buffer and
            // sent no key.
            assert_eq!(calls(), ["list-sessions", "capture-pane"]);
            // Nothing was reserved either: the task is Idle as before, with no instruction.
            assert_eq!((f.task().await, f.binding().await), idle);
            assert_eq!(idle.0.follow_ups, []);
            f.close().await;
        },
    );
}

#[test]
fn a_send_to_an_idle_codex_task_at_its_ready_prompt_is_delivered() {
    with_fake_tmux(
        "idle_pane::a_send_to_an_idle_codex_task_at_its_ready_prompt_is_delivered",
        || async {
            // The same Idle task: only what its pane shows differs.
            let f = idle_showing(READY).await;
            let sent = f.send().await;
            assert_eq!(sent.state, AgentState::Running);
            assert_eq!(sent.follow_ups.len(), 1);
            assert_eq!(
                sent.follow_ups[0].delivery,
                Some(InstructionDelivery::Delivered)
            );
            assert_eq!(
                calls(),
                [
                    "list-sessions",
                    "capture-pane",
                    "capture-pane",
                    "load-buffer",
                    "paste-buffer",
                    "send-keys"
                ]
            );
            f.close().await;
        },
    );
}

#[test]
fn watcher_shows_and_dismisses_an_idle_dialog_without_starting_a_turn() {
    with_fake_tmux(
        "idle_pane::watcher_shows_and_dismisses_an_idle_dialog_without_starting_a_turn",
        || async {
            let f = idle_showing(FEEDBACK_LIST).await;
            use devbox_protocol::Topic;
            use futures::FutureExt;
            let mut notices = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
            let original = f.task().await;
            let original_binding = f.binding().await;
            let mut watcher = crate::watch::Watcher::new(&f.svc).expect("watcher");
            let start = std::time::Instant::now();
            let at = |seconds| start + std::time::Duration::from_secs(seconds);
            assert!(watcher.pass(&f.svc, || at(0)).await);
            assert_eq!(
                f.task().await,
                original,
                "one frame cannot establish a prompt"
            );
            // Timer jitter may deliver the following pass just before the quiet deadline.
            assert!(
                watcher
                    .pass(&f.svc, || at(2) - std::time::Duration::from_millis(1))
                    .await
            );
            assert_eq!(
                calls(),
                ["capture-pane"],
                "do not consume the pending sample early"
            );
            assert!(watcher.pass(&f.svc, || at(2)).await);
            let waiting = f.task().await;
            assert_eq!(waiting.state, AgentState::Waiting, "post-turn dialog");
            assert_eq!(
                waiting.attention.as_ref().expect("prompt").message,
                "선택을 기다립니다"
            );
            assert!(matches!(
                f.try_send().await,
                Err(devbox_protocol::Fail::Domain(AgentsError::AwaitingInput))
            ));
            assert_eq!(f.task().await, waiting);

            let Some(Some(devbox_core::HubMessage::Event { payload, .. })) =
                notices.recv().now_or_never()
            else {
                panic!("expected one waiting announcement");
            };
            let note: serde_json::Value = serde_json::from_str(&payload).expect("waiting event");
            assert_eq!(note["state"], "waiting");
            assert_eq!(note["message"], "선택을 기다립니다");
            let mut watcher = crate::watch::Watcher::new(&f.svc).expect("recreated watcher");
            fs::write(
                fake("screen"),
                READY.split_once("\n---\n").expect("header").1,
            )
            .expect("dismiss dialog");
            // A fresh pane read no longer sees the dialog, but its stored wait still blocks a send.
            assert!(matches!(
                f.try_send().await,
                Err(devbox_protocol::Fail::Domain(AgentsError::AwaitingInput))
            ));
            assert!(watcher.pass(&f.svc, || at(4)).await);
            assert_eq!(f.task().await, waiting);
            assert!(watcher.pass(&f.svc, || at(6)).await);
            let idle = f.task().await;
            assert_eq!(idle.state, AgentState::Idle);
            assert_eq!(
                idle.attention, original.attention,
                "keep the completed turn's message and time"
            );
            assert_eq!(idle.terminal_id, original.terminal_id);
            assert_eq!(idle.session_id, original.session_id);
            assert_eq!(idle.follow_ups, original.follow_ups);
            assert_eq!(f.binding().await, original_binding);
            assert!(
                notices.recv().now_or_never().is_none(),
                "restoring idle is not another completed turn"
            );
            assert!(
                calls()
                    .iter()
                    .all(|op| op == "capture-pane" || op == "list-sessions")
            );
            f.close().await;
        },
    );
}

#[test]
fn idle_pane_scans_have_a_budget_and_rotate_past_ineligible_tasks() {
    with_fake_tmux(
        "idle_pane::idle_pane_scans_have_a_budget_and_rotate_past_ineligible_tasks",
        || async {
            let f = idle_showing(READY).await;
            let initial = f.task().await;
            let mut ended = initial.clone();
            ended.id = "ended".into();
            ended.tool_exited = true;
            let mut another = initial.clone();
            another.id = "another".into();
            f.svc
                .db
                .write(move |tx| {
                    crate::store::put(tx, &ended)?;
                    crate::store::put(tx, &another)
                })
                .await
                .expect("owned additional tasks");
            let mut watcher = crate::watch::Watcher::new(&f.svc).expect("watcher");
            let start = std::time::Instant::now();
            let at = |seconds| start + std::time::Duration::from_secs(seconds);
            // Only the first idle pane is read at 0s, no second sample for its ready screen.
            for seconds in [0, 2] {
                assert!(watcher.pass(&f.svc, || at(seconds)).await);
            }
            assert_eq!(calls(), ["capture-pane"]);
            assert_eq!(f.task().await, initial);
            let dialog = FEEDBACK_LIST.split_once("\n---\n").expect("header").1;
            fs::write(fake("screen"), dialog).expect("owned dialog");
            for seconds in [4, 6] {
                assert!(watcher.pass(&f.svc, || at(seconds)).await);
            }
            assert_eq!(
                calls(),
                ["capture-pane"],
                "ended task does not capture a pane"
            );
            assert!(watcher.pass(&f.svc, || at(8)).await);
            assert_eq!(
                f.svc.get("another").await.expect("another").state,
                AgentState::Idle
            );
            assert!(watcher.pass(&f.svc, || at(10)).await);
            assert_eq!(
                f.svc.get("another").await.expect("another").state,
                AgentState::Waiting
            );
            assert_eq!(
                f.task().await,
                initial,
                "the first task's pane has not been sampled again"
            );
            assert_eq!(calls(), ["capture-pane"; 3]);
            f.close().await;
        },
    );
}

#[test]
fn idle_dialog_observations_cannot_clear_a_hook_owned_wait_or_start_a_turn() {
    with_fake_tmux(
        "idle_pane::idle_dialog_observations_cannot_clear_a_hook_owned_wait_or_start_a_turn",
        || async {
            let f = idle_showing(FEEDBACK_LIST).await;
            let mut watcher = crate::watch::Watcher::new(&f.svc).expect("watcher");
            let start = std::time::Instant::now();
            let at = |s| start + std::time::Duration::from_secs(s);
            for seconds in [0, 2] {
                assert!(watcher.pass(&f.svc, || at(seconds)).await);
            }
            let snapshot = crate::watch::Snapshot {
                task: f.task().await,
                binding: Some(f.binding().await),
            };
            assert_eq!(snapshot.task.state, AgentState::Waiting);
            f.svc
                .update("a", |task| {
                    crate::service::apply_event(
                        task,
                        &crate::state::AgentEvent::NeedsInput {
                            message: "hook question".into(),
                        },
                        10,
                    )
                })
                .await
                .expect("hook input");
            let hook = f.task().await;
            let attention = hook.attention.as_ref().expect("authoritative wait");
            assert_eq!(attention.kind, "input");
            assert!(attention.previous_idle.is_none());
            assert!(
                f.svc
                    .output_event(snapshot, None)
                    .await
                    .expect("stale read")
                    .is_none()
            );
            fs::write(
                fake("screen"),
                READY.split_once("\n---\n").expect("header").1,
            )
            .expect("clear pane");
            let reads = calls();
            for seconds in [4, 6, 8] {
                assert!(watcher.pass(&f.svc, || at(seconds)).await);
            }
            assert_eq!(f.task().await, hook);
            assert_eq!(calls(), reads, "hook-owned waits are not polled");
            f.svc
                .update("a", |task| {
                    crate::service::apply_event(
                        task,
                        &crate::state::AgentEvent::PromptSubmitted,
                        12,
                    )
                })
                .await
                .expect("hook saw the next turn");
            assert_eq!(f.task().await.state, AgentState::Running);
            f.close().await;
        },
    );
}

#[test]
fn a_turn_starting_during_an_idle_pane_check_requires_a_fresh_send() {
    with_fake_tmux(
        "idle_pane::a_turn_starting_during_an_idle_pane_check_requires_a_fresh_send",
        || async {
            let f = idle_showing(READY).await;
            fs::write(fake("hold-capture"), "").expect("pause the owned capture");
            let hook = async {
                tokio::time::timeout(std::time::Duration::from_secs(5), async {
                    while !fake("capturing").exists() {
                        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                    }
                })
                .await
                .expect("idle capture started");
                f.svc
                    .update("a", |task| {
                        crate::service::apply_event(
                            task,
                            &crate::state::AgentEvent::PromptSubmitted,
                            12,
                        )
                    })
                    .await
                    .expect("a new turn started");
                fs::remove_file(fake("hold-capture")).expect("finish the idle capture");
            };
            let (sent, ()) = tokio::join!(f.try_send(), hook);
            assert!(
                matches!(sent, Err(devbox_protocol::Fail::Domain(AgentsError::BadState { state })) if state == "changed")
            );
            assert_eq!(f.task().await.state, AgentState::Running);
            assert!(f.task().await.follow_ups.is_empty());
            assert_eq!(calls(), ["list-sessions", "capture-pane"]);
            f.close().await;
        },
    );
}

/// The menu appears immediately after a clean idle sample, the worst phase of a poll.
/// Each fake tmux round trip adds 10 ms. An early tick must not consume the confirmation,
/// and the regular cadence must leave room for the full 2-second confirmation by 7 s.
#[test]
fn idle_dialog_meets_attention_bound_despite_capture_jitter() {
    with_fake_tmux(
        "idle_pane::idle_dialog_meets_attention_bound_despite_capture_jitter",
        || async {
            use std::time::{Duration, Instant};
            let f = idle_showing(READY).await;
            let mut watcher = crate::watch::Watcher::new(&f.svc).expect("watcher");
            let start = Instant::now();
            let mut tick = start;
            let capture_time = Duration::from_millis(10);
            let mut sampled = tick;
            for round in 0..4 {
                // The first DB scan also took 10 ms. Subsequent ticks see an idle DB.
                let db_tick = if round == 0 {
                    tick + capture_time
                } else {
                    tick
                };
                let calls_before = calls().len();
                let entered = std::cell::Cell::new(false);
                assert!(
                    watcher
                        .pass(&f.svc, || {
                            if entered.replace(true) {
                                db_tick + capture_time
                            } else {
                                db_tick
                            }
                        })
                        .await
                );
                let count = calls().len();
                if count > calls_before {
                    sampled = db_tick + capture_time;
                }
                if round == 0 {
                    assert_eq!(count, 1);
                    fs::write(
                        fake("screen"),
                        FEEDBACK_LIST.split_once("\n---\n").expect("header").1,
                    )
                    .expect("open idle dialog");
                }
                if round < 3 {
                    assert_eq!(f.task().await.state, AgentState::Idle);
                }
                tick = watcher.next_pass_at(tick);
            }
            assert_eq!(f.task().await.state, AgentState::Waiting);
            assert!(sampled.duration_since(start) <= Duration::from_secs(7));
            assert_eq!(calls(), ["capture-pane"; 3]);
            f.close().await;
        },
    );
}

#[test]
fn a_partial_trust_picker_is_resampled_without_input_before_confirming() {
    with_fake_tmux(
        "idle_pane::a_partial_trust_picker_is_resampled_without_input_before_confirming",
        || async {
            use std::time::{Duration, Instant};
            let f = idle_showing(READY).await;
            f.svc
                .update("a", |task| {
                    task.profile = "claude".into();
                    true
                })
                .await
                .expect("fixture profile");
            fs::write(
                fake("screen"),
                " Accessing workspace:\n /owned\n ❯ No, exit\n   Yes, I tr",
            )
            .expect("partial");
            fs::write(
                fake("redraw"),
                " Accessing workspace:\n /owned\n ❯ No, exit\n   Yes, I trust this folder",
            )
            .expect("complete");
            let mut watcher = crate::watch::Watcher::new(&f.svc).expect("watcher");
            let start = Instant::now();
            assert!(watcher.pass(&f.svc, || start).await);
            assert!(start.elapsed() >= Duration::from_millis(100));
            assert_eq!(calls(), ["capture-pane"; 2]);
            assert_eq!(f.task().await.state, AgentState::Idle);
            assert!(
                watcher
                    .pass(&f.svc, || start + Duration::from_secs(2))
                    .await
            );
            assert_eq!(f.task().await.state, AgentState::Waiting);
            assert_eq!(calls(), ["capture-pane"; 3]);
            f.close().await;
        },
    );
}

#[test]
fn regular_idle_capture_budget_is_bounded_without_writes() {
    with_fake_tmux(
        "idle_pane::regular_idle_capture_budget_is_bounded_without_writes",
        || async {
            use std::time::{Duration, Instant};
            let f = idle_showing(READY).await;
            let before = f.svc.db.rev();
            let mut watcher = crate::watch::Watcher::new(&f.svc).expect("watcher");
            let start = Instant::now();
            for round in 0..30 {
                let tick = start + Duration::from_secs(round * 2);
                assert!(watcher.pass(&f.svc, || tick).await);
            }
            assert_eq!(calls(), ["capture-pane"; 15]);
            assert_eq!(f.svc.db.rev(), before);
            f.close().await;
        },
    );
}

#[test]
fn legacy_codex_notice_survives_a_send_until_the_new_turn_begins() {
    with_fake_tmux(
        "idle_pane::legacy_codex_notice_survives_a_send_until_the_new_turn_begins",
        || async {
            let f = idle_showing(READY).await;
            let mut old = f.binding().await;
            old.handled_turns = None;
            old.turn_offset = None;
            let verified = Box::new(old.clone());
            f.svc
                .db
                .write(move |tx| crate::store::put_binding(tx, "a", &old))
                .await
                .expect("pre-upgrade binding");
            let sent = f.send().await;
            assert_eq!(sent.state, AgentState::Running);
            let candidate = CodexCompletionCandidate {
                thread_id: "primary".into(),
                turn_id: "owned-turn".into(),
                cwd: sent.workdir.clone(),
                message: Some("late".into()),
                last_input: None,
            };
            f.svc
                .complete_codex(
                    "a",
                    CodexTurnEnd::Reported {
                        candidate,
                        verified,
                        from_launch: true,
                        instruction: sent.codex_instruction(),
                    },
                )
                .await
                .expect("ignore late completion");
            assert_eq!(f.task().await, sent);
            f.close().await;
        },
    );
}

#[test]
fn a_quoted_approval_row_does_not_refuse_a_followup() {
    with_fake_tmux(
        "idle_pane::a_quoted_approval_row_does_not_refuse_a_followup",
        || async {
            let f = idle_showing("# fixture\n---\n  1. Yes, proceed (y)\n────────────\n›\n────────────\n  fixture · /owned").await;
            let sent = f.send().await;
            assert_eq!(sent.state, AgentState::Running);
            assert_eq!(sent.follow_ups.len(), 1);
            assert_eq!(
                sent.follow_ups[0].delivery,
                Some(InstructionDelivery::Delivered)
            );
            assert_eq!(calls().iter().filter(|s| *s == "paste-buffer").count(), 1);
            assert_eq!(calls().iter().filter(|s| *s == "send-keys").count(), 1);
            f.close().await;
        },
    );
}

#[test]
fn bare_plain_prompt_accepts_a_send() {
    with_fake_tmux("idle_pane::bare_plain_prompt_accepts_a_send", || async {
        let f = idle_showing("fixture\n---\n›\n  ? for shortcuts").await;
        let sent = f.send().await;
        assert_eq!(
            sent.follow_ups[0].delivery,
            Some(InstructionDelivery::Delivered)
        );
        f.close().await;
    });
}
