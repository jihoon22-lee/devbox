//! What a report proves when a pane changes conversations before a send.
use super::*;

fn timestamp() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

#[test]
fn an_unsent_paste_cannot_replace_a_read_result_with_whitespace() {
    with_fake_tmux(
        "codex_order::boundary::reflow::evidence::an_unsent_paste_cannot_replace_a_read_result_with_whitespace",
        || async {
            let pane = Pane::new().await;
            let f = &pane.f;
            let seen = f
                .svc
                .attention(Default::default())
                .await
                .expect("first answer")
                .items
                .remove(0);
            f.svc
                .mark_read(crate::task_info::MarkRead {
                    id: seen.id,
                    mark: seen.mark.clone(),
                })
                .await
                .expect("read");
            let mut end = pane.verified().await;
            let CodexTurnEnd::Reported { candidate, .. } = &mut end else {
                panic!("verified report");
            };
            // The excerpt's truncation marker must not count as an answer.
            candidate.message = Some(" ".repeat(crate::limits::ATTENTION_BYTES + 10));
            fail_tmux(Some("load-buffer"));
            let result = while_pending(f, "load-buffer", async {
                f.svc.complete_codex("a", end).await.expect("held");
                assert_eq!(f.task().await.state, AgentState::Running);
            })
            .await;
            fail_tmux(None);
            result.expect_err("not sent");
            let after = f.task().await;
            assert_eq!(after.state, AgentState::Idle);
            assert_eq!(after.attention.expect("ready").kind, "standby");
            assert!(after.follow_ups.is_empty());
            let current = f
                .svc
                .attention(Default::default())
                .await
                .expect("inbox")
                .items;
            assert!(matches!(&current[..], [a] if a.mark == seen.mark && !a.unread));
            f.close().await;
        },
    );
}

#[test]
fn a_past_completion_never_ends_the_next_instruction() {
    with_fake_tmux(
        "codex_order::boundary::reflow::evidence::a_past_completion_never_ends_the_next_instruction",
        || async {
            for sampled in [false, true] {
                for future in [true, false] {
                    for during in [true, false] {
                        let f = shared_launch().await;
                        let old = rollout(&f, "primary");
                        let now = timestamp();
                        start(&old, "previous", if future { SAME } else { &now });
                        let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
                        let budget = if sampled { OBSERVE } else { Duration::ZERO };
                        let send = while_pending(&f, "send-keys", async {
                            append(
                                &old,
                                "{\"type\":\"event_msg\",\"payload\":{\"type\":\"token_count\"}}\n",
                            );
                            if during {
                                f.svc
                                    .event(report(&f, "primary", "previous"))
                                    .await
                                    .expect("old");
                            }
                        });
                        Samples::with_test_budget(budget, send).await.expect("sent");
                        if !during {
                            f.svc
                                .event(report(&f, "primary", "previous"))
                                .await
                                .expect("old");
                        }
                        assert_eq!(
                            (f.task().await.state, notices(&mut rx)),
                            (AgentState::Running, 0),
                            "sampled={sampled} future={future} during={during}"
                        );
                        start(&rollout(&f, "next"), "new", &timestamp());
                        f.svc.event(report(&f, "next", "new")).await.expect("new");
                        assert_eq!(
                            (f.task().await.state, notices(&mut rx)),
                            (AgentState::Idle, 1)
                        );
                        for (thread, turn) in [("primary", "previous"), ("next", "new")] {
                            f.svc.event(report(&f, thread, turn)).await.expect("retry");
                        }
                        assert_eq!(
                            (f.task().await.state, notices(&mut rx)),
                            (AgentState::Idle, 0)
                        );
                        f.close().await;
                    }
                }
            }
        },
    );
}

fn input(f: &Ended, thread: &str, turn: &str, text: Option<&str>) -> AgentEventParams {
    let mut event = report(f, thread, turn);
    let mut data: serde_json::Value = serde_json::from_str(&event.payload).expect("report");
    if let Some(text) = text {
        data["input-messages"] = serde_json::json!(["private marker", text]);
    } else {
        data.as_object_mut()
            .expect("object")
            .remove("input-messages");
    }
    event.payload = data.to_string();
    event
}

async fn quiet(f: &Ended) {
    use crate::watch::{Snapshot, Watcher};
    let mut watcher = Watcher::new(&f.svc).expect("patterns");
    let start = std::time::Instant::now();
    for sec in [0, 2, 12] {
        let current = Snapshot {
            task: f.task().await,
            binding: Some(f.binding().await),
        };
        let tail = if sec == 0 {
            "working".into()
        } else {
            ruled(20)
        };
        watcher
            .read(&f.svc, current, tail, start + Duration::from_secs(sec))
            .await;
        assert_eq!(
            f.task().await.state,
            if sec == 12 {
                AgentState::Idle
            } else {
                AgentState::Running
            }
        );
    }
    settle(f).await;
}

async fn assert_mark(f: &Ended) {
    let binding = f.binding().await;
    assert!(binding.thread_id.is_none());
    assert!(
        binding
            .handled_turns
            .as_ref()
            .expect("receipt")
            .contains(&("next".into(), "hand".into()))
    );
    let row = serde_json::to_value(binding).expect("saved binding");
    let ended = &row["codex_ready"]["ended"];
    assert_eq!(ended["thread"], "next");
    assert_eq!(ended["turn"], "hand");
    assert!(ended["message"].is_null());
    let (task, runtime): (String, String) = f.svc.db.read(|tx|
        tx.query_row("SELECT t.body,r.body FROM agents_tasks t JOIN agents_runtime r USING (id) WHERE t.id='a'",[],|row| Ok((row.get(0)?,row.get(1)?)))
    ).await.expect("raw saved rows");
    assert!(!task.contains("private marker") && !runtime.contains("private marker"));
}

#[test]
fn a_report_without_its_instruction_only_marks_the_boundary() {
    with_fake_tmux(
        "codex_order::boundary::reflow::evidence::a_report_without_its_instruction_only_marks_the_boundary",
        || async {
            for text in [None, Some("private marker"), Some("owned next instruction")] {
                let f = shared_launch().await;
                if text == Some("owned next instruction") {
                    f.send().await;
                }
                let before = f.send().await;
                start(&rollout(&f, "next"), "hand", SAME);
                f.svc
                    .event(input(&f, "next", "hand", text))
                    .await
                    .expect("end");
                assert_eq!(f.task().await, before);
                assert_mark(&f).await;
                f.close().await;
            }
        },
    );
}

#[test]
fn an_unsent_paste_with_an_unproven_report_restores_the_task() {
    with_fake_tmux(
        "codex_order::boundary::reflow::evidence::an_unsent_paste_with_an_unproven_report_restores_the_task",
        || async {
            let f = shared_launch().await;
            let before = f.send().await;
            start(&rollout(&f, "next"), "hand", SAME);
            let pause = idle_pane::fake("pause-load-buffer");
            let paused = idle_pane::fake("paused-load-buffer");
            fs::write(&pause, "").expect("hold");
            fail_tmux(Some("load-buffer"));
            let hook = async {
                tokio::time::timeout(Duration::from_secs(5), async {
                    while !paused.exists() {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                })
                .await
                .expect("paused");
                f.svc
                    .event(input(&f, "next", "hand", None))
                    .await
                    .expect("held");
                fs::remove_file(&pause).expect("release");
            };
            let (result, ()) = tokio::join!(f.try_send(), hook);
            fail_tmux(None);
            assert!(result.is_err());
            let after = f.task().await;
            assert_eq!(after.state, before.state);
            assert_eq!(after.follow_ups, before.follow_ups);
            assert_eq!(after.attention, before.attention);
            assert_mark(&f).await;
            quiet(&f).await;
            f.close().await;
        },
    );
}

#[test]
fn a_restart_keeps_the_announced_completion_in_the_list_without_repeating_it() {
    with_fake_tmux(
        "codex_order::boundary::reflow::evidence::a_restart_keeps_the_announced_completion_in_the_list_without_repeating_it",
        || async {
            for proven in [true, false] {
                let mut f = shared_launch().await;
                start(&rollout(&f, "previous"), "late", SAME);
                Samples::with_test_budget(Duration::ZERO, f.send()).await;
                let turn = if proven { "new" } else { "hand" };
                start(&rollout(&f, "next"), turn, SAME);
                let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
                let event = input(&f, "next", turn, proven.then_some("owned next instruction"));
                f.svc.event(event.clone()).await.expect("completion");
                if !proven {
                    quiet(&f).await;
                }
                let done = f.task().await;
                assert_eq!((done.state, notices(&mut rx)), (AgentState::Idle, 1));
                let stamp = done.attention.expect("completion");
                assert_eq!(stamp.seq, Some(done.activity_seq));

                f.restart().await;
                let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
                for replay in [false, true] {
                    if replay {
                        f.svc.event(event.clone()).await.expect("late copy");
                    }
                    let list = f
                        .svc
                        .list(crate::ListAgents::default())
                        .await
                        .expect("list");
                    let task = list.items.iter().find(|t| t.id == "a").expect("task");
                    assert_eq!(task.state, AgentState::Idle);
                    assert_eq!(task.attention.as_ref(), Some(&stamp));
                    assert_eq!(notices(&mut rx), 0);
                }
                f.close().await;
            }
        },
    );
}

#[test]
fn an_unproven_end_survives_a_restart_and_a_later_turn_is_news() {
    with_fake_tmux(
        "codex_order::boundary::reflow::evidence::an_unproven_end_survives_a_restart_and_a_later_turn_is_news",
        || async {
            let mut f = shared_launch().await;
            start(&rollout(&f, "previous"), "late", SAME);
            Samples::with_test_budget(Duration::ZERO, f.send()).await;
            let path = rollout(&f, "next");
            start(&path, "hand", SAME);
            f.svc
                .event(input(&f, "next", "hand", None))
                .await
                .expect("unproven");
            f.restart().await;
            assert_mark(&f).await;
            let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
            quiet(&f).await;
            assert_eq!(notices(&mut rx), 1);
            start(&path, "later", &timestamp());
            f.svc
                .event(report(&f, "next", "later"))
                .await
                .expect("later");
            let idle = f.task().await;
            assert_eq!((idle.state, notices(&mut rx)), (AgentState::Idle, 1));
            assert!(f.binding().await.matches("next", "later"));
            f.svc
                .event(report(&f, "previous", "late"))
                .await
                .expect("late");
            assert_eq!(f.task().await, idle);
            assert_eq!(notices(&mut rx), 0);
            assert!(f.binding().await.matches("next", "later"));
            f.close().await;
        },
    );
}

fn usage(path: &Path, count: u64) {
    let tokens = serde_json::json!({"type":"event_msg","payload":{"type":"token_count",
        "info":{"total_token_usage":{"input_tokens":count}}}});
    append(path, &format!("{tokens}\n"));
}

#[test]
fn a_hand_typed_turn_after_a_quiet_end_is_shown_as_working() {
    with_fake_tmux(
        "codex_order::boundary::reflow::evidence::a_hand_typed_turn_after_a_quiet_end_is_shown_as_working",
        || async {
            for restart in [false, true] {
                let mut f = shared_launch().await;
                let old = rollout(&f, "primary");
                start(&old, "first", SAME);
                usage(&old, 10);
                f.svc
                    .event(report(&f, "primary", "first"))
                    .await
                    .expect("first");
                settle(&f).await;
                assert_eq!(f.task().await.tokens.expect("first tokens").input, 10);
                f.send().await;
                start(&old, "interrupted", SAME);
                let path = rollout(&f, "next");
                start(&path, "hand", &timestamp());
                usage(&path, 20);
                f.svc
                    .event(report(&f, "next", "hand"))
                    .await
                    .expect("manual");
                assert_eq!(f.task().await.state, AgentState::Running);
                quiet(&f).await;
                if restart {
                    f.restart().await;
                }
                let idle = f.task().await;
                assert_eq!(idle.tokens.as_ref().expect("new tokens").input, 20);
                assert!(f.binding().await.matches("next", "hand"));
                start(&path, "later", &timestamp());
                f.svc.refresh_binding(&idle, false).await.expect("poll");
                let running = f.task().await;
                assert_eq!(running.state, AgentState::Running);
                assert!(f.binding().await.matches("next", "later"));
                assert_eq!(running.session_id.as_deref(), Some("next"));
                assert_eq!(f.svc.resume_thread(&running).await.expect("resume"), "next");
                assert_eq!(running.tokens.expect("new tokens").input, 20);
                let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
                f.svc
                    .event(report(&f, "next", "later"))
                    .await
                    .expect("later");
                assert_eq!(
                    (f.task().await.state, notices(&mut rx)),
                    (AgentState::Idle, 1)
                );
                f.close().await;
            }
        },
    );
}

#[test]
fn a_boundary_of_1_0_5_still_ends_its_turn() {
    with_fake_tmux(
        "codex_order::boundary::reflow::evidence::a_boundary_of_1_0_5_still_ends_its_turn",
        || async {
            for by_position in [false, true] {
                let f = shared_launch().await;
                let path = rollout(&f, "next");
                let budget = if by_position { OBSERVE } else { Duration::ZERO };
                Samples::with_test_budget(budget, f.send()).await;
                let mut row = serde_json::to_value(f.binding().await).expect("binding");
                let ready = row["codex_ready"].as_object_mut().expect("boundary");
                assert!(ready.remove("instruction").is_some());
                ready.remove("ended");
                assert_eq!(ready.contains_key("samples"), by_position);
                let binding: Binding = serde_json::from_value(row).expect("1.0.5 binding");
                f.svc
                    .db
                    .write(move |tx| crate::store::put_binding(tx, "a", &binding))
                    .await
                    .expect("saved");
                start(&path, "new", SAME);
                let text = (!by_position).then_some(" owned \n next   instruction ");
                f.svc
                    .event(input(&f, "next", "new", text))
                    .await
                    .expect("legacy report");
                assert_eq!(f.task().await.state, AgentState::Idle);
                assert!(f.binding().await.matches("next", "new"));
                f.close().await;
            }
        },
    );
}

#[test]
fn the_second_fast_report_cannot_repeat_a_quiet_end() {
    with_fake_tmux(
        "codex_order::boundary::reflow::evidence::the_second_fast_report_cannot_repeat_a_quiet_end",
        || async {
            let f = shared_launch().await;
            start(&rollout(&f, "primary"), "old", SAME);
            let mut rx = f.svc.hub.subscribe(crate::AgentsAttentionTopic::NAME);
            let send = while_pending(&f, "send-keys", async {
                f.svc
                    .event(report(&f, "primary", "old"))
                    .await
                    .expect("held");
                start(&rollout(&f, "next"), "hand", SAME);
                f.svc
                    .event(input(&f, "next", "hand", None))
                    .await
                    .expect("fast end");
            });
            Samples::with_test_budget(OBSERVE, send)
                .await
                .expect("delivery");
            assert_eq!(notices(&mut rx), 0);
            quiet(&f).await;
            assert!(f.binding().await.matches("next", "hand"));
            assert_eq!(notices(&mut rx), 1);
            let idle = f.task().await;
            f.svc
                .event(input(&f, "next", "hand", None))
                .await
                .expect("retry");
            assert_eq!(notices(&mut rx), 0);
            assert_eq!(f.task().await, idle);
            f.close().await;
        },
    );
}
