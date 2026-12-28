use super::queue::scheduled;
use super::*;
use crate::{
    fake_manager_test_support::{FAKE_MANAGER, in_a_fake_manager},
    personal_run_tests::{fixture, folder, save},
    scheduler::start_runner,
};
use std::path::PathBuf;

async fn due(f: &Fixture) -> Scheduler {
    let scheduler = test_scheduler(
        f.runs.clone(),
        Arc::new(|| BASE + 1000),
        start_runner(f.runs.clone()),
    );
    scheduler.tick(false).await.expect("due");
    scheduler
}

async fn last(f: &Fixture) -> (ScheduleOutcome, Option<String>) {
    f.db.read(|tx| {
        tx.query_row(
            "SELECT result,run_id FROM runtime_schedule_claims WHERE schedule_id='daily'",
            [],
            |row| {
                let text: String = row.get(0)?;
                Ok((serde_json::from_str(&text).expect("result"), row.get(1)?))
            },
        )
    })
    .await
    .expect("claim")
}

async fn lost_response(failure: &str) {
    let f = fixture().await;
    save(&f, "task", &folder(&f, "work"), &[]).await;
    scheduled(&f, "daily", "task").await;
    let manager = PathBuf::from(std::env::var_os(FAKE_MANAGER).expect("owned manager"));
    std::fs::write(manager.join(failure), "").expect("manager mode");
    let scheduler = due(&f).await;
    scheduler.drain().await;
    let run = f
        .runs
        .runs(RunsQuery::default())
        .await
        .expect("runs")
        .items
        .remove(0);
    let expected = if failure == "blind" {
        ScheduleOutcome::Unknown
    } else {
        ScheduleOutcome::Running
    };
    assert_eq!(last(&f).await, (expected, Some(run.id.clone())));
    scheduler.tick(false).await.expect("same time");
    scheduler.drain().await;
    assert_eq!(
        std::fs::read_to_string(manager.join("submissions")).expect("count"),
        "submitted\n"
    );
    if failure != "blind" {
        let store = exit_record::ExitStore::new(
            &f.runs
                .execution()
                .expect("config")
                .paths
                .data_dir
                .join("runs"),
            &run.id,
        )
        .expect("exit");
        store.begin("owned").expect("attempt");
        store
            .finish(&exit_record::ExitRecord {
                attempt_id: "owned".into(),
                code: Some(0),
                signal: None,
                ended_ms: exit_record::now_ms(),
                by: exit_record::ExitSource::Wrapper,
                service_result: None,
            })
            .expect("exit");
        f.runs.reconcile_one(&run.id).await.expect("reconcile");
        assert_eq!(last(&f).await.0, ScheduleOutcome::Succeeded);
    }
}

#[tokio::test]
async fn an_unwritable_unknown_outcome_never_becomes_a_failure() {
    if !in_a_fake_manager(
        module_path!(),
        "an_unwritable_unknown_outcome_never_becomes_a_failure",
    ) {
        return;
    }
    retry_unknown(ExitTiming::NoExit).await;
}

#[tokio::test]
async fn a_queued_unknown_claim_keeps_the_later_exit() {
    if in_a_fake_manager(
        module_path!(),
        "a_queued_unknown_claim_keeps_the_later_exit",
    ) {
        retry_unknown(ExitTiming::BeforeRecovery).await;
    }
}

#[tokio::test]
async fn recovery_guard_exit_arrives_before_the_queued_unknown_is_retried() {
    if in_a_fake_manager(
        module_path!(),
        "recovery_guard_exit_arrives_before_the_queued_unknown_is_retried",
    ) {
        retry_unknown(ExitTiming::AfterRecovery).await;
    }
}

#[tokio::test]
async fn recovery_guard_repeated_notice_preserves_the_unknown_with_a_queued_exit() {
    if in_a_fake_manager(
        module_path!(),
        "recovery_guard_repeated_notice_preserves_the_unknown_with_a_queued_exit",
    ) {
        retry_unknown(ExitTiming::Redelivered).await;
    }
}

enum ExitTiming {
    NoExit,
    BeforeRecovery,
    AfterRecovery,
    Redelivered,
}

async fn retry_unknown(timing: ExitTiming) {
    let f = fixture().await;
    save(&f, "task", &folder(&f, "work"), &[]).await;
    scheduled(&f, "daily", "task").await;
    let manager = PathBuf::from(std::env::var_os(FAKE_MANAGER).expect("owned manager"));
    std::fs::write(manager.join("blind"), "").expect("no observation");
    let mut alerts = f.hub.subscribe("notify.raised");
    f.db.write(|tx| {
        tx.execute_batch(
            r#"CREATE TRIGGER reject_unknown BEFORE UPDATE OF result ON runtime_schedule_claims
        WHEN NEW.result='"unknown"' BEGIN SELECT RAISE(ABORT,'unavailable'); END;"#,
        )
    })
    .await
    .expect("reject unknown");
    let scheduler = due(&f).await;
    scheduler.drain().await;
    let (outcome, id) = last(&f).await;
    assert_eq!(outcome, ScheduleOutcome::Running);
    let id = id.expect("submitted run");
    let ended = !matches!(timing, ExitTiming::NoExit);
    if ended {
        let recovered = matches!(timing, ExitTiming::AfterRecovery);
        f.db.write(move |tx| {
            if recovered {
                tx.execute_batch("DROP TRIGGER reject_unknown")
            } else {
                tx.execute_batch(
                    "CREATE TRIGGER reject_exit BEFORE UPDATE ON runtime_runs
                     BEGIN SELECT RAISE(ABORT,'run unavailable'); END;",
                )
            }
        })
        .await
        .expect("simulate database availability");
        std::fs::remove_file(manager.join("blind")).expect("observe again");
        let runs = f
            .runs
            .execution()
            .expect("config")
            .paths
            .data_dir
            .join("runs");
        let store = exit_record::ExitStore::new(&runs, &id).expect("store");
        store.begin("owned").expect("attempt");
        store
            .finish(&exit_record::ExitRecord {
                attempt_id: "owned".into(),
                code: Some(7),
                signal: None,
                ended_ms: exit_record::now_ms(),
                by: exit_record::ExitSource::Wrapper,
                service_result: None,
            })
            .expect("exit");
        assert_eq!(
            f.runs
                .exited(exit_record::Exited {
                    run_id: id.clone(),
                    attempt_id: "owned".into()
                })
                .await
                .is_ok(),
            recovered
        );
    }
    f.db.write(|tx| {
        tx.execute_batch(
            "DROP TRIGGER IF EXISTS reject_unknown; DROP TRIGGER IF EXISTS reject_exit",
        )
    })
    .await
    .expect("restore");
    if matches!(timing, ExitTiming::Redelivered) {
        f.runs
            .exited(exit_record::Exited {
                run_id: id.clone(),
                attempt_id: "owned".into(),
            })
            .await
            .expect("exit after writes recovered");
    }
    scheduler.tick(false).await.expect("retry");
    scheduler.drain().await;
    assert_eq!(last(&f).await, (ScheduleOutcome::Unknown, Some(id.clone())));
    let run = f.runs.stored(&id).await.expect("run").run;
    if ended {
        assert_eq!(run.state, RunState::Failed);
        assert_eq!(run.exit.expect("saved exit").code, Some(7));
    } else {
        assert!(run.state.is_live());
    }
    assert_eq!(restart::raised(&mut alerts).await, 0);
    assert_eq!(
        std::fs::read_to_string(manager.join("submissions")).expect("starts"),
        "submitted\n"
    );
}

#[tokio::test]
async fn review_accepted_then_timeout() {
    if in_a_fake_manager(module_path!(), "review_accepted_then_timeout") {
        lost_response("timeout").await;
    }
}
#[tokio::test]
async fn review_first_status_read_fails() {
    if in_a_fake_manager(module_path!(), "review_first_status_read_fails") {
        lost_response("miss").await;
    }
}
#[tokio::test]
async fn review_observation_stays_unavailable() {
    if in_a_fake_manager(module_path!(), "review_observation_stays_unavailable") {
        lost_response("blind").await;
    }
}

#[tokio::test]
async fn review_recreated_schedule_does_not_inherit_another_task() {
    let f = fixture().await;
    save(&f, "new", &folder(&f, "new"), &[]).await;
    scheduled(&f, "daily", "new").await;
    f.db.write(|tx|tx.execute_batch(r#"INSERT INTO runtime_schedule_claims(owner,schedule_id,task,at_ms,result,run_id) VALUES('personal','daily','old',1,'"failed"','unrelated')"#)).await.expect("history");
    let list = f
        .runs
        .schedules(SchedulesQuery {
            owner: Some(RunOwner::Personal),
            project_id: None,
        })
        .await
        .expect("schedules");
    assert!(list.items[0].last.is_none());
}

#[tokio::test]
async fn review_refusal_after_a_successful_step_has_no_run_link() {
    if !in_a_fake_manager(
        module_path!(),
        "review_refusal_after_a_successful_step_has_no_run_link",
    ) {
        return;
    }
    let f = fixture().await;
    save(&f, "first", &folder(&f, "first"), &[]).await;
    let target = folder(&f, "task");
    save(&f, "task", &target, &["first"]).await;
    scheduled(&f, "daily", "task").await;
    let scheduler = due(&f).await;
    restart::until("first runs", async || {
        f.runs
            .runs(RunsQuery::default())
            .await
            .expect("runs")
            .items
            .iter()
            .any(|run| run.state == RunState::Running)
    })
    .await;
    let run = f
        .runs
        .runs(RunsQuery::default())
        .await
        .expect("runs")
        .items
        .remove(0);
    std::fs::rename(&target, f.root.path().join("moved")).expect("moved by first step");
    let store = exit_record::ExitStore::new(
        &f.runs
            .execution()
            .expect("config")
            .paths
            .data_dir
            .join("runs"),
        &run.id,
    )
    .expect("exit");
    store.begin("owned").expect("attempt");
    store
        .finish(&exit_record::ExitRecord {
            attempt_id: "owned".into(),
            code: Some(0),
            signal: None,
            ended_ms: exit_record::now_ms(),
            by: exit_record::ExitSource::Wrapper,
            service_result: None,
        })
        .expect("exit");
    scheduler.drain().await;
    assert_eq!(last(&f).await, (ScheduleOutcome::Failed, None));
}

#[tokio::test]
async fn look_helper_killed_after_acceptance() {
    if in_a_fake_manager(module_path!(), "look_helper_killed_after_acceptance") {
        lost_response("signal").await;
    }
}

#[tokio::test]
async fn owned_attempt_ignores_another_invocations_failure() {
    if in_a_fake_manager(
        module_path!(),
        "owned_attempt_ignores_another_invocations_failure",
    ) {
        stale_unit(1).await;
    }
}

#[tokio::test]
async fn owned_attempt_keeps_its_files_on_another_invocations_folder_failure() {
    if in_a_fake_manager(
        module_path!(),
        "owned_attempt_keeps_its_files_on_another_invocations_folder_failure",
    ) {
        stale_unit(launch::NO_FOLDER_EXIT).await;
    }
}

async fn running_attempt() -> (Fixture, Run, exit_record::ExitStore) {
    let f = fixture().await;
    save(&f, "task", &folder(&f, "work"), &[]).await;
    scheduled(&f, "daily", "task").await;
    due(&f).await.drain().await;
    let (result, id) = last(&f).await;
    assert_eq!(result, ScheduleOutcome::Running);
    let id = id.expect("accepted");
    let run = f.runs.stored(&id).await.expect("running").run;
    assert_eq!(run.attempt_id.as_deref(), Some("owned"));
    let paths = &f.runs.execution().expect("config").paths;
    let store = exit_record::ExitStore::new(&paths.data_dir.join("runs"), &id).expect("store");
    (f, run, store)
}

fn show_failure(id: &str, status: i32) {
    let manager = PathBuf::from(std::env::var_os(FAKE_MANAGER).expect("owned manager"));
    devbox_test_support::write_executable(
        &manager.join("systemctl"),
        &format!(
            "#!/bin/sh\n[ \"$2\" = show ] || exit 1\ncat <<EOF\n\
             LoadState=loaded\nActiveState=failed\nSubState=failed\nResult=exit-code\n\
             NRestarts=0\nMainPID=0\nInvocationID={id}\nExecMainStatus={status}\nEOF\n"
        ),
    );
}

#[tokio::test]
async fn owned_attempt_waits_for_its_own_folder_failure() {
    if !in_a_fake_manager(
        module_path!(),
        "owned_attempt_waits_for_its_own_folder_failure",
    ) {
        return;
    }
    let (f, run, store) = running_attempt().await;
    let mut alerts = f.hub.subscribe("notify.raised");
    show_failure("earlier", launch::NO_FOLDER_EXIT);
    assert_eq!(f.runs.reconcile_one(&run.id).await.expect("stale"), run);
    assert!(store.current_attempt().expect("attempt").is_none());
    assert!(store.read().expect("exit").is_none());
    assert_eq!(last(&f).await.0, ScheduleOutcome::Running);
    assert_eq!(restart::raised(&mut alerts).await, 0);

    show_failure("owned", launch::NO_FOLDER_EXIT);
    let failed = f.runs.reconcile_one(&run.id).await.expect("current");
    assert_eq!(failed.state, RunState::Failed);
    assert_eq!(store.current_attempt().expect("attempt"), run.attempt_id);
    assert_eq!(failed.exit, store.read().expect("exit"));
    assert_eq!(
        failed.exit.expect("folder failure").code,
        Some(launch::NO_FOLDER_EXIT)
    );
    assert_eq!(last(&f).await.0, ScheduleOutcome::Failed);
    assert_eq!(restart::raised(&mut alerts).await, 1);
}

async fn stale_unit(status: i32) {
    let (f, run, store) = running_attempt().await;
    let mut alerts = f.hub.subscribe("notify.raised");
    let id = run.id.clone();
    store.begin("owned").expect("current attempt");
    let exit = exit_record::ExitRecord {
        attempt_id: "owned".into(),
        code: Some(0),
        signal: None,
        ended_ms: exit_record::now_ms(),
        by: exit_record::ExitSource::Wrapper,
        service_result: None,
    };
    assert!(store.finish(&exit).expect("owned exit"));
    show_failure("earlier", status);
    f.runs
        .exited(exit_record::Exited {
            run_id: id.clone(),
            attempt_id: "owned".into(),
        })
        .await
        .expect("exit report");
    assert_eq!(store.current_attempt().expect("attempt"), run.attempt_id);
    assert_eq!(store.read().expect("exit").as_ref(), Some(&exit));
    let observed = f.runs.stored(&id).await.expect("reconciled").run;
    assert_eq!(observed.state, RunState::Exited);
    assert_eq!(observed.exit, Some(exit));
    assert_eq!(last(&f).await, (ScheduleOutcome::Succeeded, Some(id)));
    assert_eq!(restart::raised(&mut alerts).await, 0);
    let manager = PathBuf::from(std::env::var_os(FAKE_MANAGER).expect("owned manager"));
    assert_eq!(
        std::fs::read_to_string(manager.join("submissions")).expect("count"),
        "submitted\n"
    );
}

#[tokio::test]
async fn missing_exit_notice_recovers_once_even_if_the_manager_was_temporarily_blind() {
    if in_a_fake_manager(
        module_path!(),
        "missing_exit_notice_recovers_once_even_if_the_manager_was_temporarily_blind",
    ) {
        recover_lost_notice(false).await;
    }
}

#[tokio::test]
async fn recovery_guard_restart_rejects_an_earlier_exit_and_accepts_the_current_one() {
    if in_a_fake_manager(
        module_path!(),
        "recovery_guard_restart_rejects_an_earlier_exit_and_accepts_the_current_one",
    ) {
        recover_lost_notice(true).await;
    }
}

async fn recover_lost_notice(restart_daemon: bool) {
    let mut f = fixture().await;
    save(&f, "task", &folder(&f, "work"), &[]).await;
    scheduled(&f, "daily", "task").await;
    f.runs.initialize_runs().await.expect("observe exits");
    let mut alerts = f.hub.subscribe("notify.raised");
    let mut scheduler = due(&f).await;
    scheduler.drain().await;
    let (result, id) = last(&f).await;
    assert_eq!(result, ScheduleOutcome::Running);
    let id = id.expect("accepted");
    let store = exit_record::ExitStore::new(
        &f.runs
            .execution()
            .expect("config")
            .paths
            .data_dir
            .join("runs"),
        &id,
    )
    .expect("exit");
    let finish = |attempt: &str| {
        store.begin(attempt).expect("attempt");
        assert!(
            store
                .finish(&exit_record::ExitRecord {
                    attempt_id: attempt.into(),
                    code: Some(1),
                    signal: None,
                    ended_ms: exit_record::now_ms(),
                    by: exit_record::ExitSource::Wrapper,
                    service_result: None,
                })
                .expect("exit")
        );
    };
    if restart_daemon {
        f.runs.shutdown().await;
    }
    finish("earlier");
    let manager = PathBuf::from(std::env::var_os(FAKE_MANAGER).expect("owned manager"));
    // No active unit is left to correct a stale attempt on disk. Neither
    // a watcher nor a delayed RPC may settle the new schedule with its code.
    let unit = f.runs.stored(&id).await.expect("stored").run.unit;
    std::fs::write(manager.join(unit), "inactive").expect("unit inactive");
    if restart_daemon {
        f.runs = restart::daemon(&f);
        f.runs
            .initialize_runs()
            .await
            .expect("recover after restart");
        scheduler = due(&f).await;
        scheduler.drain().await;
        assert_eq!(last(&f).await.0, ScheduleOutcome::Running);
        let row = f.runs.stored(&id).await.expect("current invocation").run;
        assert_eq!(row.attempt_id.as_deref(), Some("owned"));
        assert!(row.exit.is_none());
    }
    f.runs
        .exited(exit_record::Exited {
            run_id: id.clone(),
            attempt_id: "earlier".into(),
        })
        .await
        .expect("late notification");
    let delay = std::time::Duration::from_millis(20);
    tokio::time::sleep(delay * 5).await;
    assert_eq!(last(&f).await.0, ScheduleOutcome::Running);
    assert_eq!(restart::raised(&mut alerts).await, 0);
    std::fs::write(manager.join("blind"), "").expect("no observation");
    finish("owned");
    tokio::time::sleep(delay * 5).await;
    std::fs::remove_file(manager.join("blind")).expect("no further exit event");
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while last(&f).await.0 != ScheduleOutcome::Failed {
            tokio::time::sleep(delay).await;
        }
    })
    .await
    .expect("the exit file must settle the claim without an RPC");
    let run = f.runs.stored(&id).await.expect("row").run;
    assert_eq!(run.state, RunState::Failed);
    assert_eq!(run.exit.expect("exit").attempt_id, "owned");
    for attempt in ["earlier", "owned", "owned"] {
        f.runs
            .exited(exit_record::Exited {
                run_id: id.clone(),
                attempt_id: attempt.into(),
            })
            .await
            .expect("late delivery");
    }
    scheduler.tick(false).await.expect("same minute");
    scheduler.drain().await;
    f.runs.shutdown().await;
    assert_eq!(restart::raised(&mut alerts).await, 1);
    assert_eq!(
        std::fs::read_to_string(manager.join("submissions")).expect("count"),
        "submitted\n"
    );
}
