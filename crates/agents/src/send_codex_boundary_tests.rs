//! A Ready follow-up can beat the first verified report from the pane's conversation.
use super::*;

#[test]
fn quoted_progress_in_a_legacy_ready_pane_does_not_steer_the_previous_turn() {
    with_fake_tmux(
        "codex_order::boundary::quoted_progress_in_a_legacy_ready_pane_does_not_steer_the_previous_turn",
        || async {
            let ready = READY.split_once("\n---\n").expect("fixture").1;
            let mut failures = Vec::new();
            for phrase in ["esc to interrupt", "Working (12s)"] {
                for quoted in ["• OK", "Ask Codex to do anything"] {
                    let screen = ready.replace(quoted, &format!("Explain {phrase}."));
                    for during in [true, false] {
                        let pane = Pane::new().await;
                        let f = &pane.f;
                        f.svc
                            .refresh_binding(&pane.idle, false)
                            .await
                            .expect("start");
                        fs::write(idle_pane::fake("screen"), &screen).expect("reply or draft");
                        let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
                        let (_, after) = send_and_report(&pane, during).await;
                        let previous = (after.state, notices(&mut rx));
                        pane.append("new-instruction");
                        f.svc
                            .event(pane.notice("new-instruction"))
                            .await
                            .expect("completion");
                        let current = (f.task().await.state, notices(&mut rx));
                        f.close().await;
                        if previous != (AgentState::Running, 0) || current != (AgentState::Idle, 1)
                        {
                            failures.push((phrase, quoted, during, previous, current));
                        }
                    }
                }
            }
            assert!(
                failures.is_empty(),
                "phrase, quote location, during Enter, old, new: {failures:?}"
            );
        },
    );
}

#[test]
fn a_legacy_progress_row_or_busy_footer_still_accepts_steering() {
    with_fake_tmux(
        "codex_order::boundary::a_legacy_progress_row_or_busy_footer_still_accepts_steering",
        || async {
            for screen in [
                "• Working (12s)\n› Ask Codex to do anything\n  ? for shortcuts",
                "• Thinking (12s • esc to interrupt)\n› next\n  ? for shortcuts",
                "› next\n  Working (12s) · ? for shortcuts",
                "› next\n  esc to interrupt\n  ? for shortcuts",
            ] {
                for during in [true, false] {
                    steer_current_turn(screen, false, during).await;
                }
            }
        },
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gap {
    Unbound,
    Switched,
    Partial,
    Missing,
}

// Start from create's shared-checkout reservation. The service writes the start script,
// binds the fake tmux terminal and sees the launch enter the tool phase.
async fn shared_launch() -> Ended {
    let root = tempfile::tempdir().expect("owned home");
    let f = Ended {
        svc: service(root.path()),
        root,
    };
    let workdir = f.root.path().join("project");
    fs::create_dir(&workdir).expect("owned project");
    let now = now_ms();
    let task: AgentTask = serde_json::from_value(serde_json::json!({
        "id":"a","projectId":"p","title":"Owned","profile":"codex","baseBranch":"main",
        "branch":null,"worktreePath":null,"location":"project","workdir":workdir,"sessionId":null,"terminalId":null,
        "state":"preparing","reason":null,"attention":null,"port":20000,"prompt":"owned prompt",
        "followUps":[],"tokens":null,"prUrl":null,"closedHow":null,
        "createdMs":now,"updatedMs":now,"closedMs":null
    }))
    .expect("shared checkout");
    let mut binding = Binding::new(now);
    binding.launch_id = Some("first".into());
    f.svc.db.write(move |tx| {
        tx.execute("INSERT INTO projects_projects(id,name,path,favorite,added_ms) VALUES('p','Owned',?1,0,0)", [&task.workdir])?;
        crate::store::put(tx, &task)?;
        crate::store::put_binding(tx, "a", &binding)
    }).await.expect("first reservation");
    let profile = crate::profile::resolve(&f.svc.profiles, "codex").expect("profile");
    let project = f
        .svc
        .projects
        .get("p")
        .await
        .expect("lookup")
        .expect("project");
    let setup = f.svc.projects.setup_snapshot("p").await.expect("no setup");
    let source = Some((&project, &setup));
    f.svc
        .prepare(&f.task().await, &profile, None, source, None, None)
        .await
        .expect("launch");
    f.tool_started().await;
    assert!(f.svc.recover_tool_exit("a").await.expect("observe launch"));
    assert_eq!(f.task().await.state, AgentState::Running);
    crate::watch::Watcher::new(&f.svc).expect("Codex patterns");
    fs::write(
        idle_pane::fake("screen"),
        READY.split_once("\n---\n").expect("fixture").1,
    )
    .expect("ready");
    fs::create_dir_all(f.root.path().join(".codex/sessions")).expect("sessions");
    f
}

fn rollout(f: &Ended, thread: &str) -> PathBuf {
    let path = f
        .root
        .path()
        .join(format!(".codex/sessions/rollout-{thread}.jsonl"));
    let meta = serde_json::json!({"type":"session_meta","payload":{
        "id":thread,"timestamp":"2099-01-01T00:00:00Z","cwd":f.root.path().join("project"),
        "source":"cli","thread_source":"user"
    }});
    fs::write(&path, format!("{meta}\n")).expect("owned rollout");
    path
}

fn append(path: &Path, text: &str) {
    fs::OpenOptions::new()
        .append(true)
        .open(path)
        .expect("owned rollout")
        .write_all(text.as_bytes())
        .expect("append metadata");
}

fn start(path: &Path, turn: &str, stamp: &str) {
    let event = serde_json::json!({"type":"event_msg","timestamp":stamp,
        "payload":{"type":"task_started","turn_id":turn}});
    append(path, &format!("{event}\n"));
}

fn report(f: &Ended, thread: &str, turn: &str) -> AgentEventParams {
    AgentEventParams {
        agent_id: "a".into(),
        source: HookSource::Codex,
        launch_id: Some("first".into()),
        payload: serde_json::json!({"type":"agent-turn-complete","thread-id":thread,
            "turn-id":turn,"cwd":f.root.path().join("project"),"last-assistant-message":turn,"input-messages":["owned prompt",typed(turn)]})
        .to_string(),
        code: None,
    }
}

const EARLIER: &str = "2099-01-01T00:00:01Z";
const SAME: &str = "2099-01-01T00:00:02Z";

async fn before_followup(gap: Gap) -> (Ended, PathBuf) {
    let f = shared_launch().await;
    let path = rollout(&f, "primary");
    match gap {
        Gap::Unbound => {
            start(&rollout(&f, "foreign"), "unrelated", SAME);
            let task = f.task().await;
            assert!(
                f.svc
                    .refresh_binding_inner(&task, false, None, None)
                    .await
                    .expect("poll")
                    .is_none()
            );
            assert!(f.binding().await.thread_id.is_none());
        }
        Gap::Switched | Gap::Partial | Gap::Missing => {
            let thread = if gap == Gap::Switched {
                "other"
            } else {
                "primary"
            };
            start(&rollout(&f, thread), "older", EARLIER);
            f.svc
                .event(report(&f, thread, "older"))
                .await
                .expect("bind launch");
            settle(&f).await;
            assert!(f.binding().await.matches(thread, "older"));
        }
    }
    start(&path, "previous", SAME);
    if gap == Gap::Partial {
        append(
            &path,
            r#"{"type":"event_msg","payload":{"type":"token_count"}}"#,
        );
        let b = f.binding().await;
        let sample =
            crate::tracker::refresh(path.parent().expect("root"), &f.task().await.workdir, &b);
        assert_eq!(sample, Err(crate::tracker::Diagnostic::Invalid));
    }
    if gap == Gap::Missing {
        fs::rename(&path, path.with_extension("missing")).expect("temporarily unavailable");
    }
    (f, path)
}

fn restore(gap: Gap, path: &Path) {
    match gap {
        Gap::Partial => append(path, "\n"),
        Gap::Missing => fs::rename(path.with_extension("missing"), path).expect("available again"),
        _ => {}
    }
}

async fn while_pending<F: std::future::Future<Output = ()>>(
    f: &Ended,
    operation: &str,
    hook: F,
) -> Result<AgentTask> {
    let pause = idle_pane::fake(&format!("pause-{operation}"));
    let paused = idle_pane::fake(&format!("paused-{operation}"));
    fs::write(&pause, "").expect("hold Enter");
    let observe = async {
        tokio::time::timeout(Duration::from_secs(5), async {
            while !paused.exists() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("Enter pending");
        fs::remove_file(&paused).expect("clear marker");
        assert_eq!(
            f.task().await.follow_ups[0].delivery,
            Some(InstructionDelivery::Pending)
        );
        let result = tokio::time::timeout(Duration::from_secs(2), hook).await;
        fs::remove_file(&pause).expect("finish Enter");
        result.expect("notify must not wait for Enter");
    };
    let (sent, ()) = tokio::join!(f.try_send(), observe);
    sent
}

#[test]
fn a_late_first_verified_report_cannot_complete_a_ready_followup() {
    with_fake_tmux(
        "codex_order::boundary::a_late_first_verified_report_cannot_complete_a_ready_followup",
        || async {
            let mut failures = Vec::new();
            for gap in [Gap::Unbound, Gap::Switched, Gap::Partial, Gap::Missing] {
                for during in [true, false] {
                    let (f, path) = before_followup(gap).await;
                    let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
                    let old = async {
                        restore(gap, &path);
                        f.svc
                            .event(report(&f, "primary", "previous"))
                            .await
                            .expect("late report");
                    };
                    let sent = if during {
                        while_pending(&f, "send-keys", old)
                            .await
                            .expect("delivered")
                    } else {
                        let sent = f.send().await;
                        old.await;
                        sent
                    };
                    assert_eq!(
                        sent.follow_ups[0].delivery,
                        Some(InstructionDelivery::Delivered)
                    );
                    f.svc
                        .event(report(&f, "primary", "previous"))
                        .await
                        .expect("retry");
                    settle(&f).await;
                    let previous = (f.task().await.state, notices(&mut rx));
                    start(&path, "new", SAME);
                    for _ in 0..2 {
                        f.svc
                            .event(report(&f, "primary", "new"))
                            .await
                            .expect("new turn");
                    }
                    let current = (f.task().await.state, notices(&mut rx));
                    assert!(f.binding().await.matches("primary", "new"));
                    assert_eq!(f.task().await.attention.expect("notice").message, "new");
                    f.close().await;
                    if previous != (AgentState::Running, 0) || current != (AgentState::Idle, 1) {
                        failures.push((gap, during, previous, current));
                    }
                }
            }
            assert!(
                failures.is_empty(),
                "case, during Enter, old, new: {failures:?}"
            );
        },
    );
}

#[test]
fn progress_above_a_status_row_and_wrapped_progress_both_keep_a_working_turn() {
    with_fake_tmux(
        "codex_order::boundary::progress_above_a_status_row_and_wrapped_progress_both_keep_a_working_turn",
        || async {
            let ready = READY.split_once("\n---\n").expect("fixture").1;
            for screen in [
                ready.replace("• OK", "• Working (12s • esc to interrupt)"),
                "• Working (12s)\n  1 background terminal running\n› next\n  ? for shortcuts"
                    .into(),
                "• Thinking (12s •\n  esc to interrupt)\n› next\n  ? for shortcuts".into(),
                "• Thinking (12s • esc to\n  interrupt)\n› next\n  ? for shortcuts".into(),
            ] {
                assert!(!crate::watch::shows_prompt(&screen), "active during resume");
                steer_current_turn(&screen, true, true).await;
                steer_current_turn(&screen, true, false).await;
            }
            for phrase in [
                "Working (12s)",
                "esc to interrupt",
                "Working (12s) is a status.",
            ] {
                assert!(crate::watch::shows_prompt(
                    &ready.replace("• OK", &format!("• {phrase}"))
                ));
            }
        },
    );
}

#[test]
fn a_fast_first_report_for_a_new_turn_can_finish_before_enter_returns() {
    with_fake_tmux(
        "codex_order::boundary::a_fast_first_report_for_a_new_turn_can_finish_before_enter_returns",
        || async {
            for gap in [Gap::Unbound, Gap::Switched, Gap::Partial, Gap::Missing] {
                let (f, path) = before_followup(gap).await;
                let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
                let sent = while_pending(&f, "send-keys", async {
                    restore(gap, &path);
                    start(&path, "fast", SAME);
                    f.svc
                        .event(report(&f, "primary", "fast"))
                        .await
                        .expect("fast new turn");
                })
                .await
                .expect("delivered");
                assert_eq!(
                    sent.follow_ups[0].delivery,
                    Some(InstructionDelivery::Delivered)
                );
                assert_eq!(sent.state, AgentState::Idle, "{gap:?}");
                f.svc
                    .event(report(&f, "primary", "previous"))
                    .await
                    .expect("old");
                f.svc
                    .event(report(&f, "primary", "fast"))
                    .await
                    .expect("replay");
                assert_eq!(notices(&mut rx), 1);
                assert_eq!(f.task().await.attention.expect("notice").message, "fast");
                f.close().await;
            }
        },
    );
}

#[test]
fn same_rollout_offsets_beat_a_reversed_turn_clock_without_rewriting_each_poll() {
    with_fake_tmux(
        "codex_order::boundary::same_rollout_offsets_beat_a_reversed_turn_clock_without_rewriting_each_poll",
        || async {
            let (f, path) = before_followup(Gap::Partial).await;
            restore(Gap::Partial, &path);
            f.svc
                .refresh_binding(&f.task().await, false)
                .await
                .expect("start");
            assert!(f.binding().await.matches("primary", "previous"));
            let rev = f.svc.db.rev();
            append(
                &path,
                "{\"type\":\"event_msg\",\"payload\":{\"type\":\"token_count\"}}\n",
            );
            f.svc
                .refresh_binding(&f.task().await, false)
                .await
                .expect("same turn");
            assert_eq!(f.svc.db.rev(), rev, "only the file size changed");
            f.send().await;
            let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
            start(&path, "new", EARLIER);
            f.svc
                .event(report(&f, "primary", "new"))
                .await
                .expect("reversed clock");
            assert_eq!(
                (f.task().await.state, notices(&mut rx)),
                (AgentState::Idle, 1)
            );
            f.close().await;
        },
    );
}

#[test]
fn only_an_unsent_followup_releases_a_held_first_report() {
    with_fake_tmux(
        "codex_order::boundary::only_an_unsent_followup_releases_a_held_first_report",
        || async {
            for operation in ["load-buffer", "paste-buffer"] {
                let (f, path) = before_followup(Gap::Unbound).await;
                let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
                fail_tmux(Some(operation));
                let result = while_pending(&f, operation, async {
                    let previous = report(&f, "primary", "previous");
                    f.svc.event(previous).await.expect("previous");
                    assert_eq!(f.task().await.state, AgentState::Running);
                })
                .await;
                fail_tmux(None);
                let after = f.task().await;
                if operation == "load-buffer" {
                    assert!(matches!(result, Err(devbox_protocol::Fail::Internal(_))));
                    assert!(after.follow_ups.is_empty());
                    assert_eq!((after.state, notices(&mut rx)), (AgentState::Idle, 1));
                    assert_eq!(after.attention.expect("notice").message, "previous");
                    let inbox = f.svc.attention(Default::default()).await.expect("inbox");
                    use crate::task_info::AttentionKind::Result;
                    assert!(matches!(&inbox.items[..], [a] if a.kind == Result && a.unread));
                } else {
                    assert!(matches!(
                        result,
                        Err(devbox_protocol::Fail::Domain(AgentsError::DeliveryUnknown))
                    ));
                    assert_eq!(
                        after.follow_ups[0].delivery,
                        Some(InstructionDelivery::Unknown)
                    );
                    f.svc
                        .event(report(&f, "primary", "previous"))
                        .await
                        .expect("retry");
                    assert_eq!(
                        (f.task().await.state, notices(&mut rx)),
                        (AgentState::Running, 0)
                    );
                    start(&path, "new", SAME);
                    f.svc
                        .event(report(&f, "primary", "new"))
                        .await
                        .expect("new turn");
                    assert_eq!(
                        (f.task().await.state, notices(&mut rx)),
                        (AgentState::Idle, 1)
                    );
                }
                f.close().await;
            }
        },
    );
}

#[test]
fn restart_retains_the_boundary_but_a_failed_next_send_cannot_advance_it() {
    with_fake_tmux(
        "codex_order::boundary::restart_retains_the_boundary_but_a_failed_next_send_cannot_advance_it",
        || async {
            let (mut f, path) = before_followup(Gap::Unbound).await;
            let sent = f.send().await;
            f.restart().await;
            crate::watch::Watcher::new(&f.svc).expect("watch");
            let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
            f.svc
                .event(report(&f, "primary", "previous"))
                .await
                .expect("after restart");
            assert_eq!((f.task().await, notices(&mut rx)), (sent, 0));
            start(&path, "new", SAME);
            fail_tmux(Some("load-buffer"));
            f.try_send().await.expect_err("next instruction unsent");
            fail_tmux(None);
            f.svc
                .event(report(&f, "primary", "new"))
                .await
                .expect("completion");
            assert_eq!(
                (f.task().await.state, notices(&mut rx)),
                (AgentState::Idle, 1)
            );
            assert_eq!(f.task().await.follow_ups.len(), 1);
            f.close().await;
        },
    );
}

#[test]
fn an_unbound_turn_can_finish_writing_during_the_redraw_wait() {
    with_fake_tmux(
        "codex_order::boundary::an_unbound_turn_can_finish_writing_during_the_redraw_wait",
        || async {
            for gap in [Gap::Unbound, Gap::Switched] {
                let (f, path) = before_followup(gap).await;
                let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
                let redraw = idle_pane::fake("redraw");
                let screen = idle_pane::fake("screen");
                fs::rename(&screen, &redraw).expect("show ready on second capture");
                fs::write(&screen, working()).expect("start busy");
                let flush = async {
                    tokio::time::timeout(Duration::from_secs(5), async {
                        while redraw.exists() {
                            tokio::time::sleep(Duration::from_millis(5)).await;
                        }
                    })
                    .await
                    .expect("first capture");
                    // The first check releases the lock during the 200 ms redraw delay.
                    let _guard = f.svc.actions.lock().await;
                    tokio::time::sleep(Duration::from_millis(25)).await;
                    append(
                        &path,
                        "{\"type\":\"event_msg\",\"payload\":{\"type\":\"token_count\"}}\n",
                    );
                };
                let (sent, ()) = tokio::join!(f.send(), flush);
                f.svc
                    .event(report(&f, "primary", "previous"))
                    .await
                    .expect("old turn");
                assert_eq!((f.task().await, notices(&mut rx)), (sent, 0));
                start(&path, "new", SAME);
                f.svc
                    .event(report(&f, "primary", "new"))
                    .await
                    .expect("new turn");
                assert_eq!(notices(&mut rx), 1);
                f.close().await;
            }
        },
    );
}

#[cfg(unix)]
#[test]
fn a_replaced_rollout_or_restored_mtime_cannot_hide_a_fresh_append() {
    with_fake_tmux(
        "codex_order::boundary::a_replaced_rollout_or_restored_mtime_cannot_hide_a_fresh_append",
        || async {
            for gap in [Gap::Unbound, Gap::Switched, Gap::Partial] {
                let (f, path) = before_followup(gap).await;
                let old = path
                    .metadata()
                    .expect("old file")
                    .modified()
                    .expect("mtime");
                let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
                f.send().await;
                if gap == Gap::Partial {
                    fs::rename(&path, path.with_extension("replaced")).expect("swap");
                    rollout(&f, "primary");
                }
                start(&path, "new", SAME);
                fs::File::options()
                    .write(true)
                    .open(&path)
                    .expect("new file")
                    .set_modified(old)
                    .expect("restore timestamp");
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
        },
    );
}

#[path = "send_codex_reflow_tests.rs"]
mod reflow;
