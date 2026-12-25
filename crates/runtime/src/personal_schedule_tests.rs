//! A personal schedule runs only as the user confirmed it. Its digest is in
//! `schedule_digest_tests.rs`.
use super::restart::{claims, daemon, raised, until};
use super::*;
use crate::{
    owner_schema_tests::{Records, migrations, open},
    personal_run_tests::{fixture, folder},
    personal_schedule::COMPARED,
    schedule_digest::digest,
};
use devbox_core::Hub;
use devbox_projects::{ProjectsChanged, ProjectsChangedTopic, ProjectsService};
use devbox_protocol::Fail;
use serde_json::Value;
use std::time::Duration;
use tokio::sync::Notify;

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;

fn step(f: &Fixture, id: &str, command: &str, dependencies: &[&str]) -> RunDef {
    RunDef::Task(TaskDef {
        id: id.into(),
        command: command.into(),
        cwd: Some(folder(f, "work")),
        depends_on: dependencies.iter().map(|id| (*id).to_owned()).collect(),
        ..Default::default()
    })
}

fn daily(task: &str, cron: &str, missed: MissedPolicy) -> RunDef {
    RunDef::Schedule(ScheduleDef {
        id: "daily".into(),
        task: task.into(),
        cron: cron.into(),
        tz: Some("UTC".into()),
        missed,
    })
}

/// Saves over what is stored, as the editor does.
async fn save(f: &Fixture, def: RunDef) {
    let owner = RunOwner::Personal;
    let (stored, _) = f.runs.local(&owner).await.expect("stored definitions");
    let expected = stored.into_iter().find(|old| old.id() == def.id());
    f.runs
        .define(DefineRun {
            owner: Some(owner),
            project_id: None,
            def,
            save_to: SaveTo::ThisPc,
            expect: expected.map(|def| Definition {
                source: DefinitionSource::ThisPc,
                def,
            }).map(Box::new).map(DefineExpectation::Existing),
        })
        .await
        .expect("saved");
}

/// `daily` starts `task` every minute, and `first` before it. Nothing is confirmed yet.
async fn every_minute(missed: MissedPolicy) -> Harness {
    let f = fixture().await;
    save(&f, step(&f, "first", "true", &[])).await;
    save(&f, step(&f, "task", "true", &["first"])).await;
    save(&f, daily("task", "* * * * *", missed)).await;
    let now = Arc::new(AtomicI64::new(BASE));
    let started = Arc::new(Mutex::new(vec![]));
    let scheduler = make_scheduler(&f, now.clone(), started.clone());
    Harness {
        f,
        now,
        started,
        scheduler,
    }
}

impl Harness {
    /// One look at the given minute, and what it started.
    async fn look(&self, minute: i64) {
        self.advance(minute);
        self.scheduler.tick(false).await.expect("look");
        self.scheduler.drain().await;
    }
    async fn preview(&self) -> SchedulePreviewed {
        let id = PersonalScheduleId { id: "daily".into() };
        self.f.runs.schedule_preview(id).await.expect("preview")
    }
    async fn use_it(&self, digest: &str, at: i64) -> Result<(), RuntimeError> {
        let request = UseSchedule {
            id: "daily".into(),
            digest: digest.into(),
        };
        match self.f.runs.confirm_schedule(request, || at).await {
            Ok(_) => Ok(()),
            Err(Fail::Domain(error)) => Err(error),
            Err(Fail::Internal(error)) => panic!("internal error: {error}"),
        }
    }
    /// What an app that starts now is told.
    async fn notices(&self) -> Vec<Value> {
        let notices = self.f.runs.pending_schedule_notices();
        let items = notices.await.expect("pending notices").items;
        items.iter().map(json).collect()
    }
    /// The personal claims by minute.
    async fn claimed(&self) -> Vec<(i64, ScheduleOutcome)> {
        let claims = claims(&self.f).await.into_iter();
        claims
            .map(|(owner, at, outcome)| {
                assert_eq!(owner, "personal");
                ((at - BASE) / MINUTE, outcome)
            })
            .collect()
    }
}

fn json(notice: &Notification) -> Value {
    serde_json::to_value(notice).expect("notice")
}

fn changed(id: &str) -> Result<(), RuntimeError> {
    Err(RuntimeError::ScheduleChanged { id: id.into() })
}

/// What is stored of the confirmation; `None` without a row.
async fn confirmed(f: &Fixture) -> Option<Option<String>> {
    f.db.read(|tx| {
        tx.prepare("SELECT confirmed_digest FROM runtime_schedule_state WHERE owner='personal'")?
            .query_map([], |row| row.get(0))?
            .next()
            .transpose()
    })
    .await
    .expect("confirmation")
}

#[tokio::test]
async fn a_preview_shows_what_a_due_time_starts() {
    let h = every_minute(MissedPolicy::Skip).await;
    save(&h.f, step(&h.f, "other", "true", &[])).await;
    let shown = h.preview().await;
    assert_eq!(shown.state, ScheduleUse::Off);
    let steps: Vec<_> = shown.steps.iter().map(RunDef::id).collect();
    assert_eq!(steps, ["first", "task"]);
    assert_eq!(RunDef::Schedule(shown.schedule.clone()).id(), "daily");
    assert!(
        shown
            .digest
            .starts_with(&digest(&shown.schedule, &shown.steps))
    );
    let [one, two, three] = shown.next_ms[..] else {
        panic!("three times: {:?}", shown.next_ms);
    };
    assert_eq!((two - one, three - two), (MINUTE, MINUTE));

    let gone = PersonalScheduleId { id: "task".into() };
    assert!(matches!(
        h.f.runs.schedule_preview(gone).await,
        Err(Fail::Domain(RuntimeError::DefInvalid { .. }))
    ));
}

#[tokio::test]
async fn a_changed_dependency_waits_for_the_user() {
    let mut h = every_minute(MissedPolicy::Skip).await;
    let mut alerts = h.f.hub.subscribe("notify.raised");
    confirm(&h.f, "daily", BASE).await;
    h.scheduler.tick(true).await.expect("startup");

    save(&h.f, step(&h.f, "first", "echo b", &[])).await;
    h.look(1).await;
    h.look(2).await;
    assert_eq!(h.count(), 0);
    use ScheduleOutcome::{Running, SkippedTrust};
    assert_eq!(h.claimed().await, [(1, SkippedTrust), (2, SkippedTrust)]);
    let alert = json(&notification(&mut alerts).await);
    // It leads to the row of the schedule, not to its task.
    let expected = serde_json::json!({
        "id": format!("schedule-personal-daily-{}", BASE + MINUTE),
        "projectId": null,
        "runId": null,
        "task": "daily",
        "reason": "schedule_trust_required",
    });
    assert_eq!(alert, expected);
    assert_eq!(raised(&mut alerts).await, 0);

    h.f.runs = daemon(&h.f);
    h.scheduler = make_scheduler(&h.f, h.now.clone(), h.started.clone());
    h.scheduler.tick(true).await.expect("the next start");
    h.look(3).await;
    assert_eq!(raised(&mut alerts).await, 0);
    assert_eq!(h.notices().await, [alert]);

    save(&h.f, step(&h.f, "first", "echo c", &[])).await;
    h.look(4).await;
    h.look(5).await;
    let alert = json(&notification(&mut alerts).await);
    assert_eq!(raised(&mut alerts).await, 0);
    assert_eq!(h.notices().await, [alert]);
    assert_eq!(h.count(), 0);

    save(&h.f, step(&h.f, "first", "true", &[])).await;
    assert!(h.notices().await.is_empty(), "as confirmed again");
    h.look(6).await;
    assert_eq!(h.count(), 1);
    assert_eq!(h.claimed().await.last(), Some(&(6, Running)));
    assert_eq!(raised(&mut alerts).await, 0);
    let kept: i64 =
        h.f.db
            .read(|tx| {
                tx.query_row(
                    "SELECT count(trust_notice_at_ms) FROM runtime_schedule_state",
                    [],
                    |row| row.get(0),
                )
            })
            .await
            .expect("notices");
    assert_eq!(kept, 0);
}

#[tokio::test]
async fn an_unconfirmed_schedule_never_runs() {
    let h = every_minute(MissedPolicy::RunOnce).await;
    assert_eq!(h.scheduler.tick(true).await.expect("startup"), None);
    for hour in 1..=24 {
        h.look(hour * 60).await;
    }
    let restarted = make_scheduler(&h.f, h.now.clone(), h.started.clone());
    assert_eq!(restarted.tick(true).await.expect("startup"), None);
    assert!(h.claimed().await.is_empty());

    confirm(&h.f, "daily", BASE + DAY + 1).await;
    let next = restarted.tick(false).await.expect("confirmed");
    assert_eq!(next, Some(BASE + DAY + MINUTE));
    assert!(h.claimed().await.is_empty());
    h.look(24 * 60 + 1).await;
    assert_eq!(h.claimed().await, [(24 * 60 + 1, ScheduleOutcome::Running)]);
    assert_eq!(h.count(), 1);
}

#[tokio::test]
async fn a_change_between_the_check_and_the_start_is_not_run() {
    let h = every_minute(MissedPolicy::Skip).await;
    confirm(&h.f, "daily", BASE).await;
    h.scheduler.tick(true).await.expect("startup");
    h.advance(1);
    let gate = Arc::new([Notify::new(), Notify::new()]);
    let (due, ()) = tokio::join!(
        COMPARED.scope(gate.clone(), h.scheduler.tick(false)),
        async {
            gate[0].notified().await;
            save(&h.f, step(&h.f, "first", "echo later", &[])).await;
            gate[1].notify_one();
        }
    );
    due.expect("due");
    h.scheduler.drain().await;
    let commands: Vec<_> = {
        let started = h.started.lock().expect("starts");
        assert_eq!(started.len(), 1);
        let steps = started[0].iter();
        steps
            .map(|def| def.command().expect("task").to_owned())
            .collect()
    };
    assert_eq!(commands, ["true", "true"]);
    h.look(2).await;
    assert_eq!(h.count(), 1);
    assert_eq!(
        h.claimed().await,
        [
            (1, ScheduleOutcome::Running),
            (2, ScheduleOutcome::SkippedTrust)
        ]
    );
}

/// The change is on the disk right after the claim, before anything else is read.
#[tokio::test]
async fn a_schedule_edited_or_deleted_after_its_claim_starts_nothing() {
    const EDITED: &str = "UPDATE runtime_definitions SET body=json_set(body,'$.task','first')
                          WHERE owner='personal' AND id='daily';";
    const DELETED: &str = "DELETE FROM runtime_definitions WHERE owner='personal' AND id='daily';
                           DELETE FROM runtime_schedule_state WHERE owner='personal';";
    for (case, alerted) in [("edited", 1), ("edited and confirmed", 0), ("deleted", 0)] {
        let h = every_minute(MissedPolicy::Skip).await;
        save(&h.f, daily("first", "* * * * *", MissedPolicy::Skip)).await;
        let edited = h.preview().await.digest;
        save(&h.f, daily("task", "* * * * *", MissedPolicy::Skip)).await;
        confirm(&h.f, "daily", BASE).await;
        h.scheduler.tick(true).await.expect("startup");
        let mut alerts = h.f.hub.subscribe("notify.raised");
        let change = match case {
            "edited" => EDITED.to_owned(),
            "deleted" => DELETED.to_owned(),
            _ => format!("{EDITED} UPDATE runtime_schedule_state SET confirmed_digest='{edited}';"),
        };
        let trigger = format!(
            "CREATE TRIGGER meanwhile AFTER INSERT ON runtime_schedule_claims BEGIN {change} END;"
        );
        h.f.db
            .write(move |tx| tx.execute_batch(&trigger))
            .await
            .expect("owned trigger");
        h.look(1).await;
        h.look(1).await;
        assert_eq!(h.count(), 0, "{case}");
        let skipped = [(1, ScheduleOutcome::SkippedTrust)];
        assert_eq!(h.claimed().await, skipped, "{case}");
        assert_eq!(raised(&mut alerts).await, alerted, "{case}");
        assert_eq!(h.notices().await.len(), alerted, "{case}");
    }
}

#[tokio::test]
async fn confirming_an_old_preview_is_refused() {
    let h = every_minute(MissedPolicy::Skip).await;
    let first = h.preview().await.digest;
    save(&h.f, step(&h.f, "first", "echo b", &[])).await;
    assert_eq!(h.use_it(&first, BASE).await, changed("daily"));
    assert_eq!(confirmed(&h.f).await, None);

    let second = h.preview().await.digest;
    assert_eq!(h.use_it(&second, BASE).await, Ok(()));
    assert_eq!(h.preview().await.state, ScheduleUse::On);
    save(&h.f, step(&h.f, "first", "echo c", &[])).await;
    assert_eq!(h.preview().await.state, ScheduleUse::Changed);
    for old in [&first, &second] {
        assert_eq!(h.use_it(old, BASE + 1).await, changed("daily"));
        assert_eq!(confirmed(&h.f).await, Some(Some(second.clone())));
    }

    // Deleting it deletes the confirmation, and the same schedule again needs a new one.
    save(&h.f, step(&h.f, "first", "echo b", &[])).await;
    assert_eq!(h.preview().await.state, ScheduleUse::On);
    let deleted = h.f.runs.undefine(UndefineRun {
        owner: Some(RunOwner::Personal),
        project_id: None,
        id: "daily".into(),
        expected: None,
    });
    deleted.await.expect("deleted");
    assert_eq!(confirmed(&h.f).await, None);
    assert_eq!(h.use_it(&second, BASE + 1).await, changed("daily"));
    save(&h.f, daily("task", "* * * * *", MissedPolicy::Skip)).await;
    let shown = h.preview().await;
    assert_eq!((shown.state, shown.digest), (ScheduleUse::Off, second));
}

#[tokio::test]
async fn a_schedule_whose_folder_is_gone_is_neither_confirmed_nor_started() {
    let h = every_minute(MissedPolicy::Skip).await;
    let work = folder(&h.f, "work");
    let digest = h.preview().await.digest;
    std::fs::rename(&work, format!("{work}-old")).expect("owned folder");
    let refused = Err(RuntimeError::FolderChanged {
        id: "first".into(),
        path: work.clone(),
    });
    assert_eq!(h.use_it(&digest, BASE).await, refused);
    assert_eq!(confirmed(&h.f).await, None);

    std::fs::rename(format!("{work}-old"), &work).expect("owned folder");
    assert_eq!(h.use_it(&digest, BASE).await, Ok(()));
    std::fs::rename(&work, format!("{work}-old")).expect("owned folder");
    let mut alerts = h.f.hub.subscribe("notify.raised");
    h.look(1).await;
    assert_eq!(h.count(), 0);
    assert_eq!(h.claimed().await, [(1, ScheduleOutcome::SkippedTrust)]);
    let alert = notification(&mut alerts).await;
    assert!(matches!(
        alert.reason,
        NotificationReason::ScheduleTrustRequired
    ));
    assert_eq!(alert.task.as_deref(), Some("daily"));
    assert!(alert.run_id.is_none());
}

/// The user confirms the change while the scheduler looks at a time that came before.
#[tokio::test]
async fn a_time_before_the_confirmation_is_not_run() {
    let h = every_minute(MissedPolicy::Skip).await;
    confirm(&h.f, "daily", BASE).await;
    h.scheduler.tick(true).await.expect("startup");
    save(&h.f, step(&h.f, "first", "echo b", &[])).await;
    h.advance(1);
    // Both wait for the lock, the scheduler first; whoever waits longest gets it.
    let first = h.f.runs.owner_lock(&RunOwner::Personal).await;
    let (due, (), ()) = tokio::join!(
        h.scheduler.tick(false),
        confirm(&h.f, "daily", BASE + MINUTE + 1),
        async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            drop(first);
        }
    );
    due.expect("due");
    h.scheduler.drain().await;
    assert_eq!(h.count(), 0);
    h.look(2).await;
    assert_eq!(h.count(), 1);
    assert_eq!(
        h.claimed().await,
        [
            (1, ScheduleOutcome::SkippedTrust),
            (2, ScheduleOutcome::Running)
        ]
    );
    assert!(h.notices().await.is_empty());
}

#[tokio::test]
async fn confirming_twice_keeps_the_due_time() {
    let h = every_minute(MissedPolicy::Skip).await;
    let digest = h.preview().await.digest;
    assert_eq!(h.use_it(&digest, BASE).await, Ok(()));
    h.scheduler.tick(true).await.expect("startup");
    assert_eq!(h.use_it(&digest, BASE + MINUTE + 1).await, Ok(()));
    h.look(1).await;
    assert_eq!(h.claimed().await, [(1, ScheduleOutcome::Running)]);
    assert_eq!(h.count(), 1);
}

async fn projects_added(f: &Fixture, value: &str) {
    let sql = format!("UPDATE projects_projects SET added_ms={value}");
    f.db.write(move |tx| tx.execute_batch(&sql))
        .await
        .expect("projects");
}

/// A scheduler whose clock runs like the real one, from `at` on.
async fn running_from(h: &Harness, at: i64) -> crate::watch::WatchHandle {
    let began = std::time::Instant::now();
    let started = h.started.clone();
    let scheduler = test_scheduler(
        h.f.runs.clone(),
        Arc::new(move || at + began.elapsed().as_millis() as i64),
        Arc::new(move |graph| {
            let mut starts = started.lock().expect("starts");
            starts.push(graph.nodes.clone());
            Box::pin(async move { Ok(fake_run(&graph, RunState::Running)) })
        }),
    );
    scheduler.start().await.expect("scheduler")
}

#[tokio::test]
async fn personal_schedules_run_when_projects_cannot_be_read() {
    let h = every_minute(MissedPolicy::Skip).await;
    projects_added(&h.f, "'unreadable'").await;
    let handle = running_from(&h, BASE + MINUTE - 1500).await;
    confirm(&h.f, "daily", BASE + MINUTE - 1400).await;
    until("the schedule runs", async || {
        h.claimed().await == [(1, ScheduleOutcome::Running)]
    })
    .await;
    handle.stop().await;
    assert_eq!(h.count(), 1);
}

#[tokio::test]
async fn a_retry_keeps_its_startup_boundary() {
    let h = every_minute(MissedPolicy::Skip).await;
    confirm(&h.f, "daily", BASE).await;
    let block = "CREATE TRIGGER fail_claim BEFORE INSERT ON runtime_schedule_claims
                 BEGIN SELECT RAISE(ABORT, 'owned transient claim failure'); END;";
    let run = async |sql: &'static str| {
        let db = &h.f.db;
        db.write(move |tx| tx.execute_batch(sql)).await.expect(sql);
    };
    run(block).await;
    // The first minute passed before the start, the second one passes right after it.
    let handle = running_from(&h, BASE + 2 * MINUTE - 100).await;
    // A scan of all projects comes in between; it does not know this owner.
    let rev = h.f.db.rev();
    let event = ProjectsChanged {
        rev: rev.to_string(),
    };
    h.f.hub.publish::<ProjectsChangedTopic>(rev, &event);
    tokio::time::sleep(Duration::from_millis(200)).await;
    run("DROP TRIGGER fail_claim;").await;
    let expected = [
        (1, ScheduleOutcome::SkippedMissed),
        (2, ScheduleOutcome::Running),
    ];
    until("both minutes are settled", async || {
        h.claimed().await == expected
    })
    .await;
    handle.stop().await;
    assert_eq!(h.count(), 1);
}

#[tokio::test]
async fn project_schedules_keep_their_approval() {
    let records = Records::load().await;
    let db = open(records.dir.path(), &migrations(MIGRATIONS)).expect("upgrade");
    let hub = Arc::new(Hub::new());
    let data = records.dir.path().to_path_buf();
    let projects = ProjectsService::new(db.clone(), hub.clone(), data, vec![]);
    let runs = Arc::new(RuntimeService::new(
        db.clone(),
        hub.clone(),
        Arc::new(projects),
    ));
    let mut alerts = hub.subscribe("notify.raised");
    // The cursors of the records are at the minute before.
    const DUE: i64 = 1_900_006_320_000;
    let started = Arc::new(Mutex::new(Vec::new()));
    let starts = started.clone();
    let scheduler = test_scheduler(
        runs.clone(),
        Arc::new(|| DUE),
        Arc::new(move |graph| {
            let claim = graph.schedule.as_ref().expect("claim");
            let mut starts = starts.lock().expect("starts");
            starts.push(claim.schedule_id.clone());
            Box::pin(async move { Ok(fake_run(&graph, RunState::Running)) })
        }),
    );
    scheduler.tick(false).await.expect("due");
    scheduler.drain().await;
    let mut started = started.lock().expect("starts").clone();
    started.sort();
    let approved = ["claimed", "failed", "running", "stopped", "succeeded"];
    assert_eq!(started, approved);
    let due: Vec<(String, String)> = db
        .read(|tx| {
            tx.prepare(
                "SELECT schedule_id,result FROM runtime_schedule_claims
                 WHERE at_ms=?1 ORDER BY schedule_id",
            )?
            .query_map([DUE], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect()
        })
        .await
        .expect("claims");
    let mut expected: Vec<_> = approved.map(|id| (id.into(), "\"running\"".into())).into();
    for stale in ["nightly", "weekly"] {
        expected.push((stale.into(), "\"skippedTrust\"".into()));
    }
    expected.sort();
    assert_eq!(due, expected);
    assert_eq!(raised(&mut alerts).await, 0);

    let mut seen = 0;
    for project in records.records["projects_projects"]
        .as_array()
        .expect("projects")
    {
        let owner = RunOwner::of(project["id"].as_str());
        let listed = runs.schedules(SchedulesQuery {
            owner: Some(owner),
            project_id: None,
        });
        let listed = serde_json::to_value(listed.await.expect("schedules")).expect("json");
        for item in listed["items"].as_array().expect("items") {
            assert_eq!(item.get("consent"), None);
            assert!(item["next"].is_string(), "{item}");
            seen += 1;
        }
    }
    assert_eq!(seen, 8);
}

/// Both lists say whether a personal schedule is in use, and only one in use has a next time.
#[tokio::test]
async fn a_schedule_shows_its_consent_and_a_next_time_only_in_use() {
    let h = every_minute(MissedPolicy::Skip).await;
    let shown = async || {
        let listed = h.f.runs.schedules(SchedulesQuery {
            owner: Some(RunOwner::Personal),
            project_id: None,
        });
        let item = listed.await.expect("schedules").items.remove(0);
        let overview = h.f.runs.overview(OverviewQuery {
            scope: OverviewScope::Unlinked,
            text: None,
            kinds: vec![OverviewGroup::Schedule],
            states: vec![],
            cursor: None,
        });
        let row = overview.await.expect("overview").rows.remove(0);
        let row = row.schedule.expect("schedule row");
        assert_eq!(row.consent, item.consent);
        assert_eq!(row.next_ms.is_some(), item.next.is_some());
        (item.consent.expect("personal"), item.next.is_some())
    };
    assert_eq!(shown().await, (ScheduleUse::Off, false));
    confirm(&h.f, "daily", BASE).await;
    assert_eq!(shown().await, (ScheduleUse::On, true));
    save(&h.f, step(&h.f, "first", "echo b", &[])).await;
    assert_eq!(shown().await, (ScheduleUse::Changed, false));
}

#[path = "consent_review_tests.rs"]
mod review;
