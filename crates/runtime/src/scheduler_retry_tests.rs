use super::*;
use std::{sync::atomic::AtomicUsize, time::Duration};

// Simulate a read error in the approval change marker, with no hub event on repair.
async fn break_approvals(f: &Fixture) {
    f.db
        .write(|tx| {
            tx.execute_batch(
                "INSERT INTO projects_command_trust
                 SELECT id,path,'fixture',0,'invalid' FROM projects_projects WHERE name!='healthy';",
            )
        })
        .await
        .expect("inject invalid approval timestamp");
}

async fn repair_approvals(f: &Fixture) {
    f.db.write(|tx| tx.execute_batch("DELETE FROM projects_command_trust;"))
        .await
        .expect("repair approval reads");
}

#[tokio::test]
async fn scheduler_approval_errors_are_distinct_from_invalid_configuration() {
    let h = Harness::new(MissedPolicy::Skip).await;
    let next = h.scheduler.tick(true).await.expect("baseline");
    break_approvals(&h.f).await;
    for _ in 0..10 {
        assert!(matches!(
            h.scheduler.tick(false).await,
            Err(devbox_protocol::Fail::Internal(_))
        ));
    }
    repair_approvals(&h.f).await;
    assert_eq!(h.scheduler.tick(false).await.expect("recovered"), next);
    h.f.write("not valid toml = [");
    assert_eq!(h.scheduler.tick(false).await.expect("dormant"), None);
}

async fn add_scheduled_projects(h: &Harness, count: usize) {
    let source = h.f.project.clone();
    let mut projects = Vec::new();
    for i in 0..count {
        let name = if i == 0 {
            "healthy".to_owned()
        } else {
            format!("fixture-{i}")
        };
        let folder = h.f.root.path().join(&name);
        std::fs::create_dir(&folder).expect("owned project");
        projects.push((name, folder));
    }
    h.f.db
        .write(move |tx| {
            for (name, folder) in projects {
                tx.execute(
                    "INSERT INTO projects_projects(id,name,path,added_ms) VALUES(?1,?1,?2,0)",
                    rusqlite::params![name, folder.to_string_lossy()],
                )?;
                tx.execute(
                    "INSERT INTO runtime_definitions(owner,project_id,id,body)
                 SELECT 'project:'||?1,?1,id,body FROM runtime_definitions WHERE project_id=?2",
                    [&name, &source],
                )?;
            }
            Ok(())
        })
        .await
        .expect("add owned projects");
}

#[tokio::test]
async fn scheduler_shared_writer_lock_defers_the_batch_after_one_attempt() {
    static ATTEMPTS: AtomicUsize = AtomicUsize::new(0);
    let h = Harness::new(MissedPolicy::Skip).await;
    add_scheduled_projects(&h, 1).await;
    h.scheduler.tick(true).await.expect("two baseline cursors");
    h.f.db
        .write(|tx| {
            tx.busy_handler(Some(|_| {
                ATTEMPTS.fetch_add(1, Ordering::SeqCst);
                false
            }))
        })
        .await
        .expect("count each lock attempt instead of sleeping");
    let other =
        rusqlite::Connection::open(h.f.root.path().join("index.db")).expect("owned connection");
    other.execute_batch("BEGIN IMMEDIATE").expect("hold writer");
    h.advance(1);
    let scheduler = make_scheduler(&h.f, h.now.clone(), h.started.clone());
    let handle = scheduler.start().await.expect("start with locked database");
    let attempts = ATTEMPTS.load(Ordering::SeqCst);
    assert_eq!(h.count(), 0);
    h.now.fetch_add(1000, Ordering::SeqCst);
    other.execute_batch("ROLLBACK").expect("release writer");
    let recovered = tokio::time::timeout(Duration::from_secs(4), async {
        while h.count() < 2 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    handle.stop().await;
    assert_eq!(
        attempts, 1,
        "one busy handler invocation for the entire batch"
    );
    assert!(recovered.is_ok());
    assert_eq!(h.count(), 2);
}

#[tokio::test]
async fn scheduler_a_single_rejected_claim_does_not_defer_unrelated_projects() {
    let h = Harness::new(MissedPolicy::Skip).await;
    add_scheduled_projects(&h, 1).await;
    h.scheduler.tick(true).await.expect("two baseline cursors");
    h.f.db
        .write(|tx| {
            tx.execute_batch(
                "CREATE TEMP TRIGGER fail_claim BEFORE INSERT ON runtime_schedule_claims
         WHEN NEW.project_id='healthy' BEGIN SELECT RAISE(ABORT,'one rejected claim'); END;",
            )
        })
        .await
        .expect("reject first claim only");
    h.advance(1);
    assert!(h.scheduler.tick(false).await.is_err());
    h.scheduler.drain().await;
    assert_eq!(h.count(), 1);
    assert_eq!(h.outcome().await, Some(ScheduleOutcome::Running));
}

#[tokio::test]
async fn scheduler_approval_retry_recovers_100_projects_without_stalling_a_healthy_one() {
    let h = Harness::new(MissedPolicy::RunOnce).await;
    add_scheduled_projects(&h, 100).await;
    h.scheduler
        .tick(true)
        .await
        .expect("establish all schedules");
    h.advance(1);
    break_approvals(&h.f).await;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let clock = h.now.clone();
    let scheduler = test_scheduler(
        h.f.runs.clone(),
        Arc::new(move || clock.load(Ordering::SeqCst)),
        Arc::new(move |graph| {
            tx.send(graph.owner.project_id().expect("project").to_owned())
                .expect("record launch");
            Box::pin(async move { Ok(fake_run(&graph, RunState::Running)) })
        }),
    );
    let handle = scheduler
        .start()
        .await
        .expect("start with one healthy project");
    let first = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .expect("healthy due tick");
    assert_eq!(first.as_deref(), Some("healthy"));
    assert!(rx.try_recv().is_err());
    repair_approvals(&h.f).await;
    let started = std::time::Instant::now();
    let mut resumed = std::collections::HashSet::new();
    let result = tokio::time::timeout(Duration::from_secs(8), async {
        while resumed.len() < 100 {
            let id = rx.recv().await.expect("scheduler running");
            assert_ne!(id, "healthy");
            assert!(resumed.insert(id), "each tick runs once");
        }
    })
    .await;
    let elapsed = started.elapsed();
    handle.stop().await;
    assert!(result.is_ok(), "recovered {}/100 projects", resumed.len());
    eprintln!("recovered {}/100 projects in {elapsed:?}", resumed.len());
    assert!(rx.try_recv().is_err(), "duplicate claim");
    h.scheduler.tick(false).await.expect("recompute");
    h.scheduler.drain().await;
    assert_eq!(h.count(), 0, "claims survive recomputation");
}

#[tokio::test]
async fn scheduler_startup_recovery_does_not_consume_the_first_live_minute() {
    for (missed, first, runs) in [
        (MissedPolicy::Skip, ScheduleOutcome::SkippedMissed, 1),
        (MissedPolicy::RunOnce, ScheduleOutcome::Running, 2),
    ] {
        let h = Harness::new(missed).await;
        h.scheduler.tick(true).await.expect("baseline");
        h.now.store(BASE + 119_900, Ordering::SeqCst);
        break_approvals(&h.f).await;
        // Keep the retry asleep until the wall clock and approval read are both ready.
        let still = hold_batch_clock();
        let scheduler = make_scheduler(&h.f, h.now.clone(), h.started.clone());
        let handle = scheduler
            .start()
            .await
            .expect("start just before minute two");
        let mut changes = h.f.hub.subscribe("runtime.changed");
        h.now.store(BASE + 120_900, Ordering::SeqCst);
        repair_approvals(&h.f).await;
        tokio::time::advance(Duration::from_secs(1)).await;
        tokio::time::resume();
        drop(still);

        // A claim can be visible before authorization and the worker's result.
        let settled = tokio::time::timeout(Duration::from_secs(4), async {
            loop {
                changes.recv().await.expect("scheduler change");
                let claims = restart::claims(&h.f).await;
                if claims.len() >= 2 && claims.iter().all(|c| c.2 != ScheduleOutcome::Claimed) {
                    break;
                }
            }
        })
        .await;
        handle.stop().await;
        let owner = RunOwner::of(Some(&h.f.project)).key();
        assert_eq!(
            restart::claims(&h.f).await,
            [
                (owner.clone(), BASE + 60_000, first),
                (owner, BASE + 120_000, ScheduleOutcome::Running),
            ]
        );
        settled.expect("both minutes settled");
        assert_eq!(h.count(), runs);
    }
}

#[tokio::test]
async fn scheduler_retries_startup_project_discovery_after_read_failure() {
    let h = Harness::new(MissedPolicy::Skip).await;
    h.scheduler.tick(true).await.expect("baseline");
    h.advance(2);
    h.f.db
        .write(|tx| tx.execute_batch("UPDATE projects_projects SET added_ms='unreadable'"))
        .await
        .expect("block discovery");
    let scheduler = make_scheduler(&h.f, h.now.clone(), h.started.clone());
    let handle = scheduler.start().await.expect("start during outage");
    h.f.db
        .write(|tx| tx.execute_batch("UPDATE projects_projects SET added_ms=0"))
        .await
        .expect("restore without hub event");
    let recovered = tokio::time::timeout(Duration::from_secs(4), async {
        while h.outcome().await != Some(ScheduleOutcome::SkippedMissed) {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await;
    handle.stop().await;
    assert!(recovered.is_ok(), "startup discovery was lost");
    assert_eq!(h.count(), 0);
}

#[tokio::test]
async fn scheduler_approval_retry_keeps_the_original_startup_cutoff() {
    for (minutes, expected) in [
        (1, ScheduleOutcome::Running),
        (2, ScheduleOutcome::SkippedMissed),
    ] {
        let h = Harness::new(MissedPolicy::Skip).await;
        h.scheduler.tick(true).await.expect("baseline");
        h.advance(minutes);
        break_approvals(&h.f).await;
        let scheduler = make_scheduler(&h.f, h.now.clone(), h.started.clone());
        let handle = scheduler.start().await.expect("start during outage");
        h.now.fetch_add(1_000, Ordering::SeqCst);
        repair_approvals(&h.f).await;
        let recovered = tokio::time::timeout(Duration::from_secs(4), async {
            while h.outcome().await != Some(expected) {
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        })
        .await;
        handle.stop().await;
        assert!(
            recovered.is_ok(),
            "missing {expected:?} after approval read failure"
        );
        assert_eq!(h.count(), usize::from(minutes == 1));
    }
}

#[tokio::test]
async fn scheduler_approval_retry_rechecks_trust_after_an_event_scan_fails() {
    let h = Harness::new(MissedPolicy::Skip).await;
    let calls = Arc::new(AtomicUsize::new(0));
    let reads = calls.clone();
    let clock = h.now.clone();
    let scheduler = test_scheduler(
        h.f.runs.clone(),
        Arc::new(move || {
            reads.fetch_add(1, Ordering::SeqCst);
            clock.load(Ordering::SeqCst)
        }),
        Arc::new(|_| panic!("unapproved command")),
    );
    let mut alerts = h.f.hub.subscribe("notify.raised");
    let handle = scheduler.start().await.expect("scheduler");
    break_approvals(&h.f).await;
    h.advance(1);
    h.f.runs
        .changed(&RunOwner::of(Some(&h.f.project)), h.f.db.rev());
    tokio::time::timeout(Duration::from_secs(3), async {
        while calls.load(Ordering::SeqCst) < 6 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("event scan returned to wait");
    h.f.write("[[task]]\nid='task'\ncommand='echo changed'\n");
    repair_approvals(&h.f).await;
    let result = tokio::time::timeout(Duration::from_secs(4), alerts.recv()).await;
    handle.stop().await;
    assert!(matches!(result, Ok(Some(HubMessage::Event { .. }))));
    assert_eq!(h.outcome().await, Some(ScheduleOutcome::SkippedTrust));
}

#[tokio::test]
async fn scheduler_retries_transient_claim_failure_without_external_event() {
    retry_after_claim_failure(false).await;
}

#[tokio::test]
async fn scheduler_retry_rechecks_trust_after_transient_claim_failure() {
    retry_after_claim_failure(true).await;
}

async fn retry_after_claim_failure(untrusted: bool) {
    let h = Harness::new(MissedPolicy::Skip).await;
    if untrusted {
        h.f.write("[[task]]\nid='task'\ncommand='echo unapproved'\n");
    }
    let mut alerts = h.f.hub.subscribe("notify.raised");
    h.f.db
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER fail_claim BEFORE INSERT ON runtime_schedule_claims
         BEGIN SELECT RAISE(ABORT, 'owned transient claim failure'); END;",
            )
        })
        .await
        .expect("install owned failure");
    let calls = Arc::new(AtomicUsize::new(0));
    let clock_calls = calls.clone();
    let started = h.started.clone();
    let completed = Arc::new(tokio::sync::Notify::new());
    let notify = completed.clone();
    let scheduler = test_scheduler(
        h.f.runs.clone(),
        Arc::new(move || {
            if clock_calls.fetch_add(1, Ordering::SeqCst) < 2 {
                BASE
            } else {
                BASE + 60000
            }
        }),
        Arc::new(move |graph| {
            started
                .lock()
                .expect("fixture result")
                .push(graph.nodes.clone());
            let notify = notify.clone();
            Box::pin(async move {
                notify.notify_one();
                Ok(fake_run(&graph, RunState::Running))
            })
        }),
    );
    let handle = scheduler.start().await.expect("start scheduler");
    // Two startup scans and waits, a failed project tick and its next wait: the owned
    // failure remains installed until the event loop has finished its error path.
    tokio::time::timeout(Duration::from_secs(2), async {
        while calls.load(Ordering::SeqCst) < 6 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("failed tick returned to wait");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(calls.load(Ordering::SeqCst), 6, "errors must back off");
    assert_eq!(h.count(), 0);
    h.f.db
        .write(|tx| tx.execute_batch("DROP TRIGGER fail_claim;"))
        .await
        .expect("remove owned failure without publishing a hub event");
    let resumed = tokio::time::timeout(Duration::from_secs(3), async {
        if untrusted {
            let HubMessage::Event { payload, .. } = alerts.recv().await.expect("trust alert")
            else {
                panic!("unexpected notification resync")
            };
            let alert: Notification = serde_json::from_str(&payload).expect("notification payload");
            assert!(matches!(
                alert.reason,
                NotificationReason::ScheduleTrustRequired
            ));
        } else {
            completed.notified().await;
        }
    })
    .await;
    handle.stop().await;
    assert!(
        resumed.is_ok(),
        "scheduler must retry without an external wake"
    );
    let expected_runs = usize::from(!untrusted);
    assert_eq!(h.count(), expected_runs, "only authorized occurrences run");
    h.advance(1);
    h.scheduler
        .tick(false)
        .await
        .expect("subsequent recomputation");
    h.scheduler.drain().await;
    assert_eq!(
        h.count(),
        expected_runs,
        "recomputation must not replay the claimed tick"
    );
}

#[tokio::test]
async fn scheduler_without_schedules_stays_idle() {
    let f = Fixture::new().await;
    let calls = Arc::new(AtomicUsize::new(0));
    let clock_calls = calls.clone();
    let scheduler = test_scheduler(
        f.runs.clone(),
        Arc::new(move || {
            clock_calls.fetch_add(1, Ordering::SeqCst);
            BASE
        }),
        Arc::new(|_| panic!("no schedules can run")),
    );
    let handle = scheduler.start().await.expect("start empty scheduler");
    tokio::time::sleep(Duration::from_millis(1100)).await;
    handle.stop().await;
    assert_eq!(calls.load(Ordering::SeqCst), 4, "empty scans do not retry");
}

// These tests exercise the size bound independently of the flush timer.
// Keep the paused clock from jumping to the deadline during a database read.
fn hold_batch_clock() -> std::sync::mpsc::Sender<()> {
    let (still, held) = std::sync::mpsc::channel();
    tokio::task::spawn_blocking(move || held.recv());
    tokio::time::pause();
    still
}

#[tokio::test]
async fn recovery_shares_durable_commits_and_retries_only_the_rejected_claim() {
    let _still = hold_batch_clock();
    let h = Harness::new(MissedPolicy::RunOnce).await;
    add_scheduled_projects(&h, 39).await;
    h.scheduler.tick(true).await.expect("baseline");
    h.f.db.write(|tx| tx.execute_batch(
        "CREATE TABLE claim_writes(rev INTEGER, level INTEGER);
         CREATE TRIGGER observe_claim AFTER INSERT ON runtime_schedule_claims BEGIN
            INSERT INTO claim_writes SELECT value,synchronous FROM core_meta, pragma_synchronous WHERE key='rev';
         END;
         CREATE TRIGGER reject_one BEFORE INSERT ON runtime_schedule_claims
         WHEN NEW.project_id='fixture-8' BEGIN SELECT RAISE(ABORT,'reject one'); END;"
    )).await.expect("observe claim commits");
    h.advance(2);
    assert!(h.scheduler.tick(true).await.is_err());
    h.scheduler.drain().await;
    assert_eq!(h.count(), 39);
    let (writes, level): (usize, i64) =
        h.f.db
            .write(|tx| {
                tx.execute_batch("DROP TRIGGER reject_one")?;
                tx.query_row(
                    "SELECT count(DISTINCT rev),min(level) FROM claim_writes",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
            })
            .await
            .expect("release rejection")
            .0;
    assert_eq!(level, 2, "every claim uses FULL");
    h.scheduler.tick(true).await.expect("retry after restart");
    h.scheduler.drain().await;
    assert_eq!(h.count(), 40, "the rejected cursor alone must still be due");
    assert!(writes <= 2, "40 occurrences took {writes} durable commits");
}

#[tokio::test]
async fn recovery_after_an_interrupted_batch_does_not_repeat_committed_claims() {
    let _still = hold_batch_clock();
    let h = Harness::new(MissedPolicy::RunOnce).await;
    add_scheduled_projects(&h, 34).await;
    h.scheduler.tick(true).await.expect("baseline");
    h.f.db
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER interrupt_second_batch BEFORE INSERT ON runtime_schedule_claims
         WHEN (SELECT count(*) FROM runtime_schedule_claims)=33
         BEGIN SELECT RAISE(ROLLBACK,'interrupted transaction'); END;",
            )
        })
        .await
        .expect("interrupt a batch in progress");
    h.advance(2);
    assert!(h.scheduler.tick(true).await.is_err());
    h.scheduler.drain().await;
    assert_eq!(h.count(), 32, "no launch from an uncommitted batch");
    assert_eq!(restart::claims(&h.f).await.len(), 32);

    h.f.db
        .write(|tx| tx.execute_batch("DROP TRIGGER interrupt_second_batch"))
        .await
        .expect("resume writes");
    let resumed = make_scheduler(&h.f, h.now.clone(), h.started.clone());
    resumed
        .tick(true)
        .await
        .expect("recover the unfinished batch");
    resumed.drain().await;
    assert_eq!(restart::claims(&h.f).await.len(), 35);
    assert_eq!(h.count(), 35);
}

#[tokio::test]
async fn look_a_partial_recovery_batch_starts_while_the_next_project_is_blocked() {
    let mut h = Harness::new(MissedPolicy::RunOnce).await;
    add_scheduled_projects(&h, 1).await;
    h.scheduler.tick(true).await.expect("baseline");
    let projects =
        h.f.projects
            .list(devbox_projects::ListProjects {})
            .await
            .expect("order")
            .items;
    let gate = Arc::new([tokio::sync::Notify::new(), tokio::sync::Notify::new()]);
    h.scheduler.project_gate = Some((projects[1].id.clone(), gate.clone()));
    h.advance(2);
    let (result, started) = tokio::join!(h.scheduler.tick(true), async {
        gate[0].notified().await;
        let first = tokio::time::timeout(Duration::from_secs(3), async {
            while h.count() == 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            h.count()
        })
        .await;
        gate[1].notify_one();
        first
    });
    result.expect("recovery");
    h.scheduler.drain().await;
    assert_eq!(
        started.expect("first project starts before the second is read"),
        1
    );
    assert_eq!(h.count(), 2);
}
