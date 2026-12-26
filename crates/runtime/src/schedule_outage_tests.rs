use super::*;

const POLICIES: [(MissedPolicy, usize, ScheduleOutcome); 2] = [
    (MissedPolicy::Skip, 0, ScheduleOutcome::SkippedMissed),
    (MissedPolicy::RunOnce, 1, ScheduleOutcome::Running),
];

#[tokio::test]
async fn a_rollback_before_repair_keeps_the_furthest_missed_deadline() {
    for (policy, starts, outcome) in POLICIES {
        let h = Harness::new(policy).await;
        h.scheduler.tick(true).await.expect("baseline");
        h.f.write("invalid = [");
        h.advance(3);
        h.now.fetch_add(1000, Ordering::SeqCst);
        h.scheduler.tick(false).await.expect("broken");
        h.advance(0);
        h.scheduler.tick(false).await.expect("still broken");
        h.f.write("");
        for minute in 0..=3 {
            h.advance(minute);
            h.scheduler.tick(false).await.expect("restored");
            h.scheduler.drain().await;
        }
        assert_eq!(h.count(), starts);
        assert_eq!(outcomes(&h.f).await, [outcome]);
    }
}

#[tokio::test]
async fn a_failed_recovery_insert_keeps_the_cutoff_on_explicit_checks() {
    for (policy, starts, outcome) in POLICIES {
        let h = Harness::new(policy).await;
        h.scheduler.tick(true).await.expect("baseline");
        h.advance(1);
        h.f.write("invalid = [");
        h.scheduler.tick(false).await.expect("broken");
        h.f.write("");
        h.now.fetch_add(1000, Ordering::SeqCst);
        h.f.db
            .write(|tx| {
                tx.execute_batch(
                    "CREATE TRIGGER rejected BEFORE INSERT ON runtime_schedule_claims
             BEGIN SELECT RAISE(ABORT,'not written'); END;",
                )
            })
            .await
            .expect("reject recovery");
        assert!(h.scheduler.tick(false).await.is_err());
        h.f.db
            .write(|tx| tx.execute_batch("DROP TRIGGER rejected"))
            .await
            .expect("repair");
        for _ in 0..2 {
            h.scheduler.tick(false).await.expect("retry");
            h.scheduler.drain().await;
        }
        assert_eq!(h.count(), starts);
        assert_eq!(outcomes(&h.f).await, [outcome]);
    }
}

#[tokio::test]
async fn restored_bytes_need_no_watcher_event_for_recovery_or_the_next_deadline() {
    for (policy, starts, outcome) in POLICIES {
        let h = Harness::new(policy).await;
        define_schedule(&h.f, "* * * * * *", policy).await;
        h.f.write("");
        h.scheduler.tick(true).await.expect("baseline");
        h.f.write("invalid = [");
        h.now.store(BASE + 1100, Ordering::SeqCst);
        let scheduler = make_scheduler(&h.f, h.now.clone(), h.started.clone());
        let handle = scheduler.start().await.expect("broken project");
        h.f.write("");
        until("recovery without change event", async || {
            tokio::time::sleep(Duration::from_millis(25)).await;
            outcomes(&h.f).await == [outcome]
        })
        .await;
        assert_eq!(h.count(), starts);
        h.now.store(BASE + 2000, Ordering::SeqCst);
        until("next live deadline", async || {
            tokio::time::sleep(Duration::from_millis(25)).await;
            outcomes(&h.f).await == [outcome, ScheduleOutcome::Running]
        })
        .await;
        handle.stop().await;
        assert_eq!(h.count(), starts + 1);
    }
}

#[tokio::test]
async fn an_observed_submission_survives_a_failed_running_write() {
    if !in_a_fake_manager(
        module_path!(),
        "an_observed_submission_survives_a_failed_running_write",
    ) {
        return;
    }
    let manager = std::path::PathBuf::from(std::env::var_os(FAKE_MANAGER).expect("manager"));
    for (index, (code, outcome)) in [
        (0, ScheduleOutcome::Succeeded),
        (1, ScheduleOutcome::Failed),
    ]
    .into_iter()
    .enumerate()
    {
        let f = fixture().await;
        save(&f, "task", &folder(&f, "work"), &[]).await;
        queue::scheduled(&f, "daily", "task").await;
        f.db.write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER fail_running BEFORE UPDATE ON runtime_runs
             WHEN json_extract(NEW.body,'$.run.state')='running'
             BEGIN SELECT RAISE(ABORT,'running unavailable'); END;",
            )
        })
        .await
        .expect("reject running");
        let mut alerts = f.hub.subscribe("notify.raised");
        let scheduler = test_scheduler(
            f.runs.clone(),
            Arc::new(|| BASE + 1000),
            start_runner(f.runs.clone()),
        );
        scheduler.tick(false).await.expect("due");
        scheduler.drain().await;
        let run = rows(&f).await.remove(0);
        assert_eq!(run.state, RunState::Starting);
        assert_eq!(outcomes(&f).await, [ScheduleOutcome::Running]);
        let store = record(&f.runs, &run.id);
        store.begin("owned").expect("attempt");
        store
            .finish(&ExitRecord {
                attempt_id: "owned".into(),
                ..ended(code)
            })
            .expect("exit");
        f.runs
            .exited(Exited {
                run_id: run.id,
                attempt_id: "owned".into(),
            })
            .await
            .expect("exit");
        scheduler.tick(false).await.expect("same time");
        scheduler.drain().await;
        assert_eq!(outcomes(&f).await, [outcome]);
        assert_eq!(raised(&mut alerts).await, usize::from(code != 0));
        assert_eq!(
            std::fs::read_to_string(manager.join("submissions"))
                .expect("starts")
                .lines()
                .count(),
            index + 1
        );
    }
}

#[tokio::test]
async fn a_retried_rejection_cannot_replace_a_newer_notice() {
    let h = Harness::new(MissedPolicy::Skip).await;
    h.scheduler.tick(true).await.expect("baseline");
    let claim = |at| crate::schedule_model::ScheduleClaim {
        project_id: Some(h.f.project.clone()),
        schedule_id: "daily".into(),
        task: "task".into(),
        at,
    };
    let project = h.f.project.clone();
    h.f.db.write(move |tx| {
        for at in [1, 2, 3] {
            tx.execute(r#"INSERT INTO runtime_schedule_claims(owner,project_id,schedule_id,at_ms,task,result)
                VALUES('project:'||?1,?1,'daily',?2,'task','"claimed"')"#, (&project, at))?;
        }
        tx.execute_batch("UPDATE runtime_schedule_state SET approval_stamp='A';
            CREATE TRIGGER blocked BEFORE UPDATE ON runtime_schedule_claims
            BEGIN SELECT RAISE(ABORT,'unavailable'); END;")
    }).await.expect("claims");
    let mut alerts = h.f.hub.subscribe("notify.raised");
    assert!(
        h.f.runs
            .skip_unapproved_schedule(claim(1), "A".into())
            .await
            .is_err()
    );
    h.f.db
        .write(|tx| {
            tx.execute_batch(
                "DROP TRIGGER blocked; UPDATE runtime_schedule_state SET approval_stamp='B'",
            )
        })
        .await
        .expect("changed approval");
    h.f.runs
        .skip_unapproved_schedule(claim(2), "B".into())
        .await
        .expect("new rejection");
    let notice = notification(&mut alerts).await;
    assert!(notice.id.ends_with("-daily-2"));
    h.f.runs.retry_schedule_results().await;
    h.f.runs
        .skip_unapproved_schedule(claim(3), "B".into())
        .await
        .expect("same rejection");
    assert_eq!(outcomes(&h.f).await, [ScheduleOutcome::SkippedTrust; 3]);
    let marker: i64 =
        h.f.db
            .read(|tx| {
                tx.query_row(
                    "SELECT trust_notice_at_ms FROM runtime_schedule_state",
                    [],
                    |r| r.get(0),
                )
            })
            .await
            .expect("marker");
    assert_eq!(marker, 2);
    assert_eq!(raised(&mut alerts).await, 0);
}

#[tokio::test]
async fn a_failed_read_exactly_at_the_deadline_stays_missed_after_rollback() {
    for (policy, starts, outcome) in POLICIES {
        let h = Harness::new(policy).await;
        h.scheduler.tick(true).await.expect("baseline");
        h.f.write("invalid = [");
        h.advance(1);
        h.scheduler.tick(false).await.expect("broken on the minute");
        h.f.write("");
        h.advance(0);
        h.scheduler.tick(false).await.expect("clock rolled back");
        h.advance(1);
        h.scheduler.tick(false).await.expect("same minute again");
        h.scheduler.drain().await;
        assert_eq!(h.count(), starts);
        assert_eq!(outcomes(&h.f).await, [outcome]);
    }
}
