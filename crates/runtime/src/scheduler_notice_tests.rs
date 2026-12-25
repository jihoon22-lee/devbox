use super::*;

const TASKS: &str =
    "[[task]]\nid='task'\ncommand='echo hidden'\n[[task]]\nid='other'\ncommand='echo hidden'\n";

#[tokio::test]
async fn scheduler_retargeted_schedule_starts_a_new_trust_notice() {
    let h = Harness::new(MissedPolicy::RunOnce).await;
    h.f.write(TASKS);
    let mut alerts = h.f.hub.subscribe("notify.raised");
    h.scheduler.tick(true).await.expect("baseline");
    h.advance(1);
    h.scheduler.tick(false).await.expect("first skip");
    let first = notification(&mut alerts).await;
    h.f.runs
        .define(DefineRun {
            expected: None,
            owner: None,
            expect: None,
            project_id: Some(h.f.project.clone()),
            save_to: SaveTo::ThisPc,
            def: RunDef::Schedule(ScheduleDef {
                id: "daily".into(),
                task: "other".into(),
                cron: "* * * * *".into(),
                tz: Some("UTC".into()),
                missed: MissedPolicy::RunOnce,
            }),
        })
        .await
        .expect("change target");
    assert!(
        pending(&h.f.runs).await.is_empty(),
        "the old target is already stale"
    );
    h.scheduler.tick(false).await.expect("new baseline");
    assert!(pending(&h.f.runs).await.is_empty());
    h.advance(2);
    h.scheduler.tick(false).await.expect("new skip");
    let next = notification(&mut alerts).await;
    assert_eq!(next.task.as_deref(), Some("other"));
    assert_ne!(first.id, next.id);
    assert_eq!(pending(&h.f.runs).await[0].id, next.id);
    h.f.runs
        .undefine(UndefineRun {
            owner: None,
            project_id: Some(h.f.project.clone()),
            id: "daily".into(),
            expected: None,
        })
        .await
        .expect("delete schedule");
    assert!(pending(&h.f.runs).await.is_empty());
    assert_eq!(h.count(), 0);
}

async fn pending(runs: &RuntimeService) -> Vec<Notification> {
    runs.pending_schedule_notices()
        .await
        .expect("pending")
        .items
}

#[tokio::test]
async fn scheduler_pending_notices_recover_once_across_skips_and_restart_without_writes() {
    let h = Harness::new(MissedPolicy::RunOnce).await;
    h.f.write(TASKS);
    h.scheduler.tick(true).await.expect("baseline");
    assert!(pending(&h.f.runs).await.is_empty());
    h.advance(1);
    h.scheduler.tick(false).await.expect("unobserved skip");
    let mut alerts = h.f.hub.subscribe("notify.raised");
    let first = pending(&h.f.runs).await;
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].task.as_deref(), Some("task"));
    assert_eq!(first[0].project_id, Some(h.f.project.clone()));
    assert!(first[0].run_id.is_none());
    assert!(matches!(
        first[0].reason,
        NotificationReason::ScheduleTrustRequired
    ));
    assert!(
        !serde_json::to_string(&first)
            .expect("wire")
            .contains("hidden")
    );
    h.advance(3);
    h.scheduler.tick(true).await.expect("missed skip");
    let rev = h.f.db.rev();
    let restarted = RuntimeService::new(h.f.db.clone(), h.f.hub.clone(), h.f.projects.clone());
    let recovered = pending(&restarted).await;
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].id, first[0].id);
    assert_eq!(h.f.db.rev(), rev);
    assert_eq!(h.outcome().await, Some(ScheduleOutcome::SkippedTrust));
    assert_eq!(h.count(), 0);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(10), alerts.recv())
            .await
            .is_err()
    );
    approve(&h.f).await;
    assert!(pending(&restarted).await.is_empty());
    h.f.write("[[task]]\nid='task'\ncommand='echo edit'\n");
    assert!(
        pending(&restarted).await.is_empty(),
        "approval stamp changed before scheduler wake"
    );
    h.advance(4);
    h.scheduler.tick(false).await.expect("new skip");
    let next = notification(&mut alerts).await;
    assert_ne!(next.id, first[0].id);
    assert_eq!(pending(&restarted).await[0].id, next.id);
    assert_eq!(h.count(), 0);
}

#[tokio::test]
async fn scheduler_pending_notices_filter_invalid_projects_and_deleted_file_schedules() {
    let h = Harness::new(MissedPolicy::Skip).await;
    h.f.write(&format!(
        "{TASKS}[[schedule]]\nid='extra'\ntask='other'\ncron='* * * * *'\n"
    ));
    let dir = h.f.root.path().join("second");
    std::fs::create_dir_all(dir.join(".devbox")).expect("owned second project");
    let path = dir.join(".devbox/devbox.toml");
    let config = format!("{TASKS}[[schedule]]\nid='daily'\ntask='task'\ncron='* * * * *'\n");
    std::fs::write(&path, &config).expect("owned schedule");
    let second =
        h.f.projects
            .add(devbox_projects::AddProject {
                path: dir.to_string_lossy().into_owned(),
            })
            .await
            .expect("register fixture");
    h.scheduler.tick(true).await.expect("baseline");
    h.advance(1);
    h.scheduler.tick(false).await.expect("three skips");
    let all = pending(&h.f.runs).await;
    assert_eq!(all.len(), 3);
    assert_eq!(
        all.iter()
            .filter(|n| n.project_id.as_ref() == Some(&h.f.project))
            .count(),
        2
    );
    let second_id = &all
        .iter()
        .find(|n| n.project_id.as_ref() == Some(&second.id))
        .expect("second notice")
        .id;
    h.f.write("not valid toml = [");
    let valid = pending(&h.f.runs).await;
    assert_eq!(valid.len(), 1);
    assert_eq!(valid[0].id, *second_id);
    h.f.write(TASKS);
    let remaining = pending(&h.f.runs).await;
    assert_eq!(remaining.len(), 2);
    assert!(remaining.iter().all(|n| n.task.as_deref() == Some("task")));
    std::fs::remove_file(&path).expect("remove owned config");
    std::fs::create_dir(&path).expect("unreadable as config");
    assert_eq!(pending(&h.f.runs).await.len(), 1);
    std::fs::remove_dir(&path).expect("remove owned directory");
    std::fs::write(&path, &config).expect("restore owned config");
    assert_eq!(pending(&h.f.runs).await.len(), 2);
    h.f.projects
        .remove(devbox_projects::RemoveProject { id: second.id })
        .await
        .expect("remove file-only project");
    assert_eq!(pending(&h.f.runs).await.len(), 1);
    approve(&h.f).await;
    assert!(pending(&h.f.runs).await.is_empty());
    assert_eq!(h.count(), 0);
}

#[tokio::test]
async fn scheduler_pending_notices_require_the_current_dependency_graph_to_need_trust() {
    let h = Harness::new(MissedPolicy::RunOnce).await;
    h.f.write(TASKS);
    h.scheduler.tick(true).await.expect("baseline");
    h.advance(1);
    h.scheduler.tick(false).await.expect("first skip");
    let first = pending(&h.f.runs).await;
    assert_eq!(first.len(), 1);
    h.f.write("[[task]]\nid='other'\ncommand='echo unrelated'\n");
    assert!(
        pending(&h.f.runs).await.is_empty(),
        "the local task is independent"
    );
    h.scheduler
        .tick(false)
        .await
        .expect("reset the local graph");
    h.f.write(TASKS);
    assert!(
        pending(&h.f.runs).await.is_empty(),
        "the old notice cannot return"
    );
    h.advance(2);
    h.scheduler.tick(false).await.expect("second skip");
    let second = pending(&h.f.runs).await;
    assert_eq!(second.len(), 1);
    assert_ne!(first[0].id, second[0].id);
    assert_eq!(h.count(), 0);
}

#[tokio::test]
async fn scheduler_empty_notice_query_does_not_scan_project_approvals() {
    let h = Harness::new(MissedPolicy::Skip).await;
    h.f.db
        .write(|tx| {
            tx.execute_batch(
                "INSERT INTO projects_command_trust
                 SELECT id,path,'fixture',0,'bad timestamp' FROM projects_projects;",
            )
        })
        .await
        .expect("owned approval failure");
    assert!(h.f.projects.run_config_status(&h.f.project).await.is_err());
    assert!(pending(&h.f.runs).await.is_empty());
}

#[tokio::test]
async fn scheduler_v4_upgrade_recovers_only_the_open_skip_and_preserves_history() {
    use devbox_core::{Db, Hub};
    let root = tempfile::tempdir().expect("owned fixture");
    let file = root.path().join("db");
    let backups = root.path().join("backups");
    let repo = root.path().join("repo");
    std::fs::create_dir_all(repo.join(".devbox")).expect("owned config dir");
    std::fs::write(repo.join(".devbox/devbox.toml"), TASKS).expect("owned config");
    let old = Db::open(
        &file,
        &backups,
        "1.0.4",
        &[devbox_projects::MIGRATIONS, &MIGRATIONS[..4]].concat(),
    )
    .expect("old schema");
    old.write(move |tx| {
        tx.execute(
            "INSERT INTO projects_projects(id,name,path,added_ms) VALUES('p','fixture',?1,0)",
            [repo.to_string_lossy()],
        )?;
        tx.execute("INSERT INTO projects_command_trust SELECT id,path,'old',2,90000 FROM projects_projects", [])?;
        for (id, active) in [
            ("daily", true),
            ("closed", false),
            ("retargeted", true),
            ("reapproved", true),
            ("missed", true),
            ("interrupted", true),
        ] {
            let def = RunDef::Schedule(ScheduleDef {
                id: id.into(),
                task: "task".into(),
                cron: "* * * * *".into(),
                missed: MissedPolicy::RunOnce,
                ..Default::default()
            });
            // Schema 4 rows, written as that version did.
            tx.execute(
                "INSERT INTO runtime_definitions(project_id,id,body) VALUES('p',?1,?2)",
                [id, &serde_json::to_string(&def).expect("definition")],
            )?;
            let body = serde_json::to_string(&Definition {
                def,
                source: DefinitionSource::ThisPc,
            })
            .expect("schedule");
            tx.execute(
                "INSERT INTO runtime_schedule_state
                  (project_id,id,definition,cursor_ms,trust_notified,approval_stamp)
                 VALUES('p',?1,?2,600000,?3,'')",
                rusqlite::params![id, body, active],
            )?;
        }
        tx.execute_batch(
            r#"
            INSERT INTO runtime_schedule_claims(project_id,schedule_id,at_ms,task,result) VALUES
              ('p','daily',60000,'task','"skippedTrust"'),
              ('p','daily',120000,'task','"succeeded"'),
              ('p','daily',180000,'task','"skippedTrust"'),
              ('p','daily',240000,'task','"skippedMissed"'),
              ('p','daily',300000,'task','"skippedTrust"'),
              ('p','closed',60000,'task','"skippedTrust"'),
              ('p','retargeted',60000,'other','"skippedTrust"'),
              ('p','reapproved',60000,'task','"skippedTrust"'),
              ('p','reapproved',120000,'task','"skippedTrust"'),
              ('p','reapproved',180000,'task','"skippedTrust"'),
              ('p','missed',60000,'task','"skippedTrust"'),
              ('p','interrupted',60000,'task','"skippedTrust"'),
              ('p','interrupted',120000,'task','"claimed"');
        "#,
        )
    })
    .await
    .expect("legacy fixture");
    let stamp = devbox_projects::ProjectsService::new(
        old.clone(),
        Arc::new(Hub::new()),
        root.path().into(),
        vec![],
    )
    .run_config_status("p")
    .await
    .expect("old project status")
    .approval_stamp
    .expect("persisted approval");
    old.write(move |tx| {
        tx.execute(
            "UPDATE runtime_schedule_state SET approval_stamp=?1",
            [stamp],
        )
    })
    .await
    .expect("stamp recorded by the old scheduler");
    drop(old);
    let db = Db::open(
        &file,
        &backups,
        "1.0.5",
        &[devbox_projects::MIGRATIONS, MIGRATIONS].concat(),
    )
    .expect("upgrade");
    let hub = Arc::new(Hub::new());
    let projects = Arc::new(devbox_projects::ProjectsService::new(
        db.clone(),
        hub.clone(),
        root.path().into(),
        vec![],
    ));
    let runs = RuntimeService::new(db.clone(), hub, projects);
    let notices = pending(&runs).await;
    let ids: Vec<_> = notices.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "schedule-p-daily-180000",
            "schedule-p-interrupted-60000",
            "schedule-p-missed-60000",
            "schedule-p-reapproved-120000",
        ]
    );
    let (cursor, history) = db
        .read(|tx| {
            let cursor = schedule_store::state(tx, &RunOwner::of(Some("p")), "daily")?
                .expect("state")
                .cursor;
            let count: i64 =
                tx.query_row("SELECT count(*) FROM runtime_schedule_claims", [], |r| {
                    r.get(0)
                })?;
            Ok((cursor, count))
        })
        .await
        .expect("preserved state");
    assert_eq!((cursor, history), (600000, 13));
    db.write(|tx| {
        tx.execute_batch(
            r#"
        INSERT INTO runtime_schedule_claims(owner,project_id,schedule_id,at_ms,task,result) VALUES
          ('project:p','p','missed',660000,'task','"skippedTrust"'),
          ('project:p','p','reapproved',660000,'task','"skippedTrust"');
    "#,
        )
    })
    .await
    .expect("later skips");
    let later = pending(&runs).await;
    assert_eq!(later.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), ids);
}

#[tokio::test]
async fn scheduler_pending_notices_recheck_the_marker_after_waiting_for_a_project_edit() {
    let h = Harness::new(MissedPolicy::Skip).await;
    h.f.write(TASKS);
    h.scheduler.tick(true).await.expect("baseline");
    h.advance(1);
    h.scheduler.tick(false).await.expect("first skip");
    let edit = h.f.runs.owner_lock(&RunOwner::of(Some(&h.f.project))).await;
    let runs = h.f.runs.clone();
    let query = tokio::spawn(async move { pending(&runs).await });
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while Arc::strong_count(tokio::sync::OwnedMutexGuard::mutex(&edit)) == 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("query waiting for edit");
    // Removing and re-adding the same definition retires the prior cursor.
    h.f.runs
        .remove_schedule_state(&RunOwner::of(Some(&h.f.project)), "daily")
        .await
        .expect("retire schedule");
    drop(edit);
    assert!(query.await.expect("query").is_empty());
}

#[tokio::test]
async fn scheduler_notices_cover_project_dependencies_and_survive_a_cron_only_edit() {
    let h = Harness::new(MissedPolicy::Skip).await;
    h.f.write("[[task]]\nid='dep'\ncommand='echo hidden'\n");
    h.f.runs
        .define(DefineRun {
            expected: None,
            owner: None,
            expect: None,
            project_id: Some(h.f.project.clone()),
            save_to: SaveTo::ThisPc,
            def: RunDef::Task(TaskDef {
                id: "task".into(),
                command: "true".into(),
                depends_on: vec!["dep".into()],
                ..Default::default()
            }),
        })
        .await
        .expect("local task with project dependency");
    h.scheduler.tick(true).await.expect("baseline");
    h.advance(1);
    h.scheduler.tick(false).await.expect("first skip");
    let first = pending(&h.f.runs).await;
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].task.as_deref(), Some("task"));
    define_schedule(&h.f, "*/5 * * * *", MissedPolicy::Skip).await;
    let before_tick = pending(&h.f.runs).await;
    assert_eq!(
        before_tick.len(),
        1,
        "reconnect before the scheduler sees the cron edit"
    );
    assert_eq!(before_tick[0].id, first[0].id);
    h.scheduler.tick(false).await.expect("adjust timer");
    assert_eq!(pending(&h.f.runs).await[0].id, first[0].id);
    h.f.write("[[task]]\nid='other'\ncommand='echo unrelated'\n");
    assert!(pending(&h.f.runs).await.is_empty(), "missing dependency");
    assert_eq!(h.count(), 0);
}

#[tokio::test]
async fn scheduler_same_target_in_a_different_source_starts_a_new_notice() {
    let h = Harness::new(MissedPolicy::Skip).await;
    h.f.write(TASKS);
    let mut alerts = h.f.hub.subscribe("notify.raised");
    h.scheduler.tick(true).await.expect("baseline");
    h.advance(1);
    h.scheduler.tick(false).await.expect("local schedule skip");
    let local = notification(&mut alerts).await;
    let file =
        format!("{TASKS}[[schedule]]\nid='daily'\ntask='task'\ncron='* * * * *'\ntz='UTC'\n");
    h.f.write(&file);
    assert!(
        pending(&h.f.runs).await.is_empty(),
        "changed source before tick"
    );
    h.scheduler
        .tick(false)
        .await
        .expect("replace local schedule");
    assert!(pending(&h.f.runs).await.is_empty());
    h.advance(2);
    h.scheduler.tick(false).await.expect("file schedule skip");
    let current = notification(&mut alerts).await;
    assert_ne!(current.id, local.id);
    assert_eq!(pending(&h.f.runs).await[0].id, current.id);
    approve(&h.f).await;
    h.f.write(&file.replace("* * * * *", "*/5 * * * *"));
    assert!(
        pending(&h.f.runs).await.is_empty(),
        "approval changed before cron edit"
    );
    h.scheduler.tick(false).await.expect("adjust new timer");
    assert!(pending(&h.f.runs).await.is_empty());
    assert_eq!(h.count(), 0);
}

#[tokio::test]
async fn scheduler_notice_uses_the_approval_at_rejection_even_if_the_initial_scan_was_stale() {
    let h = Harness::new(MissedPolicy::RunOnce).await;
    h.f.write(TASKS);
    let mut alerts = h.f.hub.subscribe("notify.raised");
    h.scheduler.tick(true).await.expect("baseline");
    h.advance(1);
    h.scheduler.tick(false).await.expect("first skip");
    let first = notification(&mut alerts).await;
    let mut changes = h.f.hub.subscribe("runtime.changed");
    h.advance(2);
    let edit = h.f.runs.owner_lock(&RunOwner::of(Some(&h.f.project))).await;
    let second = h.scheduler.tick(false);
    tokio::pin!(second);
    tokio::select! {
        result = &mut second => panic!("verification must wait for the edit: {result:?}"),
        changed = tokio::time::timeout(std::time::Duration::from_secs(2), changes.recv()) => {
            assert!(matches!(changed, Ok(Some(HubMessage::Event { .. }))));
        }
    }
    approve(&h.f).await;
    h.f.write("[[task]]\nid='task'\ncommand='echo externally edited'\n");
    drop(edit);
    second.await.expect("second skip");
    assert_eq!(h.outcome().await, Some(ScheduleOutcome::SkippedTrust));
    let recovered = pending(&h.f.runs).await;
    assert_eq!(
        recovered.len(),
        1,
        "rejection after reapproval needs its own notice"
    );
    let next = notification(&mut alerts).await;
    assert_ne!(next.id, first.id);
    assert_eq!(recovered[0].id, next.id);
    h.scheduler
        .tick(false)
        .await
        .expect("consume approval event");
    h.advance(3);
    h.scheduler.tick(false).await.expect("repeated skip");
    assert_eq!(pending(&h.f.runs).await[0].id, next.id);
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(10), alerts.recv())
            .await
            .is_err()
    );
    assert_eq!(h.count(), 0);
}

/// As a newer version might have left it.
#[tokio::test]
async fn an_unreadable_personal_definition_hides_no_projects_notice() {
    let h = Harness::new(MissedPolicy::RunOnce).await;
    h.f.write(TASKS);
    h.scheduler.tick(true).await.expect("baseline");
    h.advance(1);
    h.scheduler.tick(false).await.expect("skip");
    let told = pending(&h.f.runs).await;
    assert_eq!(told.len(), 1);
    h.f.db
        .write(|tx| {
            tx.execute(
                "INSERT INTO runtime_definitions(owner,project_id,id,body)
                 VALUES('personal',NULL,'newer','{\"kind\":\"later\"}')",
                [],
            )
        })
        .await
        .expect("damaged row");
    let still = pending(&h.f.runs).await;
    assert_eq!(still.len(), 1);
    assert_eq!(still[0].id, told[0].id);
}

#[test]
fn scheduler_runtime_schema_can_be_created_without_project_tables() {
    let root = tempfile::tempdir().expect("owned fixture");
    devbox_core::Db::open(
        &root.path().join("db"),
        &root.path().join("backups"),
        "1.0.5",
        // Schema 7 rebuilds the tables and copies rows into ones that name projects.
        &MIGRATIONS[..6],
    )
    .expect("runtime-only migrations");
}
