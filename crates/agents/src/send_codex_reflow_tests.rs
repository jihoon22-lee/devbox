//! Follow-ups across a wrapped status or a delayed non-turn append.
use super::*;
use crate::tracker::Samples;

// These fixed, deliberately skewed CLI timestamps require an actual file observation.
const OBSERVE: Duration = Duration::from_secs(2);

fn ruled(width: usize) -> String {
    let rule = "─".repeat(width);
    format!("{rule}\n› existing draft\n{rule}\n  fixture · /owned")
}

#[test]
fn a_wrapped_draft_quote_is_not_a_busy_footer() {
    with_fake_tmux(
        "codex_order::boundary::reflow::a_wrapped_draft_quote_is_not_a_busy_footer",
        || async {
            let ready = READY.split_once("\n---\n").expect("fixture").1;
            let mut failures = Vec::new();
            for phrase in [
                "Working (12s).",
                "esc to interrupt.",
                "Working (12s) in this transcript.",
            ] {
                let screen =
                    ready.replace("Ask Codex to do anything", &format!("Explain\n  {phrase}"));
                for during in [true, false] {
                    let pane = Pane::new().await;
                    let f = &pane.f;
                    fs::write(idle_pane::fake("screen"), &screen).expect("wrapped quote");
                    let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
                    let (_, after) = send_and_report(&pane, during).await;
                    let previous = (after.state, notices(&mut rx));
                    pane.append("new");
                    f.svc
                        .event(pane.notice("new"))
                        .await
                        .expect("new completion");
                    assert_eq!(
                        (f.task().await.state, notices(&mut rx)),
                        (AgentState::Idle, 1)
                    );
                    f.close().await;
                    if previous != (AgentState::Running, 0) {
                        failures.push((phrase, during, previous));
                    }
                }
            }
            assert!(
                failures.is_empty(),
                "quote, during Enter, previous: {failures:?}"
            );
        },
    );
}

#[test]
fn steering_survives_wrap_and_background_status_above_the_rule() {
    with_fake_tmux(
        "codex_order::boundary::reflow::steering_survives_wrap_and_background_status_above_the_rule",
        || async {
            let mut failures = Vec::new();
            for (width, progress) in [
                (20, "• Thinking (12s •\n  esc to interrupt)"),
                (20, "• Thinking (12s • esc to\n  interrupt)"),
                (41, "• Working (12s)\n  1 background terminal running"),
            ] {
                let screen = format!("{progress}\n{}", ruled(width));
                for during in [true, false] {
                    let pane = Pane::new().await;
                    let f = &pane.f;
                    f.svc
                        .refresh_binding(&pane.idle, false)
                        .await
                        .expect("poll");
                    fs::write(idle_pane::fake("screen"), &screen).expect("busy");
                    let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
                    let (_, task) = send_and_report(&pane, during).await;
                    let result = (task.state, notices(&mut rx));
                    if result != (AgentState::Idle, 1) {
                        failures.push((progress, during, result));
                    }
                    f.close().await;
                }
            }
            assert!(
                failures.is_empty(),
                "progress, during Enter, completion: {failures:?}"
            );
        },
    );
}

#[test]
fn token_count_during_paste_cannot_move_an_earlier_turn_past_the_send() {
    with_fake_tmux(
        "codex_order::boundary::reflow::token_count_during_paste_cannot_move_an_earlier_turn_past_the_send",
        || async {
            let mut failures = Vec::new();
            for gap in [Gap::Unbound, Gap::Switched] {
                for during in [true, false] {
                    let (f, path) = before_followup(gap).await;
                    let bound = f.binding().await;
                    let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
                    let send = while_pending(&f, "paste-buffer", async {
                        append(
                            &path,
                            "{\"type\":\"event_msg\",\"payload\":{\"type\":\"token_count\"}}\n",
                        );
                        if during {
                            f.svc
                                .event(report(&f, "primary", "previous"))
                                .await
                                .expect("old report");
                        }
                    });
                    Samples::with_test_budget(OBSERVE, send)
                        .await
                        .expect("delivered");
                    f.svc
                        .event(report(&f, "primary", "previous"))
                        .await
                        .expect("previous");
                    let result = (f.task().await.state, notices(&mut rx));
                    if result != (AgentState::Running, 0)
                        || f.binding().await.thread_id != bound.thread_id
                    {
                        failures.push((gap, during, result));
                    }
                    start(&path, "new", SAME);
                    for _ in 0..2 {
                        f.svc
                            .event(report(&f, "primary", "new"))
                            .await
                            .expect("new turn");
                    }
                    assert_eq!(
                        (f.task().await.state, notices(&mut rx)),
                        (AgentState::Idle, 1)
                    );
                    assert!(f.binding().await.matches("primary", "new"));
                    f.close().await;
                }
            }
            assert!(
                failures.is_empty(),
                "case, during paste, old report: {failures:?}"
            );
        },
    );
}

#[test]
fn a_sample_cannot_authorize_a_different_session_or_unlock_an_unscoped_notify() {
    with_fake_tmux(
        "codex_order::boundary::reflow::a_sample_cannot_authorize_a_different_session_or_unlock_an_unscoped_notify",
        || async {
            let (mut f, path) = before_followup(Gap::Unbound).await;
            let sent = Samples::with_test_budget(OBSERVE, f.send()).await;
            let b = f.binding().await;
            let metadata = serde_json::to_value(&b.codex_ready).expect("metadata");
            assert_eq!(metadata["samples"].as_array().map(Vec::len), Some(2));
            let stored = metadata.to_string();
            assert!(!stored.contains("foreign") && !stored.contains("primary"));
            assert!(!stored.contains("rollout-") && !stored.contains("owned next instruction"));
            append(
                &path,
                "{\"type\":\"event_msg\",\"payload\":{\"type\":\"token_count\"}}\n",
            );
            f.restart().await;
            let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
            for launch in [None, Some("old-launch".into())] {
                let mut other = report(&f, "foreign", "unrelated");
                other.launch_id = launch;
                f.svc.event(other).await.expect("no authority");
                assert_eq!(f.binding().await, b);
            }
            let mut wrong = report(&f, "primary", "bad-turn");
            f.svc.event(wrong.clone()).await.expect("wrong turn");
            wrong.payload = wrong
                .payload
                .replace("bad-turn", "previous")
                .replace("project", "elsewhere");
            f.svc.event(wrong).await.expect("wrong cwd");
            assert_eq!(f.binding().await, b);
            f.svc
                .event(report(&f, "primary", "previous"))
                .await
                .expect("late report after restart");
            assert_eq!(f.task().await, sent);
            assert!(f.binding().await.thread_id.is_none());
            assert_eq!(notices(&mut rx), 0);
            start(&path, "fresh", SAME);
            f.svc
                .event(report(&f, "primary", "fresh"))
                .await
                .expect("latest primary");
            assert!(f.binding().await.matches("primary", "fresh"));
            assert!(f.binding().await.codex_ready.is_none());
            assert_eq!(notices(&mut rx), 1);
            f.close().await;
        },
    );
}

#[test]
fn the_exact_bound_file_still_works_outside_the_date_sample() {
    with_fake_tmux(
        "codex_order::boundary::reflow::the_exact_bound_file_still_works_outside_the_date_sample",
        || async {
            let f = shared_launch().await;
            let path = rollout(&f, "primary");
            let old = f.root.path().join(".codex/sessions/2001/01/01");
            fs::create_dir_all(&old).expect("old conversation");
            let dated = old.join("rollout-primary.jsonl");
            fs::rename(path, &dated).expect("dated file");
            start(&dated, "older", EARLIER);
            f.svc
                .event(report(&f, "primary", "older"))
                .await
                .expect("bind older conversation");
            settle(&f).await;
            start(&dated, "previous", SAME);
            append(
                &dated,
                "{\"type\":\"event_msg\",\"payload\":{\"type\":\"token_count\"}}",
            );
            let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
            let sent = f.send().await;
            append(&dated, "\n");
            f.svc
                .event(report(&f, "primary", "previous"))
                .await
                .expect("old turn");
            assert_eq!(f.task().await, sent);
            assert_eq!(notices(&mut rx), 0);
            start(&dated, "fresh", SAME);
            f.svc
                .event(report(&f, "primary", "fresh"))
                .await
                .expect("new turn");
            assert_eq!(notices(&mut rx), 1);
            f.close().await;
        },
    );
}

const PAST: &str = "2020-01-01T00:00:02Z";
const TOKEN: &str = "{\"type\":\"event_msg\",\"payload\":{\"type\":\"token_count\"}}\n";

async fn old_start(crowded: bool) -> (Ended, PathBuf) {
    let f = shared_launch().await;
    // Make the fixture launch earlier than both fixed CLI stamps.
    let mut binding = f.binding().await;
    binding.launch_ms = 1;
    f.svc
        .db
        .write(move |tx| crate::store::put_binding(tx, "a", &binding))
        .await
        .expect("launch time");
    let path = rollout(&f, "primary");
    start(&path, "previous", PAST);
    if crowded {
        fs::File::options()
            .write(true)
            .open(&path)
            .expect("older rollout")
            .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1))
            .expect("old mtime");
        for n in 0..32 {
            rollout(&f, &format!("other-{n}"));
        }
    }
    (f, path)
}

#[test]
fn a_verified_older_start_with_newer_usage_survives_sample_eviction() {
    with_fake_tmux(
        "codex_order::boundary::reflow::a_verified_older_start_with_newer_usage_survives_sample_eviction",
        || async {
            let mut failures = Vec::new();
            for during in [true, false] {
                let (f, path) = old_start(true).await;
                let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
                while_pending(&f, "paste-buffer", async {
                    append(&path, TOKEN);
                    if during {
                        f.svc
                            .event(report(&f, "primary", "previous"))
                            .await
                            .expect("late during");
                    }
                })
                .await
                .expect("delivered");
                f.svc
                    .event(report(&f, "primary", "previous"))
                    .await
                    .expect("late after");
                let result = (f.task().await.state, notices(&mut rx));
                if result != (AgentState::Running, 0) {
                    failures.push((during, result));
                }
                start(&path, "new", SAME);
                append(&path, TOKEN);
                f.svc
                    .event(report(&f, "primary", "new"))
                    .await
                    .expect("new turn");
                assert_eq!(
                    (f.task().await.state, notices(&mut rx)),
                    (AgentState::Idle, 1)
                );
                f.close().await;
            }
            assert!(failures.is_empty(), "during, previous: {failures:?}");
        },
    );
}

#[test]
fn an_older_cli_clock_alone_never_discards_a_fast_new_turn() {
    with_fake_tmux(
        "codex_order::boundary::reflow::an_older_cli_clock_alone_never_discards_a_fast_new_turn",
        || async {
            for case in ["sampled append", "only start", "new file", "restored mtime"] {
                let (f, path) = old_start(case != "sampled append").await;
                let saved_time = path.metadata().expect("file").modified().expect("time");
                let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
                let send = while_pending(&f, "send-keys", async {
                    if case == "new file" {
                        fs::rename(&path, path.with_extension("old")).expect("replace");
                        rollout(&f, "primary");
                    }
                    start(&path, "new", PAST);
                    if case != "only start" {
                        append(&path, TOKEN);
                    }
                    if case == "restored mtime" {
                        fs::File::options()
                            .write(true)
                            .open(&path)
                            .expect("file")
                            .set_modified(saved_time)
                            .expect("restore timestamp");
                    }
                    f.svc
                        .event(report(&f, "primary", "new"))
                        .await
                        .expect("fast completion");
                });
                let sent = if case == "sampled append" {
                    Samples::with_test_budget(OBSERVE, send).await
                } else {
                    send.await
                }
                .expect("delivered");
                assert_eq!(
                    (sent.state, notices(&mut rx)),
                    (AgentState::Idle, 1),
                    "{case}"
                );
                f.close().await;
            }
        },
    );
}

#[test]
fn an_expired_sample_keeps_an_older_start_and_new_report_separate() {
    with_fake_tmux(
        "codex_order::boundary::reflow::an_expired_sample_keeps_an_older_start_and_new_report_separate",
        || async {
            let (mut f, path) = old_start(false).await;
            let sent = Samples::with_test_budget(Duration::ZERO, f.send()).await;
            let metadata = serde_json::to_value(&f.binding().await.codex_ready).expect("metadata");
            assert!(metadata.is_object() && metadata.get("samples").is_none());
            append(&path, TOKEN);
            f.restart().await;
            let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
            f.svc
                .event(report(&f, "primary", "previous"))
                .await
                .expect("late report");
            assert_eq!(f.task().await, sent);
            assert!(f.binding().await.thread_id.is_none());
            assert_eq!(notices(&mut rx), 0);
            start(&path, "fresh", SAME);
            for _ in 0..2 {
                f.svc
                    .event(report(&f, "primary", "fresh"))
                    .await
                    .expect("first report and retry");
            }
            assert!(f.binding().await.matches("primary", "fresh"));
            assert_eq!(
                (f.task().await.state, notices(&mut rx)),
                (AgentState::Idle, 1)
            );
            f.close().await;
        },
    );
}

#[path = "send_codex_evidence_tests.rs"]
mod evidence;
