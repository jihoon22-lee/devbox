use super::*;

#[tokio::test]
async fn review_edit_and_delete_sync_their_changes() {
    let h = every_minute(MissedPolicy::Skip).await;
    confirm(&h.f, "daily", BASE).await;
    h.f.db
        .write(|tx| {
            tx.execute_batch(
                "CREATE TABLE saved_with(level INTEGER);
         CREATE TRIGGER edited AFTER UPDATE ON runtime_definitions
         BEGIN INSERT INTO saved_with SELECT synchronous FROM pragma_synchronous; END;
         CREATE TRIGGER removed AFTER DELETE ON runtime_definitions
         BEGIN INSERT INTO saved_with SELECT synchronous FROM pragma_synchronous; END;",
            )
        })
        .await
        .expect("triggers");
    save(&h.f, step(&h.f, "first", "echo changed", &[])).await;
    assert_eq!(h.preview().await.state, ScheduleUse::Changed);
    confirm(&h.f, "daily", BASE).await;
    h.f.runs
        .undefine(UndefineRun {
            owner: Some(RunOwner::Personal),
            project_id: None,
            id: "daily".into(),
            expected: None,
        })
        .await
        .expect("remove");
    assert_eq!(confirmed(&h.f).await, None);
    let levels: Vec<i64> =
        h.f.db
            .read(|tx| {
                tx.prepare("SELECT level FROM saved_with")?
                    .query_map([], |row| row.get(0))?
                    .collect()
            })
            .await
            .expect("levels");
    assert_eq!(levels, [2, 2]);
}

#[tokio::test]
async fn review_an_ordinary_replacement_needs_new_consent() {
    let h = every_minute(MissedPolicy::Skip).await;
    let shown = h.preview().await;
    h.use_it(&shown.digest, BASE).await.expect("confirmed");
    let work = folder(&h.f, "work");
    std::fs::rename(&work, format!("{work}-old")).expect("move");
    std::fs::create_dir(&work).expect("replace");
    let updated = h.preview().await;
    assert_eq!(updated.state, ScheduleUse::Changed);
    assert_eq!(updated.folder_changed, Some(true));
    let status =
        h.f.runs
            .schedules(SchedulesQuery {
                owner: Some(RunOwner::Personal),
                project_id: None,
            })
            .await
            .expect("status");
    assert_eq!(status.items[0].consent, Some(ScheduleUse::Changed));
    assert!(h.use_it(&shown.digest, BASE).await.is_err());
    h.look(1).await;
    assert_eq!(h.count(), 0);
    assert_eq!(h.claimed().await, [(1, ScheduleOutcome::SkippedTrust)]);
    assert_eq!(h.notices().await.len(), 1);
    confirm(&h.f, "daily", BASE + MINUTE).await;
    h.look(2).await;
    assert_eq!(h.count(), 1);
}

#[tokio::test]
async fn review_escaped_preview_must_fit_the_wire() {
    let f = fixture().await;
    let cmd = format!("true #{}", "\\".repeat(62000));
    let defs: Vec<_> = (0..140)
        .map(|i| {
            let previous = format!("t{}", i - 1);
            let deps = [previous.as_str()];
            step(&f, &format!("t{i}"), &cmd, if i > 0 { &deps } else { &[] })
        })
        .collect();
    f.db.write(move |tx| {
        for def in defs {
            crate::store::define(tx, &RunOwner::Personal, &def)?;
        }
        crate::store::define(
            tx,
            &RunOwner::Personal,
            &daily("t139", "* * * * *", MissedPolicy::Skip),
        )
    })
    .await
    .expect("owned steps");
    let answer = f
        .runs
        .schedule_preview(PersonalScheduleId { id: "daily".into() })
        .await;
    assert!(matches!(
        answer,
        Err(Fail::Domain(RuntimeError::ScheduleTooLarge))
    ));
}

#[tokio::test]
async fn review_a_legacy_conflicting_step_is_visible_but_cannot_be_enabled() {
    let h = every_minute(MissedPolicy::Skip).await;
    let mut task = step(&h.f, "first", "true", &[]);
    if let RunDef::Task(d) = &mut task {
        d.env.insert("DEST".into(), "staging".into());
        d.secrets.push("DEST".into());
    }
    h.f.db
        .write(move |tx| crate::store::define(tx, &RunOwner::Personal, &task))
        .await
        .expect("legacy");
    let preview = h.preview().await;
    let RunDef::Task(d) = &preview.steps[0] else {
        panic!("first step")
    };
    assert_eq!(d.env["DEST"], "staging");
    assert_eq!(d.secrets, ["DEST"]);
    assert!(matches!(
        h.use_it(&preview.digest, BASE).await,
        Err(RuntimeError::DefInvalid { .. })
    ));
}

async fn claim_daily(h: &Harness, definition: &Definition) -> crate::schedule_model::ScheduleClaim {
    let claim = crate::schedule_model::ScheduleClaim {
        schedule_id: "daily".into(),
        project_id: None,
        task: "task".into(),
        at: BASE + MINUTE,
    };
    let stored = claim.clone();
    let encoded = serde_json::to_string(definition).expect("schedule");
    assert!(
        h.f.db
            .write_durable(move |tx| crate::schedule_store::claim(
                tx,
                &stored,
                &encoded,
                BASE,
                stored.at,
                ScheduleOutcome::Claimed
            ))
            .await
            .expect("claim")
            .0
    );
    claim
}

#[tokio::test]
async fn review_prepared_attempt_rechecks_its_directory() {
    if !crate::fake_manager_test_support::in_a_fake_manager(
        module_path!(),
        "review_prepared_attempt_rechecks_its_directory",
    ) {
        return;
    }
    let h = every_minute(MissedPolicy::Skip).await;
    confirm(&h.f, "daily", BASE).await;
    let runs = &h.f.runs;
    let expected = Definition {
        def: daily("task", "* * * * *", MissedPolicy::Skip),
        source: DefinitionSource::ThisPc,
    };
    let graph = runs
        .authorize_confirmed(
            &expected,
            runs.owner_lock(&RunOwner::Personal).await,
            &claim_daily(&h, &expected).await,
            BASE + MINUTE,
        )
        .await
        .expect("authorized");
    let work = folder(&h.f, "work");
    let guard = format!("{}:{work}", graph.folder_ids[&work]);
    let paths = &runs.execution().expect("configured").paths;
    let check = FolderCheck::default();
    let at = std::path::Path::new(&work);
    assert!(check.holds(paths, at, &guard).await);
    std::fs::rename(&work, format!("{work}-old")).expect("move");
    std::fs::create_dir(&work).expect("replacement");
    assert!(!check.holds(paths, at, &guard).await);
    assert!(
        check.holds(paths, at, &work).await,
        "explicit start by name"
    );
    let result = runs.start_prepared_graph(graph).await;
    assert!(matches!(
        result,
        Err(Fail::Domain(RuntimeError::FolderChanged { .. }))
    ));
}

#[tokio::test]
async fn reviewed_port_is_the_one_passed_to_the_child() {
    let h = every_minute(MissedPolicy::Skip).await;
    let mut def = step(&h.f, "first", "true", &[]);
    if let RunDef::Task(d) = &mut def {
        d.env.insert("DEVBOX_PORT".into(), "08080".into());
    }
    save(&h.f, def).await;
    let preview = h.preview().await;
    let RunDef::Task(first) = &preview.steps[0] else {
        panic!("task")
    };
    assert_eq!(first.env["DEVBOX_PORT"], "8080");
    h.use_it(&preview.digest, BASE).await.expect("confirmed");
    let expected = Definition {
        source: DefinitionSource::ThisPc,
        def: RunDef::Schedule(preview.schedule),
    };
    let runs = &h.f.runs;
    let graph = runs
        .authorize_confirmed(
            &expected,
            runs.owner_lock(&RunOwner::Personal).await,
            &claim_daily(&h, &expected).await,
            BASE + MINUTE,
        )
        .await
        .expect("authorized");
    assert!(
        crate::launch::child_args(&graph.nodes[0])
            .contains(&format!("DEVBOX_PORT={}", first.env["DEVBOX_PORT"]))
    );
}

#[tokio::test]
async fn look_deletion_during_a_folder_probe_prevents_the_start() {
    let h = every_minute(MissedPolicy::Skip).await;
    confirm(&h.f, "daily", BASE).await;
    let gate = crate::folder_identity::probes::Gate::new(folder(&h.f, "work").into());
    h.advance(1);
    h.scheduler.tick(false).await.expect("claimed");
    gate.entered().await;
    tokio::time::timeout(
        Duration::from_secs(3),
        h.f.runs.undefine(UndefineRun {
            owner: Some(RunOwner::Personal),
            project_id: None,
            id: "daily".into(),
            expected: None,
        }),
    )
    .await
    .expect("unlocked")
    .expect("deleted");
    drop(gate);
    h.scheduler.drain().await;
    assert_eq!(h.count(), 0);
}

#[tokio::test]
async fn look_restored_folder_rearms_the_next_outage() {
    let h = every_minute(MissedPolicy::Skip).await;
    confirm(&h.f, "daily", BASE).await;
    let dir = folder(&h.f, "work");
    let mut alerts = h.f.hub.subscribe("notify.raised");
    let mut previous = None;
    for minute in [1, 4] {
        std::fs::rename(&dir, format!("{dir}-away")).expect("offline");
        h.look(minute).await;
        h.look(minute + 1).await;
        assert_eq!(raised(&mut alerts).await, 1);
        let notice = h.notices().await.remove(0);
        assert_ne!(previous.as_ref(), Some(&notice));
        previous = Some(notice);
        std::fs::rename(format!("{dir}-away"), &dir).expect("online");
        h.look(minute + 2).await;
    }
    assert_eq!(h.count(), 2);
}

#[tokio::test]
async fn look_unavailable_folder_waits_for_the_confirmed_directory() {
    let h = every_minute(MissedPolicy::Skip).await;
    let dir = folder(&h.f, "notes");
    let mut first = step(&h.f, "first", "true", &[]);
    if let RunDef::Task(d) = &mut first {
        d.cwd = Some(dir.clone());
    }
    save(&h.f, first).await;
    confirm(&h.f, "daily", BASE).await;
    std::fs::rename(&dir, format!("{dir}-away")).expect("offline");
    save(&h.f, step(&h.f, "task", "true", &["first"])).await;
    let status = || {
        h.f.runs.schedules(SchedulesQuery {
            owner: Some(RunOwner::Personal),
            project_id: None,
        })
    };
    let waiting = status().await.expect("status").items.remove(0);
    assert_eq!(serde_json::json!(&waiting)["consent"], "unavailable");
    assert_eq!(waiting.next, None);
    std::fs::rename(format!("{dir}-away"), &dir).expect("online");
    assert_eq!(
        status().await.expect("status").items[0].consent,
        Some(ScheduleUse::On)
    );
    h.look(1).await;
    assert_eq!(h.count(), 1);
}
