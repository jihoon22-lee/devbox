use super::*;

async fn reject_results(f: &Fixture) {
    f.db.write(|tx| {
        tx.execute_batch(
            r#"CREATE TRIGGER reject_result BEFORE UPDATE OF result ON runtime_schedule_claims
           WHEN NEW.result IN ('"succeeded"','"failed"')
           BEGIN SELECT RAISE(ABORT,'result unavailable'); END;"#,
        )
    })
    .await
    .expect("reject results");
}

async fn restore_writes(f: &Fixture) {
    f.db.write(|tx| tx.execute_batch("DROP TRIGGER reject_result"))
        .await
        .expect("restore writes");
}

async fn startup_fixture(killed: Killed) -> Fixture {
    let mut f = both_owners(AT_NOON, MissedPolicy::Skip).await;
    killed_at_noon(&f, &Arc::new(AtomicI64::new(BASE)), killed).await;
    // Keep the old schedules out of reach of the real clock.
    f.db.write(|tx| {
        tx.execute(
            "UPDATE runtime_schedule_state SET cursor_ms=4102444800000",
            [],
        )
    })
    .await
    .expect("future cursor");
    f.define("other", "true", SaveTo::ThisPc).await;
    save(&f, "other", &folder(&f, "other"), &[]).await;
    for owner in [RunOwner::Personal, RunOwner::of(Some(&f.project))] {
        define(
            &f,
            owner,
            RunDef::Schedule(ScheduleDef {
                id: "annual".into(),
                task: "other".into(),
                cron: "0 0 1 1 *".into(),
                tz: Some("UTC".into()),
                missed: MissedPolicy::RunOnce,
            }),
        )
        .await;
    }
    confirm(&f, "annual", 4102444800000).await;
    f.runs = daemon(&f);
    f
}

#[tokio::test]
async fn startup_write_failure_keeps_both_schedulers_running() {
    if !in_a_fake_manager(
        module_path!(),
        "startup_write_failure_keeps_both_schedulers_running",
    ) {
        return;
    }
    let f = startup_fixture(Killed::AfterTheExit).await;
    reject_results(&f).await;
    f.runs
        .initialize()
        .await
        .expect("start with pending writes");
    assert_eq!(
        claims(&f).await,
        for_both(&f, NOON, ScheduleOutcome::Running)
    );
    restore_writes(&f).await;
    serve_unrelated_deadlines(&f, "task", RunState::Exited).await;
    let saved: Vec<_> = claims(&f)
        .await
        .into_iter()
        .filter(|c| c.1 == NOON)
        .collect();
    assert_eq!(saved, for_both(&f, NOON, ScheduleOutcome::Succeeded));
}

async fn serve_unrelated_deadlines(f: &Fixture, prior: &str, state: RunState) {
    f.db.write(|tx| {
        tx.execute(
            "UPDATE runtime_schedule_state SET cursor_ms=0 WHERE id='annual'",
            [],
        )
    })
    .await
    .expect("make the other deadlines due");
    for owner in [RunOwner::Personal, RunOwner::of(Some(&f.project))] {
        f.runs.changed(&owner, f.db.rev());
    }
    until("saved exits and unrelated starts", async || {
        tokio::time::sleep(Duration::from_millis(50)).await;
        states(f, prior).await == [state; 2] && states(f, "other").await == [RunState::Running; 2]
    })
    .await;
    f.runs.shutdown().await;
    let manager = std::env::var_os(FAKE_MANAGER).expect("manager");
    assert_eq!(
        std::fs::read_to_string(Path::new(&manager).join("submissions"))
            .expect("starts")
            .lines()
            .count(),
        2
    );
}

async fn failed_earlier_step(stop: bool) {
    let f = startup_fixture(Killed::AnEarlierStep).await;
    f.db.write(|tx| {
        tx.execute_batch(
            "CREATE TRIGGER reject_result BEFORE UPDATE ON runtime_runs
         BEGIN SELECT RAISE(ABORT,'run unavailable'); END;",
        )
    })
    .await
    .expect("reject run updates");
    let init = f.runs.initialize();
    tokio::pin!(init);
    let manager = std::env::var_os(FAKE_MANAGER).expect("manager");
    let calls = Path::new(&manager).join("calls");
    tokio::select! {
        result = &mut init => panic!("startup ended during the outage: {result:?}"),
        _ = until("retry observation", async || {
            tokio::time::sleep(Duration::from_millis(25)).await;
            std::fs::read_to_string(&calls).unwrap_or_default().lines().filter(|line| *line == "show").count() >= 2
        }) => {}
    }
    assert!(f.runs.scheduler.lock().await.is_none());
    assert!(!Path::new(&manager).join("submissions").exists());
    if stop {
        f.runs.begin_shutdown();
        tokio::time::timeout(Duration::from_secs(1), init)
            .await
            .expect("cancel startup")
            .expect("shutdown");
        assert!(f.runs.scheduler.lock().await.is_none());
        f.runs.shutdown().await;
        return;
    }
    restore_writes(&f).await;
    tokio::time::timeout(Duration::from_secs(10), init)
        .await
        .expect("resume startup")
        .expect("initialized");
    assert_eq!(
        claims(&f).await,
        for_both(&f, NOON, ScheduleOutcome::Unknown)
    );
    serve_unrelated_deadlines(&f, "earlier", RunState::Failed).await;
}

#[tokio::test]
async fn startup_run_write_failure_retries_without_resubmission() {
    if in_a_fake_manager(
        module_path!(),
        "startup_run_write_failure_retries_without_resubmission",
    ) {
        failed_earlier_step(false).await;
    }
}

#[tokio::test]
async fn startup_run_write_failure_stops_on_shutdown() {
    if in_a_fake_manager(
        module_path!(),
        "startup_run_write_failure_stops_on_shutdown",
    ) {
        failed_earlier_step(true).await;
    }
}

#[tokio::test]
async fn startup_write_failure_retries_only_the_captured_orphans() {
    let f = fixture().await;
    f.db.write(|tx| {
        tx.execute_batch(
            r#"
        INSERT INTO runtime_schedule_claims(owner,schedule_id,task,at_ms,result)
            VALUES('personal','daily','task',1,'"claimed"');
        CREATE TRIGGER reject_result BEFORE UPDATE OF result ON runtime_schedule_claims
            BEGIN SELECT RAISE(ABORT,'unavailable'); END;"#,
        )
    })
    .await
    .expect("orphan");
    f.runs.initialize().await.expect("initialize");
    assert_eq!(outcomes(&f).await, [ScheduleOutcome::Claimed]);
    f.db.write(|tx| {
        tx.execute_batch(
            r#"
        INSERT INTO runtime_schedule_claims(owner,schedule_id,task,at_ms,result)
            VALUES('personal','daily','task',2,'"claimed"');"#,
        )
    })
    .await
    .expect("new work");
    restore_writes(&f).await;
    until("orphan settled", async || {
        tokio::time::sleep(Duration::from_millis(50)).await;
        outcomes(&f).await == [ScheduleOutcome::Unknown, ScheduleOutcome::Claimed]
    })
    .await;
    f.runs.shutdown().await;
}

#[tokio::test]
async fn a_worker_retries_only_the_result_of_a_claim() {
    let f = both_owners(AT_NOON, MissedPolicy::RunOnce).await;
    let now = Arc::new(AtomicI64::new(BASE));
    let clock = now.clone();
    let starts = Arc::<AtomicUsize>::default();
    let count = starts.clone();
    let scheduler = test_scheduler(
        f.runs.clone(),
        Arc::new(move || clock.load(Ordering::SeqCst)),
        Arc::new(move |graph| {
            count.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move { Ok(fake_run(&graph, RunState::Failed)) })
        }),
    );
    let mut alerts = f.hub.subscribe("notify.raised");
    scheduler.tick(true).await.expect("baseline");
    reject_results(&f).await;
    now.store(NOON, Ordering::SeqCst);
    scheduler.tick(false).await.expect("due");
    scheduler.drain().await;
    assert_eq!(
        claims(&f).await,
        for_both(&f, NOON, ScheduleOutcome::Claimed)
    );
    assert_eq!(raised(&mut alerts).await, 0);
    restore_writes(&f).await;
    for _ in 0..2 {
        scheduler.tick(false).await.expect("same time");
        scheduler.drain().await;
    }
    assert_eq!(
        claims(&f).await,
        for_both(&f, NOON, ScheduleOutcome::Failed)
    );
    assert_eq!(starts.load(Ordering::SeqCst), 2);
    assert_eq!(raised(&mut alerts).await, 2);
}

#[tokio::test]
async fn a_failed_exit_write_is_retried_without_restarting_the_command() {
    if !in_a_fake_manager(
        module_path!(),
        "a_failed_exit_write_is_retried_without_restarting_the_command",
    ) {
        return;
    }
    let f = both_owners(AT_NOON, MissedPolicy::RunOnce).await;
    let now = Arc::new(AtomicI64::new(BASE));
    killed_at_noon(&f, &now, Killed::AfterTheExit).await;
    reject_results(&f).await;
    for run in rows(&f).await {
        assert!(
            f.runs
                .exited(Exited {
                    run_id: run.id,
                    attempt_id: "attempt".into()
                })
                .await
                .is_err()
        );
    }
    assert_eq!(
        claims(&f).await,
        for_both(&f, NOON, ScheduleOutcome::Running)
    );
    restore_writes(&f).await;
    let starts = Arc::new(Mutex::new(Vec::new()));
    let scheduler = make_scheduler(&f, now, starts.clone());
    scheduler.tick(false).await.expect("next check");
    scheduler.drain().await;
    assert_eq!(
        claims(&f).await,
        for_both(&f, NOON, ScheduleOutcome::Succeeded)
    );
    assert!(rows(&f).await.iter().all(|r| r.state == RunState::Exited));
    assert!(starts.lock().expect("starts").is_empty());
}

#[tokio::test]
async fn an_exit_before_start_by_the_wall_clock_still_succeeds() {
    if !in_a_fake_manager(
        module_path!(),
        "an_exit_before_start_by_the_wall_clock_still_succeeds",
    ) {
        return;
    }
    let f = both_owners(AT_NOON, MissedPolicy::Skip).await;
    killed_at_noon(&f, &Arc::new(AtomicI64::new(BASE)), Killed::WithThePc).await;
    let mut alerts = f.hub.subscribe("notify.raised");
    let early = BASE as u64 - 60_000;
    for run in rows(&f).await {
        let store = record(&f.runs, &run.id);
        assert!(
            store
                .finish(&ExitRecord {
                    ended_ms: early,
                    ..ended(0)
                })
                .expect("exit")
        );
        f.runs
            .exited(Exited {
                run_id: run.id,
                attempt_id: "attempt".into(),
            })
            .await
            .expect("observed");
    }
    assert_eq!(
        claims(&f).await,
        for_both(&f, NOON, ScheduleOutcome::Succeeded)
    );
    for run in rows(&f).await {
        assert_eq!(run.state, RunState::Exited);
        assert_eq!(run.ended_ms, Some(early));
    }
    assert_eq!(raised(&mut alerts).await, 0);
}

#[tokio::test]
async fn a_project_unreadable_at_a_live_deadline_recovers_by_policy() {
    for (policy, count, outcome) in [
        (MissedPolicy::Skip, 0, ScheduleOutcome::SkippedMissed),
        (MissedPolicy::RunOnce, 1, ScheduleOutcome::Running),
    ] {
        let h = Harness::new(policy).await;
        h.scheduler.tick(true).await.expect("baseline");
        h.f.write("invalid = [");
        h.advance(1);
        h.scheduler
            .tick(false)
            .await
            .expect("unreadable at the deadline");
        h.advance(3);
        h.f.write("");
        h.now.fetch_add(1000, Ordering::SeqCst);
        for _ in 0..2 {
            h.scheduler.tick(false).await.expect("restored");
            h.scheduler.drain().await;
        }
        assert_eq!(h.count(), count);
        assert_eq!(outcomes(&h.f).await, [outcome]);
        h.advance(4);
        h.scheduler.tick(false).await.expect("next deadline");
        h.scheduler.drain().await;
        assert_eq!(h.count(), count + 1);
    }
}

#[tokio::test]
async fn rotating_either_owners_log_keeps_the_live_run() {
    use crate::logfile::{Stream, Writer, read_range};
    let f = both_owners(AT_NOON, MissedPolicy::Skip).await;
    killed_at_noon(&f, &Arc::new(AtomicI64::new(BASE)), Killed::WithThePc).await;
    for owner in [RunOwner::Personal, RunOwner::of(Some(&f.project))] {
        let run = f
            .runs
            .runs(RunsQuery {
                owner: Some(owner),
                limit: 1,
                ..Default::default()
            })
            .await
            .expect("owner history")
            .items
            .remove(0);
        let path = f.runs.log_path(&run.id).await.expect("recorded log");
        let mut writer = Writer::with_limit(&path, 512).expect("writer");
        for n in 0..24 {
            writer
                .write_line(Stream::Out, format!("record-{n}").as_bytes())
                .expect("write");
        }
        let (lines, bytes) = read_range(&path, 0, 256).expect("log");
        assert!(bytes <= 512);
        assert!(lines[0].contains("회전"));
        assert!(lines.last().expect("latest").ends_with("record-23"));
        assert!(
            f.runs
                .stored(&run.id)
                .await
                .expect("live row")
                .run
                .state
                .is_live()
        );
    }
}

#[tokio::test]
async fn a_failed_result_is_retried_even_without_a_new_deadline_or_event() {
    let h = Harness::new(MissedPolicy::Skip).await;
    define_schedule(&h.f, AT_NOON, MissedPolicy::Skip).await;
    let scheduler = make_scheduler(&h.f, h.now.clone(), h.started.clone());
    let handle = scheduler.start().await.expect("scheduler");
    // The claim already exists. Only its failed write can wake this quiet scheduler.
    let claim = crate::schedule_model::ScheduleClaim {
        project_id: Some(h.f.project.clone()),
        schedule_id: "daily".into(),
        task: "task".into(),
        at: BASE - MINUTE,
    };
    let project = h.f.project.clone();
    h.f.db.write(move |tx| tx.execute(
        r#"INSERT INTO runtime_schedule_claims(owner, project_id, schedule_id, task, at_ms, result)
           VALUES('project:' || ?1, ?1, 'daily', 'task', ?2, '"claimed"')"#, (project, BASE - MINUTE)
    )).await.expect("existing claim");
    reject_results(&h.f).await;
    assert!(
        h.f.runs
            .finish_schedule(claim, ScheduleOutcome::Succeeded, Some("done".into()))
            .await
            .is_err()
    );
    restore_writes(&h.f).await;
    until("successful write", async || {
        tokio::time::sleep(Duration::from_millis(50)).await;
        h.outcome().await == Some(ScheduleOutcome::Succeeded)
    })
    .await;
    handle.stop().await;
    assert_eq!(h.count(), 0);
}

#[tokio::test]
async fn a_replacement_without_its_own_attempt_cannot_reuse_an_exit() {
    if !in_a_fake_manager(
        module_path!(),
        "a_replacement_without_its_own_attempt_cannot_reuse_an_exit",
    ) {
        return;
    }
    let f = both_owners(AT_NOON, MissedPolicy::Skip).await;
    killed_at_noon(&f, &Arc::new(AtomicI64::new(BASE)), Killed::AfterTheExit).await;
    for run in rows(&f).await {
        let mut replacement = f.runs.stored(&run.id).await.expect("previous");
        replacement.schedule = None;
        replacement.run.kind = RunKind::Task;
        // Even a future timestamp on the previous attempt cannot make it current.
        f.runs
            .save_starting_run(&replacement)
            .await
            .expect("replacement");
        let observed = f.runs.reconcile_one(&run.id).await.expect("state");
        assert_eq!(observed.state, RunState::Failed);
        assert!(observed.exit.is_none());
    }
}

#[tokio::test]
async fn a_delayed_exit_write_leaves_a_manual_restart_alone() {
    if !in_a_fake_manager(
        module_path!(),
        "a_delayed_exit_write_leaves_a_manual_restart_alone",
    ) {
        return;
    }
    let f = both_owners(AT_NOON, MissedPolicy::RunOnce).await;
    let now = Arc::new(AtomicI64::new(BASE));
    killed_at_noon(&f, &now, Killed::AfterTheExit).await;
    reject_results(&f).await;
    for run in rows(&f).await {
        assert!(f.runs.reconcile_one(&run.id).await.is_err());
        let mut replacement = f.runs.stored(&run.id).await.expect("original");
        replacement.schedule = None;
        replacement.run.kind = RunKind::Task;
        f.runs
            .save_starting_run(&replacement)
            .await
            .expect("manual restart");
    }
    restore_writes(&f).await;
    let scheduler = make_scheduler(&f, now, Arc::default());
    scheduler.tick(false).await.expect("retry");
    scheduler.drain().await;
    assert_eq!(
        claims(&f).await,
        for_both(&f, NOON, ScheduleOutcome::Unknown)
    );
    for run in rows(&f).await {
        assert_eq!(run.kind, RunKind::Task);
        assert_eq!(run.state, RunState::Starting);
    }
}

// The fake manager publishes InvocationID=owned but never starts the wrapper.
// Lose its unit before begin() can replace the earlier attempt on disk.
async fn interrupted_restarts() -> Fixture {
    let mut f = both_owners(AT_NOON, MissedPolicy::RunOnce).await;
    killed_at_noon(&f, &Arc::new(AtomicI64::new(BASE)), Killed::WithThePc).await;
    let manager = std::env::var_os(FAKE_MANAGER).expect("manager");
    for run in rows(&f).await {
        let store = record(&f.runs, &run.id);
        // Cover both an old exit file and an old attempt without a result.
        if run.project_id.is_some() {
            assert!(store.finish(&ended(0)).expect("old exit"));
        }
        let rerun = f
            .runs
            .restart(RunId { run_id: run.id })
            .await
            .expect("rerun");
        assert_eq!(rerun.state, RunState::Running);
        assert_eq!(rerun.attempt_id.as_deref(), Some("owned"));
        assert_eq!(
            store.current_attempt().expect("disk").as_deref(),
            Some("attempt")
        );
        std::fs::remove_file(Path::new(&manager).join(rerun.unit)).expect("unit gone");
    }
    f.runs.shutdown().await;
    f.runs = daemon(&f);
    f
}

#[tokio::test]
async fn restart_handoff_loses_the_unit_before_the_wrapper_begins() {
    if !in_a_fake_manager(
        module_path!(),
        "restart_handoff_loses_the_unit_before_the_wrapper_begins",
    ) {
        return;
    }
    let f = interrupted_restarts().await;
    let mut alerts = f.hub.subscribe("notify.raised");
    f.runs.initialize_runs().await.expect("recover");
    for run in rows(&f).await {
        assert_eq!(run.state, RunState::Failed);
        assert_eq!(run.attempt_id.as_deref(), Some("owned"));
        assert!(run.exit.is_none());
        assert!(run.ended_ms.is_some());
        f.runs
            .exited(Exited {
                run_id: run.id.clone(),
                attempt_id: "attempt".into(),
            })
            .await
            .expect("late previous report");
        assert_eq!(f.runs.stored(&run.id).await.expect("unchanged").run, run);
    }
    let started = Arc::new(Mutex::new(vec![]));
    let scheduler = make_scheduler(&f, Arc::new(AtomicI64::new(NOON)), started.clone());
    scheduler.tick(true).await.expect("same deadline");
    scheduler.drain().await;
    assert!(started.lock().expect("starts").is_empty());
    let manager = std::env::var_os(FAKE_MANAGER).expect("manager");
    assert_eq!(
        std::fs::read_to_string(Path::new(&manager).join("submissions")).expect("starts"),
        "submitted\nsubmitted\n"
    );
    assert_eq!(
        claims(&f).await,
        for_both(&f, NOON, ScheduleOutcome::Unknown)
    );
    assert_eq!(raised(&mut alerts).await, 0);
    f.runs.shutdown().await;
}

#[tokio::test]
async fn restart_handoff_ignores_a_third_invocation() {
    if !in_a_fake_manager(module_path!(), "restart_handoff_ignores_a_third_invocation") {
        return;
    }
    let f = interrupted_restarts().await;
    for run in rows(&f).await {
        let store = record(&f.runs, &run.id);
        store.begin("unrelated").expect("different attempt");
        assert!(
            store
                .finish(&ExitRecord {
                    attempt_id: "unrelated".into(),
                    ..ended(1)
                })
                .expect("different exit")
        );
    }
    f.runs.initialize_runs().await.expect("recover");
    for run in rows(&f).await {
        assert_eq!(run.state, RunState::Running);
        assert_eq!(run.attempt_id.as_deref(), Some("owned"));
        assert!(run.exit.is_none());
    }
    f.runs.shutdown().await;
}
