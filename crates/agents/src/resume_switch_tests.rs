use super::*;

async fn switched(quiet: bool, moved: bool) -> Fixture {
    let f = codex_fixture().await;
    let mut binding = Binding::new(at("2026-10-13T00:00:00Z"));
    binding.launch_id = Some("first".into());
    binding.thread_id = Some("primary".into());
    binding.from_chat = moved;
    if moved {
        codex_correlation_tests::chat_rollout(&f, "primary", &f.workdir);
    } else {
        f.rollout(
            "primary",
            "user",
            "2026-10-13T00:00:01Z",
            "one",
            "2026-10-13T00:00:02Z",
        );
    }
    f.seed(binding).await;
    f.svc
        .db
        .write(move |tx| {
            if moved {
                let mut task = store::get(tx, "a")?.expect("task");
                task.was_chat = true;
                store::put(tx, &task)?;
                let record = crate::past_tests::had("codex", "primary").expect("record");
                crate::past_tests::insert_chat(tx, "a", record)?;
            }
            Ok(())
        })
        .await
        .expect("task");
    let task = f.svc.get("a").await.expect("task");
    let mut binding = f.svc.refresh_binding(&task, false).await.expect("primary");
    if quiet {
        // A send was interrupted. The report for a turn typed after /new has no matching input.
        let before = f
            .svc
            .codex_before_send(&task, &binding, Default::default())
            .await;
        binding.codex_send = Some(before.reserve("sent".into()));
        let mut task = f.svc.get("a").await.expect("task");
        task.follow_ups.push(FollowUp {
            at_ms: now_ms(),
            text: "interrupted".into(),
            instruction_id: Some("sent".into()),
            delivery: Some(InstructionDelivery::Delivered),
        });
        binding.settle_codex_send(
            &mut task,
            "sent",
            Some(InstructionDelivery::Delivered),
            true,
            now_ms(),
        );
        f.svc
            .db
            .write(move |tx| {
                store::put_binding(tx, "a", &binding)?;
                store::put(tx, &task)
            })
            .await
            .expect("sent");
    }
    f.rollout(
        "second",
        "user",
        "2026-10-13T00:00:04Z",
        "two",
        "2026-10-13T00:00:05Z",
    );
    f.notify_from("first", "second", "two")
        .await
        .expect("verified");
    f
}

#[test]
fn exit_before_quiet_cannot_silently_resume_primary() {
    with_fake_tmux(
        "resume_switch_tests::exit_before_quiet_cannot_silently_resume_primary",
        || async {
            for restart in [false, true] {
                let mut f = switched(true, false).await;
                assert_eq!(f.state().await, AgentState::Running);
                exit_tool(&f, "first").await;
                let saved = f.svc.launch_binding("a").await.expect("saved");
                assert_eq!(saved.thread_id.as_deref(), Some("primary"));
                if restart {
                    let profiles = f.svc.profiles.clone();
                    f.svc = Fixture::service(f.svc.paths.clone());
                    Arc::get_mut(&mut f.svc).expect("service").profiles = profiles;
                }
                assert!(matches!(
                    f.svc.resume("a").await,
                    Err(Fail::Domain(AgentsError::SessionMetadata {
                        diagnostic: Diagnostic::Ambiguous
                    }))
                ));
                assert!(resume_files(&f).is_empty());
                assert_eq!(f.svc.launch_binding("a").await.expect("held"), saved);
                fs::remove_file(f.sessions.join("rollout-second.jsonl")).expect("removed");
                assert!(f.svc.resume("a").await.is_err());
                assert!(resume_files(&f).is_empty());
            }
        },
    );
}

async fn resume_switched(quiet: bool) {
    let f = switched(quiet, true).await;
    if quiet {
        f.svc
            .db
            .write(|tx| {
                let mut task = store::get(tx, "a")?.expect("task");
                let mut binding = store::binding(tx, "a")?.expect("binding");
                assert!(binding.quiet_end(&mut task));
                apply_event(
                    &mut task,
                    &AgentEvent::TurnComplete { message: None },
                    now_ms(),
                );
                store::put_binding(tx, "a", &binding)?;
                store::put(tx, &task)
            })
            .await
            .expect("quiet");
    }
    assert_eq!(f.state().await, AgentState::Idle);
    exit_tool(&f, "first").await;
    let binding = f.svc.launch_binding("a").await.expect("binding");
    assert!(binding.matches("second", "two") && !binding.from_chat);
    let plan = f
        .svc
        .terminal_plan(GetAgent { id: "a".into() })
        .await
        .expect("switch plan");
    assert_eq!(plan.session.as_deref(), Some("second"));
    assert!(plan.needs_confirmation);
    assert!(f.svc.resume("a").await.is_err());
    assert!(resume_files(&f).is_empty());
    let resumed = f
        .svc
        .resume_confirmed("a", Some(plan.plan))
        .await
        .expect("confirmed");
    assert_eq!(resumed.session_id.as_deref(), Some("second"));
    assert!(resume_script(&f, &current_launch(&f).await).contains(" resume 'second'"));
    f.svc
        .terminal
        .close_internal(resumed.terminal_id.as_deref().expect("terminal"))
        .await
        .expect("close fake");
}

#[test]
fn immediate_switch_can_resume_after_confirmation() {
    with_fake_tmux(
        "resume_switch_tests::immediate_switch_can_resume_after_confirmation",
        || resume_switched(false),
    );
}

#[test]
fn quiet_switch_can_resume_after_confirmation() {
    with_fake_tmux(
        "resume_switch_tests::quiet_switch_can_resume_after_confirmation",
        || resume_switched(true),
    );
}

#[test]
fn confirmed_exit_switch_rechecks_the_turn_and_changes_no_completion() {
    with_fake_tmux(
        "resume_switch_tests::confirmed_exit_switch_rechecks_the_turn_and_changes_no_completion",
        || async {
            for moved in [false, true] {
                for superseded in [false, true] {
                    let f = switched(true, moved).await;
                    exit_tool(&f, "first").await;
                    let before = f.svc.get("a").await.expect("old task");
                    let plan = f
                        .svc
                        .terminal_plan(GetAgent { id: "a".into() })
                        .await
                        .expect("switch proposal");
                    assert!(plan.needs_confirmation);
                    assert_eq!(plan.session.as_deref(), Some("second"));
                    assert!(
                        f.svc
                            .resume_confirmed("a", Some("stale".into()))
                            .await
                            .is_err()
                    );
                    assert_eq!(f.svc.get("a").await.expect("unchanged"), before);
                    if superseded {
                        f.next_turn(
                            &f.sessions.join("rollout-second.jsonl"),
                            "other",
                            "2026-10-13T00:00:07Z",
                        );
                    }
                    let result = f.svc.resume_confirmed("a", Some(plan.plan)).await;
                    if superseded {
                        assert!(result.is_err());
                        assert!(resume_files(&f).is_empty());
                        continue;
                    }
                    let resumed = result.expect("resume");
                    assert_eq!(resumed.session_id.as_deref(), Some("second"));
                    let bound = f.svc.launch_binding("a").await.expect("binding");
                    assert_eq!(bound.thread_id, resumed.session_id);
                    assert!(!bound.from_chat);
                    assert_eq!(bound.switched_session.is_some(), moved);
                    f.svc
                        .terminal
                        .close_internal(resumed.terminal_id.as_deref().expect("terminal"))
                        .await
                        .expect("close fake");
                }
            }
        },
    );
}

#[test]
fn a_quick_followup_retires_completion_but_not_the_switch_after_restart() {
    with_fake_tmux(
        "resume_switch_tests::a_quick_followup_retires_completion_but_not_the_switch_after_restart",
        || async {
            let mut f = switched(true, false).await;
            let mut task = f.svc.get("a").await.expect("running");
            let mut binding = f.svc.launch_binding("a").await.expect("held");
            assert!(binding.unproven_end(&task));
            let before = f
                .svc
                .codex_before_send(&task, &binding, Default::default())
                .await;
            binding.codex_send = Some(before.reserve("quick".into()));
            task.follow_ups.push(FollowUp {
                at_ms: now_ms(),
                text: "quick follow-up".into(),
                instruction_id: Some("quick".into()),
                delivery: Some(InstructionDelivery::Delivered),
            });
            binding.settle_codex_send(
                &mut task,
                "quick",
                Some(InstructionDelivery::Delivered),
                true,
                now_ms(),
            );
            assert!(!binding.quiet_end(&mut task));
            assert_eq!(task.state, AgentState::Running);
            f.svc
                .db
                .write(move |tx| {
                    store::put_binding(tx, "a", &binding)?;
                    store::put(tx, &task)
                })
                .await
                .expect("second send");
            // Interrupted before another completion or quiet check.
            f.next_turn(
                &f.sessions.join("rollout-second.jsonl"),
                "quick",
                "2026-10-13T00:00:07Z",
            );
            exit_tool(&f, "first").await;
            let profiles = f.svc.profiles.clone();
            f.svc = Fixture::service(f.svc.paths.clone());
            Arc::get_mut(&mut f.svc).expect("service").profiles = profiles;
            assert!(matches!(
                f.svc.resume("a").await,
                Err(Fail::Domain(AgentsError::SessionMetadata {
                    diagnostic: Diagnostic::Ambiguous
                }))
            ));
            assert!(resume_files(&f).is_empty());
            let plan = f
                .svc
                .terminal_plan(GetAgent { id: "a".into() })
                .await
                .expect("ask");
            assert!(plan.needs_confirmation);
            assert_eq!(plan.session.as_deref(), Some("second"));
            let resumed = f
                .svc
                .resume_confirmed("a", Some(plan.plan))
                .await
                .expect("choice");
            assert_eq!(resumed.session_id.as_deref(), Some("second"));
            assert!(
                f.svc
                    .launch_binding("a")
                    .await
                    .expect("new launch")
                    .pending_switch()
                    .is_none()
            );
            f.svc
                .terminal
                .close_internal(resumed.terminal_id.as_deref().expect("terminal"))
                .await
                .expect("close fake");
        },
    );
}

#[test]
fn a_fresh_switch_plan_follows_the_current_turn_and_offset_without_losing_the_report() {
    with_fake_tmux(
        "resume_switch_tests::a_fresh_switch_plan_follows_the_current_turn_and_offset_without_losing_the_report",
        || async {
            for moved in [false, true] {
                let f = switched(true, moved).await;
                let path = f.sessions.join("rollout-second.jsonl");
                exit_tool(&f, "first").await;
                let ask = || f.svc.terminal_plan(GetAgent { id: "a".into() });
                let original = ask().await.expect("initial preview");
                if moved {
                    // Force the reported turn outside the normal tail window.
                    writeln!(
                        fs::OpenOptions::new()
                            .append(true)
                            .open(&path)
                            .expect("rollout"),
                        "{}",
                        "x".repeat(8 * 1024 * 1024)
                    )
                    .expect("large intervening line");
                }
                f.next_turn(&path, "interrupted", "2026-10-13T00:00:08Z");
                assert!(
                    f.svc
                        .resume_confirmed("a", Some(original.plan.clone()))
                        .await
                        .is_err()
                );
                assert!(resume_files(&f).is_empty());
                let fresh = ask().await.expect("preview after interruption");
                assert!(fresh.needs_confirmation);
                assert_eq!(fresh.session.as_deref(), Some("second"));
                assert_ne!(original.plan, fresh.plan);
                f.next_turn(&path, "interrupted", "2026-10-13T00:00:09Z");
                assert!(
                    f.svc
                        .resume_confirmed("a", Some(fresh.plan.clone()))
                        .await
                        .is_err()
                );
                assert!(resume_files(&f).is_empty());
                let latest = ask().await.expect("new offset");
                assert_ne!(fresh.plan, latest.plan);
                let resumed = f
                    .svc
                    .resume_confirmed("a", Some(latest.plan))
                    .await
                    .expect("confirm current");
                assert_eq!(resumed.session_id.as_deref(), Some("second"));
                assert!(resume_script(&f, &current_launch(&f).await).contains(" resume 'second'"));
                f.svc
                    .terminal
                    .close_internal(resumed.terminal_id.as_deref().expect("terminal"))
                    .await
                    .expect("close fake");
            }
        },
    );
}

#[test]
fn a_newer_turn_cannot_replace_the_original_report_at_its_saved_offset() {
    with_fake_tmux(
        "resume_switch_tests::a_newer_turn_cannot_replace_the_original_report_at_its_saved_offset",
        || async {
            let f = switched(true, false).await;
            let path = f.sessions.join("rollout-second.jsonl");
            exit_tool(&f, "first").await;
            f.next_turn(&path, "next", "2026-10-13T00:00:08Z");
            let text = fs::read_to_string(&path).expect("rollout");
            let ask = || f.svc.terminal_plan(GetAgent { id: "a".into() });
            fs::write(&path, text.replace(&f.workdir, "/owned/other")).expect("changed folder");
            assert!(ask().await.is_err());
            fs::write(&path, text.replace("\"second\"", "\"others\"")).expect("changed session");
            assert!(ask().await.is_err());
            let saved = f.sessions.join("original");
            fs::rename(&path, &saved).expect("original file");
            fs::write(&path, &text).expect("same content in a different file");
            assert!(ask().await.is_err());
            fs::rename(saved, &path).expect("restore original");
            fs::write(&path, text.replace("\"two\"", "\"bad\"")).expect("different original");
            assert!(
                f.svc
                    .terminal_plan(GetAgent { id: "a".into() })
                    .await
                    .is_err()
            );
            assert!(f.svc.resume("a").await.is_err());
            assert!(resume_files(&f).is_empty());
        },
    );
}
