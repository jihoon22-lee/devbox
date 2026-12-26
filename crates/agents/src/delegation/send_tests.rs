//! Fault boundaries and confirmations of the delegation calls.
use super::{
    again_tests,
    apply_fixture::{ended, started},
    calls_tests::{answer, ask, run, setup, start},
    fault::Fault,
    model::*,
    run_tests::{child, instructions, send, status},
    test_fixture::Fixture,
};
use crate::{
    delegation::{RESULT, calls, seats_tests, text},
    state::AgentState,
};
use devbox_harness::adapter::{FailReason, TurnEnd};
use serde_json::json;

#[path = "send_tests/models.rs"]
mod models;

#[tokio::test]
async fn only_a_matching_follow_up_clears_its_warning() {
    let f = child("acceptEdits").await;
    let permission = |mode: &'static str| {
        f.write("p", move |_, chat, _| {
            chat.record.chosen.permission = Some(mode.into());
            Ok(())
        })
    };
    let warning = || {
        f.write("p", |tx, _, _| {
            let row = crate::delegation::store::delegation(tx, "p")?.expect("row");
            Ok(serde_json::to_value(row.stored.refused).expect("warning"))
        })
    };
    permission("read-only").await;
    let reply = send(&f, "1").await;
    assert!(
        reply.contains("may do more") && reply.contains("Nothing was sent."),
        "{reply}"
    );
    assert_eq!(warning().await["child"], 1);
    permission("workspace").await;
    assert_eq!(send(&f, "2").await, "Sent.");
    assert_eq!(warning().await, json!(null));
}

#[tokio::test]
async fn the_target_list_separates_permission_notes_from_delegation_levels() {
    let f = child("default").await;
    for (profile, mode, note) in [
        ("omp", "write", "명령 실행을 먼저 묻습니다"),
        ("antigravity", "accept-edits", "명령은 먼저 묻습니다"),
        ("omp", "yolo", "모든 일을 묻지 않고 합니다"),
    ] {
        f.write("p", move |tx, _, _| {
            tx.execute(
                "UPDATE agents_delegation SET body=json_set(body,
                '$.pairs[0].pair.profile',?1,'$.pairs[0].pair.settings.permission',?2,
                '$.pairs[0].pair.step','all')",
                [profile, mode],
            )?;
            Ok(())
        })
        .await;
        let list = text::list(&f.svc, "p".into()).await.expect("targets");
        assert!(list.contains(note), "{list}");
        assert!(
            list.contains("Delegation level: full access") && !list.contains("without asking"),
            "{list}"
        );
    }
}

#[tokio::test]
async fn a_narrower_reconfirmation_is_checked_even_under_the_same_cap() {
    let f = child("acceptEdits").await;
    f.write("p", |tx, _, _| {
        tx.execute_batch(
            "UPDATE agents_delegation SET body=json_set(body,
        '$.pairs[0].pair.step','reads','$.pairs[0].pair.settings.permission','plan')",
        )
    })
    .await;
    assert!(send(&f, "narrow").await.contains("may do more"));
    assert_eq!(instructions(&f).await, 0);
    again_tests::submit(&f, "a")
        .await
        .expect("the user's own instruction");
}

#[tokio::test]
async fn a_failed_turn_cannot_be_instructed_by_the_parent() {
    let f = child("default").await;
    f.apply(
        "a",
        vec![
            started("failed"),
            ended(
                "failed",
                TurnEnd::Failed {
                    reason: FailReason::Other,
                    message: "not for the model".into(),
                },
            ),
        ],
    )
    .await;
    assert_eq!(f.row("a").await.record.process, ChatProcess::On);
    assert_eq!(f.task("a").await.state, AgentState::Idle);
    assert!(status(&f, "state").await.contains("failed"));
    assert!(send(&f, "more").await.contains("not stopped"));
    assert_eq!(instructions(&f).await, 0);
}

pub(super) async fn confirmed_file(f: &Fixture) -> std::path::PathBuf {
    let folder = f.svc.paths.home.join("target");
    std::fs::create_dir_all(folder.join(".claude")).expect("settings folder");
    let file = folder.join(".claude/settings.json");
    std::fs::write(&file, "{}").expect("trusted settings");
    let target = seats_tests::folder(f, &folder, "default").await;
    let body = serde_json::to_string(&target).expect("confirmed");
    f.write("p", move |tx, _, _| {
        tx.execute(
            "UPDATE agents_children SET body=json_set(body,'$.confirmed',json(?1))",
            [&body],
        )?;
        tx.execute(
            "UPDATE agents_delegation SET body=json_set(body,'$.pairs[0]',json(?1))",
            [&body],
        )?;
        Ok(())
    })
    .await;
    file
}

#[tokio::test]
async fn a_users_pause_does_not_hide_changed_child_settings() {
    for process in [ChatProcess::Off, ChatProcess::On] {
        let f = child("default").await;
        let file = confirmed_file(&f).await;
        f.write("a", move |_, chat, _| {
            chat.record.paused = Some(PauseReason::User);
            chat.record.process = process;
            Ok(())
        })
        .await;
        std::fs::write(file, r#"{"changed":true}"#).expect("changed");
        assert!(send(&f, "1").await.contains("settings in the folder"));
        assert_eq!(f.row("a").await.record.paused, Some(PauseReason::User));
        let _opening = f.svc.gate.stop(Fault::ReopenStored);
        let Err(devbox_protocol::Fail::Domain(crate::AgentsError::FolderTrust { digest, .. })) =
            f.svc.submit(again_tests::send("a")).await
        else {
            panic!("a fresh trust question was required");
        };
        assert!(f.task("a").await.attention.is_some());
        assert_eq!(instructions(&f).await, 0);
        let mut request = again_tests::send("a");
        request.trust = Some(super::wire::TrustAnswer {
            digest,
            answer: super::wire::TrustChoice::Use,
        });
        f.svc.submit(request).await.expect("explicit consent");
        let chat = f.row("a").await;
        assert_eq!(chat.record.paused, Some(PauseReason::User));
        assert!(!chat.record.child_trust);
    }
}

#[tokio::test]
async fn the_actor_checks_folder_contents_after_waiting() {
    for process in [ChatProcess::On, ChatProcess::Off] {
        let f = child("default").await;
        let file = confirmed_file(&f).await;
        f.write("a", move |_, chat, _| {
            chat.record.process = process;
            Ok(())
        })
        .await;
        let gate = f.svc.gate.stop(Fault::ChildChecked);
        let from = ask(
            &f,
            "send",
            "send_child",
            json!({"child":"child-1","instruction":"review"}),
        )
        .await;
        let job = tokio::spawn(f.svc.clone().run_call(from));
        gate.reached().await;
        std::fs::write(file, "{\"changed\":true}").expect("same name");
        gate.release();
        job.await.expect("send");
        assert_eq!(
            answer(&f, "send").await,
            "The tool settings in the folder of child-1 changed. Only the user can instruct it now."
        );
        assert_eq!(instructions(&f).await, 0);
        assert_eq!(f.row("a").await.record.paused, Some(PauseReason::Trust));
        let _opening = f.svc.gate.stop(Fault::ReopenStored);
        assert!(matches!(
            f.svc.submit(again_tests::send("a")).await,
            Err(devbox_protocol::Fail::Domain(
                crate::AgentsError::FolderTrust { .. }
            ))
        ));
        assert_eq!(instructions(&f).await, 0);
    }
}

#[tokio::test]
async fn large_echoes_are_bounded_even_on_replay() {
    let f = setup().await;
    let name = "달".repeat(14_000);
    for (call, tool, arguments) in [
        ("1", "child_status", json!({"child":name})),
        (
            "2",
            "start_child",
            json!({"target":name,"instruction":"check"}),
        ),
        ("3", "list_targets", json!({(name.clone()):"x"})),
    ] {
        let reply = run(&f, call, tool, arguments.clone()).await;
        assert!(reply.len() <= RESULT);
        assert!(reply.matches('달').count() * "달".len() <= 200);
        let req = devbox_harness::delegate::Asked {
            call: call.into(),
            name: tool.into(),
            arguments: arguments.to_string(),
        };
        let duplicate = f
            .write("p", move |tx, chat, _| calls::asked(tx, chat, &req))
            .await;
        let calls::AskedAs::Again(Some(saved)) = duplicate else {
            panic!("not replayed")
        };
        assert_eq!(saved.text, reply);
        assert!(saved.error);
    }
}

#[tokio::test]
async fn cancelling_an_undelivered_status_does_not_delay_the_next() {
    let f = child("default").await;
    f.apply("a", vec![started("turn")]).await;
    assert!(status(&f, "1").await.contains("running"));
    f.write("p", |tx, chat, _| calls::over(tx, chat, 1, Some("1")))
        .await;
    let before = tokio::time::Instant::now();
    assert!(status(&f, "2").await.contains("running"));
    assert!(before.elapsed() < crate::delegation::HOLD);
}

#[tokio::test]
async fn cancellation_of_a_held_seat_announces_the_return() {
    use futures::FutureExt;
    let f = setup().await;
    let held = f.svc.gate.stop(Fault::SeatHeld);
    let job = tokio::spawn(f.svc.clone().run_call(start(&f, "1").await));
    held.reached().await;
    let mut events = f.svc.hub.subscribe("agents.changed");
    f.write("p", |tx, chat, _| calls::over(tx, chat, 1, Some("1")))
        .await;
    let Some(Some(devbox_core::HubMessage::Event { payload, .. })) = events.recv().now_or_never()
    else {
        panic!("missing announcement")
    };
    assert_eq!(
        serde_json::from_str::<crate::AgentsChanged>(&payload)
            .expect("event")
            .id,
        "p"
    );
    held.release();
    job.await.expect("cancelled");
}

async fn trigger(f: &Fixture, condition: &'static str) {
    f.write("p", move |tx, _, _| {
        tx.execute_batch(&format!(
            "CREATE TRIGGER reject_step BEFORE UPDATE ON agents_calls
        WHEN OLD.call='1' AND ({condition}) BEGIN SELECT raise(ABORT,'injected'); END;"
        ))
    })
    .await;
}

#[tokio::test]
async fn only_database_steps_are_retried_after_a_lost_write() {
    for condition in ["NEW.state='asked'", "NEW.state='answered'"] {
        let f = setup().await;
        let _prepare = f.svc.gate.stop(Fault::ChildPrepare);
        let held = f.svc.gate.stop(Fault::CallRetry);
        trigger(&f, condition).await;
        let first = tokio::spawn(f.svc.clone().run_call(start(&f, "1").await));
        let next = tokio::spawn(f.svc.clone().run_call(start(&f, "2").await));
        held.reached().await;
        f.write("p", |tx, _, _| tx.execute_batch("DROP TRIGGER reject_step"))
            .await;
        held.release();
        first.await.expect("first");
        next.await.expect("next");
        assert!(answer(&f, "1").await.starts_with("Started child-1"));
        assert!(answer(&f, "2").await.starts_with("Started child-2"));
        assert_eq!(
            f.write("p", |tx, _, _| tx.query_row(
                "SELECT used FROM agents_lines",
                [],
                |r| r.get::<_, u32>(0)
            ))
            .await,
            2
        );
    }
}

#[tokio::test]
async fn an_unwritable_answer_waits_for_restore_without_blocking_later_calls() {
    let f = setup().await;
    let _prepare = f.svc.gate.stop(Fault::ChildPrepare);
    trigger(&f, "NEW.state='answered'").await;
    let first = start(&f, "1").await;
    f.svc.clone().run_call(first.clone()).await;
    f.svc.clone().run_call(first).await;
    let next = start(&f, "2").await;
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        f.svc.clone().run_call(next),
    )
    .await
    .expect("next call");
    assert!(answer(&f, "2").await.starts_with("Started child-2"));
    f.write("p", |tx, _, _| {
        tx.execute_batch("DROP TRIGGER reject_step")?;
        calls::restore(tx)
    })
    .await;
    assert!(answer(&f, "1").await.starts_with("Started child-1"));
}

#[tokio::test]
async fn a_committed_start_needs_no_second_read_of_the_child() {
    let f = setup().await;
    let _prepare = f.svc.gate.stop(Fault::ChildPrepare);
    let bound = f.svc.gate.stop(Fault::SeatBound);
    let job = tokio::spawn(f.svc.clone().run_call(start(&f, "1").await));
    bound.reached().await;
    f.write("p", |tx, _, _| {
        tx.execute_batch("UPDATE agents_chats SET body='null' WHERE id<>'p'")
    })
    .await;
    bound.release();
    job.await.expect("call");
    assert!(answer(&f, "1").await.starts_with("Started child-1"));
}

#[test]
fn start_failures_are_safe_english_sentences() {
    let text = text::start_failure(&crate::AgentsError::FolderInvalid {
        path: "/secret/path".into(),
    });
    assert!(text.contains("folder"));
    assert!(!text.contains("agents.") && !text.contains("/secret"));
}

pub(super) async fn foreign_child(f: &Fixture) {
    f.chat("foreign-id", AgentState::Idle).await;
    f.write("foreign-id", |tx, _, task| {
        task.delegated_by = Some("second".into());
        tx.execute(
            "INSERT INTO agents_children(parent,number,line,state,task,request,body)
            VALUES('second',2,'p','bound','foreign-id','other','{}')",
            [],
        )?;
        Ok(())
    })
    .await;
    f.apply(
        "foreign-id",
        vec![
            started("private"),
            super::apply_fixture::said("other", "private", false, "foreign answer"),
            super::apply_fixture::completed("private"),
        ],
    )
    .await;
}

pub(super) async fn delivered(f: &Fixture, id: &str) {
    let id = id.to_owned();
    f.write("p", move |tx, chat, _| calls::told(tx, chat, 1, &id))
        .await;
}

#[tokio::test]
async fn a_full_lifetime_budget_never_starts_a_fourth_child() {
    let f = setup().await;
    let _prepare = f.svc.gate.stop(Fault::ChildPrepare);
    for call in ["1", "2", "3", "4"] {
        f.svc.clone().run_call(start(&f, call).await).await;
        if call != "4" {
            let id = f
                .svc
                .db
                .read(move |tx| {
                    tx.query_row(
                        "SELECT task FROM agents_children WHERE number=?1",
                        [call],
                        |r| r.get::<_, String>(0),
                    )
                })
                .await
                .expect("child");
            f.svc
                .chat_write(&id, 0, |_, chat, task| {
                    task.state = AgentState::Idle;
                    chat.record.direct = None;
                    chat.record.process = ChatProcess::On;
                    Ok(())
                })
                .await
                .expect("idle");
        }
    }
    assert!(answer(&f, "4").await.starts_with("All 3 starts"));
}

#[tokio::test]
async fn a_folder_check_follows_a_delegated_reopening() {
    let f = child("default").await;
    f.write("a", |_, chat, _| {
        chat.record.process = ChatProcess::Off;
        Ok(())
    })
    .await;
    let opened = f.svc.gate.stop(Fault::ReopenStored);
    assert_eq!(send(&f, "1").await, "Sent.");
    opened.reached().await;
    let chat = f.row("a").await;
    let task = f.task("a").await;
    assert_eq!(chat.generation, 2);
    let checked = f
        .svc
        .child_check(
            &chat,
            &task,
            devbox_harness::adapter::Family::Claude,
            "claude",
        )
        .await;
    assert!(matches!(checked, Ok(Some(_))));
}

#[tokio::test]
async fn an_unwritable_claim_does_not_leave_a_waiter_or_an_effect() {
    let f = setup().await;
    let _prepare = f.svc.gate.stop(Fault::ChildPrepare);
    trigger(&f, "NEW.state='asked'").await;
    f.svc.clone().run_call(start(&f, "1").await).await;
    assert!(answer(&f, "1").await.contains("Nothing was started."));
    let next = start(&f, "2").await;
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        f.svc.clone().run_call(next),
    )
    .await
    .expect("next");
    assert!(answer(&f, "2").await.starts_with("Started child-1"));
}

#[tokio::test]
async fn a_failed_halt_write_retries_the_marker_and_answer_together() {
    let f = child("default").await;
    f.apply("a", vec![started("work")]).await;
    let held = f.svc.gate.stop(Fault::CallRetry);
    trigger(&f, "NEW.state='answered'").await;
    let from = ask(&f, "1", "stop_child", json!({"child":"child-1"})).await;
    let job = tokio::spawn(f.svc.clone().run_call(from));
    held.reached().await;
    f.write("p", |tx, _, _| {
        assert!(!crate::delegation::stop::pending(tx, "a")?);
        tx.execute_batch("DROP TRIGGER reject_step")
    })
    .await;
    held.release();
    job.await.expect("stop");
    assert_eq!(answer(&f, "1").await, "Stopping.");
}

#[tokio::test]
async fn the_entire_refusal_fits_in_the_result_budget() {
    let f = setup().await;
    let from = start(&f, "1").await;
    let text = format!("Reason: {}.", "한".repeat(RESULT));
    f.write("p", move |tx, _, _| {
        calls::answered(
            tx,
            &from,
            calls::Reply {
                text,
                error: true,
                gave: None,
                status: None,
            },
        )
    })
    .await;
    let text = answer(&f, "1").await;
    assert!(text.starts_with("Reason: "));
    assert!((RESULT - 2..=RESULT).contains(&text.len()));
}

#[tokio::test]
async fn an_outage_through_deferral_recovers_without_repeating_a_start() {
    let f = setup().await;
    let _prepare = f.svc.gate.stop(Fault::ChildPrepare);
    let bound = f.svc.gate.stop(Fault::SeatBound);
    let retry = f.svc.gate.stop(Fault::DeferRetry);
    let call = start(&f, "1").await;
    let mut first = tokio::spawn(f.svc.clone().run_call(call.clone()));
    bound.reached().await;
    trigger(&f, "1").await;
    let next = tokio::spawn(f.svc.clone().run_call(start(&f, "2").await));
    bound.release();
    tokio::select! {
        _ = retry.reached() => {},
        _ = &mut first => panic!("the claimed row lost its worker"),
    }
    f.svc.clone().run_call(call).await;
    f.write("p", |tx, _, _| tx.execute_batch("DROP TRIGGER reject_step"))
        .await;
    retry.release();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        first.await.expect("first");
        next.await.expect("next");
    })
    .await
    .expect("progress");
    assert!(answer(&f, "2").await.starts_with("Started child-2"));
    assert_eq!(
        f.write("p", |tx, _, _| tx.query_row(
            "SELECT used FROM agents_lines",
            [],
            |r| r.get::<_, u32>(0)
        ))
        .await,
        2
    );
}

#[tokio::test]
async fn shutdown_cancels_a_deferral_retry_and_restore_keeps_the_effect() {
    let f = setup().await;
    let _prepare = f.svc.gate.stop(Fault::ChildPrepare);
    let bound = f.svc.gate.stop(Fault::SeatBound);
    let retry = f.svc.gate.stop(Fault::DeferRetry);
    let job = tokio::spawn(f.svc.clone().run_call(start(&f, "1").await));
    bound.reached().await;
    trigger(&f, "1").await;
    bound.release();
    retry.reached().await;
    f.svc.stop.cancel();
    tokio::time::timeout(std::time::Duration::from_secs(10), job)
        .await
        .expect("cancelled")
        .expect("worker");
    f.write("p", |tx, _, _| {
        tx.execute_batch("DROP TRIGGER reject_step")?;
        calls::restore(tx)
    })
    .await;
    assert!(answer(&f, "1").await.starts_with("Started child-1"));
}
