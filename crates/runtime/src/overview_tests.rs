//! The rows of `runtime.overview`. Pages and filters are in
//! `overview_page_tests.rs`, slow and broken projects in `overview_read_tests.rs`.
use crate::{run_store::StoredRun, service_tests::Fixture, *};
use devbox_projects::AddProject;

/// A registered project whose folder, and so name, is `name`.
pub(crate) async fn add(f: &Fixture, name: &str) -> String {
    let path = f.root.path().join(name);
    std::fs::create_dir(&path).expect("owned project");
    f.projects
        .add(AddProject {
            path: path.display().to_string(),
        })
        .await
        .expect("register")
        .id
}

pub(crate) fn configure(f: &Fixture, name: &str, text: &str) {
    let folder = f.root.path().join(name).join(".devbox");
    std::fs::create_dir_all(&folder).expect("owned folder");
    std::fs::write(folder.join("devbox.toml"), text).expect("owned config");
}

pub(crate) fn task(id: &str) -> RunDef {
    RunDef::Task(TaskDef {
        id: id.into(),
        command: "true".into(),
        ..Default::default()
    })
}

pub(crate) fn service(id: &str) -> RunDef {
    RunDef::Service(ServiceDef {
        id: id.into(),
        command: "true".into(),
        ..Default::default()
    })
}

pub(crate) fn schedule(id: &str, task: &str) -> RunDef {
    RunDef::Schedule(ScheduleDef {
        id: id.into(),
        task: task.into(),
        cron: "0 3 * * *".into(),
        ..Default::default()
    })
}

/// Definitions kept on this PC.
pub(crate) async fn define(f: &Fixture, project: &str, defs: Vec<RunDef>) {
    let project = project.to_owned();
    f.db.write(move |tx| {
        for def in &defs {
            crate::store::define(tx, &crate::RunOwner::of(Some(&project)), def)?;
        }
        Ok(())
    })
    .await
    .expect("stored definitions");
}

pub(crate) fn stored(
    id: &str,
    project: &str,
    definition: &str,
    started_ms: u64,
    kind: RunKind,
    state: RunState,
) -> StoredRun {
    StoredRun {
        source_cwd: None,
        secret_definition: None,
        windows: None,
        run: Run {
            id: id.into(),
            project_id: Some(project.into()),
            def_id: definition.into(),
            kind,
            state,
            exit: None,
            started_ms,
            ended_ms: None,
            restarts: 0,
            unit: format!("devbox-{id}.service"),
            ready: false,
            pid: None,
            port: None,
            attempt_id: None,
            graph_fingerprint: None,
            agent_id: None,
            windows: None,
        },
        schedule: None,
        restart: RestartPolicy::No,
        start_limit: None,
        worktree: None,
        start_limit_notified: false,
    }
}

pub(crate) async fn put(f: &Fixture, rows: Vec<StoredRun>) {
    f.db.write(move |tx| {
        for row in &rows {
            crate::run_store::put(tx, row)?;
        }
        Ok(())
    })
    .await
    .expect("stored runs");
}

pub(crate) async fn claim(
    f: &Fixture,
    project: &str,
    id: &str,
    at: i64,
    result: ScheduleOutcome,
    run: &str,
) {
    let (project, id, run) = (project.to_owned(), id.to_owned(), run.to_owned());
    let result = serde_json::to_string(&result).expect("outcome");
    f.db.write(move |tx| {
        tx.execute(
            "INSERT INTO runtime_schedule_claims(owner,project_id,schedule_id,at_ms,task,result,run_id) VALUES('project:'||?1,?1,?2,?3,'t',?4,?5)",
            rusqlite::params![project, id, at, result, run],
        )?;
        Ok(())
    })
    .await
    .expect("stored claim");
}

pub(crate) fn all() -> OverviewQuery {
    OverviewQuery {
        scope: OverviewScope::All,
        text: None,
        kinds: vec![],
        states: vec![],
        cursor: None,
    }
}

pub(crate) async fn ask(f: &Fixture, query: OverviewQuery) -> Overview {
    f.runs.overview(query).await.expect("overview")
}

pub(crate) fn row<'a>(overview: &'a Overview, id: &str) -> &'a OverviewRow {
    overview
        .rows
        .iter()
        .find(|row| row.id == id)
        .expect("a row with that ID")
}

pub(crate) fn ids(overview: &Overview) -> Vec<&str> {
    overview.rows.iter().map(|row| row.id.as_str()).collect()
}

fn run_ids(row: &OverviewRow) -> Vec<&str> {
    row.run
        .iter()
        .chain(&row.others)
        .map(|entry| entry.run.id.as_str())
        .collect()
}

#[tokio::test]
async fn an_old_live_service_stays_behind_two_hundred_finished_tasks() {
    let f = Fixture::new().await;
    define(&f, &f.project, vec![service("web"), task("build")]).await;
    let mut rows = vec![stored(
        "old",
        &f.project,
        "web",
        1,
        RunKind::Service,
        RunState::Running,
    )];
    rows.extend((0..200).map(|n| {
        let id = format!("done-{n:03}");
        stored(
            &id,
            &f.project,
            "build",
            10 + n,
            RunKind::Task,
            RunState::Exited,
        )
    }));
    put(&f, rows).await;

    let overview = ask(&f, all()).await;
    assert_eq!(ids(&overview), ["web", "build"]);
    assert_eq!(run_ids(row(&overview, "web")), ["old"]);
    assert_eq!(run_ids(row(&overview, "build")), ["done-199"]);
}

#[tokio::test]
async fn every_live_run_is_listed_once() {
    let f = Fixture::new().await;
    let broken = add(&f, "broken").await;
    configure(&f, "broken", "not toml [");
    define(&f, &f.project, vec![service("web"), task("many")]).await;
    let run = |id: &str, project: &str, definition: &str, started, kind| {
        stored(id, project, definition, started, kind, RunState::Running)
    };
    put(
        &f,
        vec![
            run("web-1", &f.project, "web", 1, RunKind::Service),
            run("web-2", &f.project, "web", 2, RunKind::Service),
            run("web-3", &f.project, "web", 3, RunKind::Service),
            run("gone-1", &f.project, "removed", 4, RunKind::Service),
            run("gone-2", &f.project, "removed", 5, RunKind::Task),
            run("test-1", &f.project, "[agent] test", 6, RunKind::AgentTest),
            run("unread-1", &broken, "api", 7, RunKind::Scheduled),
        ],
    )
    .await;

    let overview = ask(&f, all()).await;
    let mut listed: Vec<_> = overview.rows.iter().flat_map(run_ids).collect();
    listed.sort();
    assert_eq!(
        listed,
        [
            "gone-1", "gone-2", "test-1", "unread-1", "web-1", "web-2", "web-3"
        ]
    );
    let web = row(&overview, "web");
    assert_eq!(run_ids(web), ["web-3", "web-2", "web-1"]);
    assert_eq!(web.other_count, 2);
    for id in ["removed", "[agent] test"] {
        let gone = row(&overview, id);
        assert_eq!(gone.group, OverviewGroup::NoDefinition);
        assert_eq!(gone.definition, DefinitionState::Gone);
    }
    let unread = row(&overview, "api");
    assert_eq!(unread.group, OverviewGroup::Task);
    assert_eq!(unread.definition, DefinitionState::Unknown);

    put(
        &f,
        (0..25)
            .map(|n| {
                run(
                    &format!("many-{n:02}"),
                    &f.project,
                    "many",
                    100 + n,
                    RunKind::Task,
                )
            })
            .collect(),
    )
    .await;
    let overview = ask(&f, all()).await;
    let many = row(&overview, "many");
    assert_eq!(many.run.as_ref().expect("live").run.id, "many-24");
    assert_eq!(many.others.len(), 20);
    assert_eq!(many.others[0].run.id, "many-23");
    assert_eq!(many.other_count, 24);
}

#[tokio::test]
async fn an_answer_carries_no_command_environment_or_outside_path() {
    let f = Fixture::new().await;
    let outside = tempfile::tempdir().expect("owned folder");
    let outside = outside.path().to_str().expect("UTF-8").to_owned();
    let project = f.root.path().join("repo").display().to_string();
    define(
        &f,
        &f.project,
        vec![RunDef::Task(TaskDef {
            id: "build".into(),
            command: "echo do-not-show".into(),
            cwd: Some(outside.clone()),
            env: [("TOKEN".to_owned(), "hidden-value".to_owned())].into(),
            secrets: vec!["HIDDEN_NAME".into()],
            ..Default::default()
        })],
    )
    .await;
    let run = |id: &str, started, cwd: Option<String>, worktree: Option<&str>| {
        let mut run = stored(
            id,
            &f.project,
            "build",
            started,
            RunKind::Task,
            RunState::Running,
        );
        run.source_cwd = cwd;
        run.worktree = worktree.map(Into::into);
        run
    };
    let agent = format!("{outside}/agent-folder");
    let mut windows = run("windows", 6, Some(format!("{project}/win")), None);
    windows.run.windows = Some(WindowsRun {
        directory: r"C:\Users\someone\copy".into(),
        notice: "notice".into(),
    });
    put(
        &f,
        vec![
            run("inside", 1, Some(format!("{project}/web")), None),
            run("agent", 2, Some(agent), Some("agent-1")),
            run("outside", 3, Some(outside.clone()), None),
            // `main` is the project folder, never an agent's.
            run("main", 4, Some(outside.clone()), Some("main")),
            run("old", 5, None, None),
            windows,
        ],
    )
    .await;

    let overview = ask(&f, all()).await;
    let answer = serde_json::to_string(&overview).expect("answer");
    for hidden in [
        "do-not-show",
        "hidden-value",
        "HIDDEN_NAME",
        "someone",
        outside.as_str(),
    ] {
        assert!(!answer.contains(hidden), "{hidden} is in the answer");
    }
    let build = row(&overview, "build");
    let folders: std::collections::HashMap<_, _> = build
        .run
        .iter()
        .chain(&build.others)
        .map(|entry| (entry.run.id.as_str(), entry.folder.clone()))
        .collect();
    assert_eq!(
        folders["inside"],
        Some(RunFolder::Project {
            path: format!("{project}/web")
        })
    );
    assert_eq!(
        folders["agent"],
        Some(RunFolder::Agent {
            id: "agent-1".into()
        })
    );
    assert_eq!(folders["outside"], Some(RunFolder::Outside));
    assert_eq!(folders["main"], Some(RunFolder::Outside));
    assert_eq!(folders["old"], None);
    assert_eq!(folders["windows"], None);
}

#[tokio::test]
async fn a_schedule_shows_its_next_time_and_last_run() {
    let f = Fixture::new().await;
    let toml = "[[task]]\nid='t'\ncommand='true'\n[[schedule]]\nid='nightly'\ntask='t'\ncron='0 3 * * *'\n";
    f.write(toml);
    claim(
        &f,
        &f.project,
        "nightly",
        1_000,
        ScheduleOutcome::Succeeded,
        "r1",
    )
    .await;

    let read = ask(&f, all()).await;
    let nightly = row(&read, "nightly");
    assert!(nightly.run.is_none());
    assert_eq!(
        nightly.definition,
        DefinitionState::Known {
            source: DefinitionSource::ProjectFile,
            needs_approval: true
        }
    );
    let status = nightly.schedule.as_ref().expect("schedule");
    assert_eq!(
        (status.task.as_str(), status.cron.as_str()),
        ("t", "0 3 * * *")
    );
    assert!(status.next_ms.expect("next") > read.read_ms);
    let last = status.last.as_ref().expect("last");
    assert_eq!(
        (last.at_ms, last.result, last.run_id.as_deref()),
        (1_000, ScheduleOutcome::Succeeded, Some("r1"))
    );

    f.write("not toml [");
    let broken = ask(&f, all()).await;
    let status = row(&broken, "nightly").schedule.as_ref().expect("kept");
    assert_eq!(status.next_ms, None);
    assert!(status.last.is_some());

    f.write(toml);
    let fixed = ask(&f, all()).await;
    assert!(
        row(&fixed, "nightly")
            .schedule
            .as_ref()
            .expect("back")
            .next_ms
            .is_some()
    );
}

#[tokio::test]
async fn rows_sort_by_owner_definition_and_run() {
    let f = Fixture::new().await;
    let upper = add(&f, "Alpha").await;
    let lower = add(&f, "beta").await;
    for project in [&f.project, &upper, &lower] {
        define(&f, project, vec![task("b"), task("a"), service("z")]).await;
    }
    put(
        &f,
        ["r2", "r1"]
            .map(|id| stored(id, &upper, "gone", 1, RunKind::Task, RunState::Running))
            .into(),
    )
    .await;

    let overview = ask(&f, all()).await;
    let order: Vec<_> = overview
        .rows
        .iter()
        .map(|row| {
            let RunOwner::Project { id } = &row.owner else {
                panic!("a project's row");
            };
            let run = row.run.as_ref().map(|entry| entry.run.id.as_str());
            (row.group, id.as_str(), row.id.as_str(), run)
        })
        .collect();
    use OverviewGroup::{NoDefinition, Service, Task};
    let mut expected = Vec::new();
    for project in [&upper, &lower, &f.project] {
        expected.push((Service, project.as_str(), "z", None));
    }
    for project in [&upper, &lower, &f.project] {
        expected.push((Task, project.as_str(), "a", None));
        expected.push((Task, project.as_str(), "b", None));
    }
    expected.push((NoDefinition, upper.as_str(), "gone", Some("r1")));
    expected.push((NoDefinition, upper.as_str(), "gone", Some("r2")));
    assert_eq!(order, expected);

    let one = OverviewQuery {
        scope: OverviewScope::Project { id: lower.clone() },
        ..all()
    };
    assert_eq!(ids(&ask(&f, one).await), ["z", "a", "b"]);
    let unlinked = OverviewQuery {
        scope: OverviewScope::Unlinked,
        ..all()
    };
    assert!(ask(&f, unlinked).await.rows.is_empty());
}

#[tokio::test]
async fn a_shadowed_definition_is_not_a_row() {
    let f = Fixture::new().await;
    define(&f, &f.project, vec![service("web")]).await;
    f.write("[[service]]\nid='web'\ncommand='true'\n");
    let overview = ask(&f, all()).await;
    assert_eq!(ids(&overview), ["web"]);
    assert_eq!(
        overview.rows[0].definition,
        DefinitionState::Known {
            source: DefinitionSource::ProjectFile,
            needs_approval: true
        }
    );
}

#[tokio::test]
async fn a_schedule_of_the_project_file_needs_approval_on_a_local_task() {
    let f = Fixture::new().await;
    define(&f, &f.project, vec![task("t"), schedule("local", "t")]).await;
    f.write("[[schedule]]\nid='filed'\ntask='t'\ncron='0 3 * * *'\n");

    let overview = ask(&f, all()).await;
    let needs = |id| match &row(&overview, id).definition {
        DefinitionState::Known { needs_approval, .. } => *needs_approval,
        other => panic!("{other:?}"),
    };
    // The scheduler refuses it: the schedule itself comes from the project file.
    assert!(needs("filed"));
    assert!(!needs("local"));
    assert!(!needs("t"));
}

#[tokio::test]
async fn review_overview_does_not_rebuild_the_graph_per_definition() {
    let f = Fixture::new().await;
    define(
        &f,
        &f.project,
        (0..40).map(|n| task(&format!("task-{n}"))).collect(),
    )
    .await;
    crate::defs::ORDER_CALLS.set(0);
    assert_eq!(ids(&ask(&f, all()).await).len(), 40);
    assert_eq!(crate::defs::ORDER_CALLS.get(), 0);
}
