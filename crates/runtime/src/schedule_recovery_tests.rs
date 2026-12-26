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
    retry_unknown(false).await;
}

#[tokio::test]
async fn a_queued_unknown_claim_keeps_the_later_exit() {
    if in_a_fake_manager(
        module_path!(),
        "a_queued_unknown_claim_keeps_the_later_exit",
    ) {
        retry_unknown(true).await;
    }
}

async fn retry_unknown(ended: bool) {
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
    if ended {
        f.db.write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER reject_exit BEFORE UPDATE ON runtime_runs
             BEGIN SELECT RAISE(ABORT,'run unavailable'); END;",
            )
        })
        .await
        .expect("reject exit");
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
        assert!(
            f.runs
                .exited(exit_record::Exited {
                    run_id: id.clone(),
                    attempt_id: "owned".into()
                })
                .await
                .is_err()
        );
    }
    f.db.write(|tx| {
        tx.execute_batch("DROP TRIGGER reject_unknown; DROP TRIGGER IF EXISTS reject_exit")
    })
    .await
    .expect("restore");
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
