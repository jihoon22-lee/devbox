//! Broken, slow and silent projects in `runtime.overview`.
use crate::{
    overview_tests::{add, all, ask, configure, define, put, schedule, stored, task},
    service_tests::Fixture,
    *,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::watch;

/// Only catches a call that waits for a silent folder forever: a loaded machine
/// misses a close bound. What was read says the rest.
const HANG: Duration = Duration::from_secs(10);

/// Holds, delays and counts the reads, after each has read its definitions.
struct Gate {
    held: watch::Sender<BTreeSet<String>>,
    reads: Mutex<BTreeMap<String, u32>>,
}
impl Gate {
    fn install(f: &Fixture, delay: Duration) -> Arc<Self> {
        let gate = Arc::new(Self {
            held: watch::Sender::new(BTreeSet::new()),
            reads: Mutex::default(),
        });
        let hooked = gate.clone();
        f.runs.hook_reads(Arc::new(move |project: String| {
            let gate = hooked.clone();
            Box::pin(async move {
                *gate
                    .reads
                    .lock()
                    .expect("reads")
                    .entry(project.clone())
                    .or_default() += 1;
                tokio::time::sleep(delay).await;
                let mut held = gate.held.subscribe();
                let _ = held.wait_for(|held| !held.contains(&project)).await;
            })
        }));
        gate
    }
    fn hold(&self, projects: &[String]) {
        self.held.send_replace(projects.iter().cloned().collect());
    }
    fn release(&self) {
        self.held.send_replace(BTreeSet::new());
    }
    fn reads(&self, project: &str) -> u32 {
        *self.reads.lock().expect("reads").get(project).unwrap_or(&0)
    }
}

fn owner(project: &str) -> RunOwner {
    RunOwner::Project { id: project.into() }
}

fn rows_of<'a>(overview: &'a Overview, project: &str) -> Vec<&'a OverviewRow> {
    let owner = owner(project);
    overview
        .rows
        .iter()
        .filter(|row| row.owner == owner)
        .collect()
}

fn unavailable(overview: &Overview) -> BTreeMap<String, UnavailableReason> {
    overview
        .unavailable
        .iter()
        .map(|entry| {
            let RunOwner::Project { id } = &entry.owner else {
                panic!("a project's entry");
            };
            (id.clone(), entry.reason.clone())
        })
        .collect()
}

/// Projects `p00`.. in name order, each with a task and a schedule.
async fn many(f: &Fixture, count: usize) -> Vec<String> {
    f.projects
        .remove(devbox_projects::RemoveProject {
            id: f.project.clone(),
        })
        .await
        .expect("only the numbered projects");
    let mut projects = Vec::new();
    for n in 0..count {
        let project = add(f, &format!("p{n:02}")).await;
        define(f, &project, vec![task("t"), schedule("nightly", "t")]).await;
        projects.push(project);
    }
    projects
}

/// Collects every event field, to prove what is not logged.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<String>>);
impl tracing::Subscriber for Log {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        struct Fields<'a>(&'a mut String);
        impl tracing::field::Visit for Fields<'_> {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                use std::fmt::Write;
                let _ = writeln!(self.0, "{field}={value:?}");
            }
        }
        event.record(&mut Fields(&mut self.0.lock().expect("log")));
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

#[tokio::test]
async fn one_broken_project_does_not_hide_the_others() {
    let log = Log::default();
    let _capture = tracing::subscriber::set_default(log.clone());
    let f = Fixture::new().await;
    let missing = add(&f, "missing").await;
    let toml = add(&f, "toml").await;
    let definition = add(&f, "wrong").await;
    define(&f, &f.project, vec![task("a"), task("b")]).await;
    std::fs::remove_dir(f.root.path().join("missing")).expect("owned folder");
    configure(&f, "toml", "not toml [");
    configure(&f, "wrong", "[[service]]\nid='web'\ncommand=' '\n");

    let overview = ask(&f, all()).await;
    assert_eq!(rows_of(&overview, &f.project).len(), 2);
    let reasons = unavailable(&overview);
    assert_eq!(reasons.len(), 3);
    assert_eq!(reasons[&missing], UnavailableReason::Folder);
    assert_eq!(reasons[&toml], UnavailableReason::Config);
    assert_eq!(
        reasons[&definition],
        UnavailableReason::Definition {
            id: "web".into(),
            reason: "command is empty".into()
        }
    );
    assert!(
        overview
            .unavailable
            .iter()
            .all(|e| e.last_read_ms.is_none())
    );
    let log = log.0.lock().expect("log").clone();
    assert!(log.contains(&toml), "the unread projects are logged: {log}");
    assert!(!log.contains(f.root.path().to_str().expect("UTF-8")));
}

#[tokio::test]
async fn a_project_read_before_keeps_its_rows() {
    let f = Fixture::new().await;
    f.write("[[service]]\nid='web'\ncommand='true'\n[[task]]\nid='build'\ncommand='true'\n");
    let first = ask(&f, all()).await;
    assert_eq!(first.rows.len(), 2);
    f.write("not toml [");
    put(
        &f,
        vec![stored(
            "now",
            &f.project,
            "web",
            1,
            RunKind::Service,
            RunState::Running,
        )],
    )
    .await;

    let broken = ask(&f, all()).await;
    assert_eq!(broken.rows.len(), 2);
    assert_eq!(broken.unavailable[0].last_read_ms, Some(first.read_ms));
    assert_eq!(broken.rows[0].run.as_ref().expect("live").run.id, "now");

    f.write("[[service]]\nid='web'\ncommand='true'\n");
    let fixed = ask(&f, all()).await;
    assert!(fixed.unavailable.is_empty());
    assert_eq!(fixed.rows.len(), 1);
}

#[tokio::test]
async fn two_overviews_at_once_are_both_complete() {
    let f = Fixture::new().await;
    let projects = many(&f, 6).await;
    let gate = Gate::install(&f, Duration::from_millis(300));
    let (first, second) = tokio::join!(ask(&f, all()), ask(&f, all()));
    for overview in [&first, &second] {
        assert!(overview.unavailable.is_empty());
        assert_eq!(overview.rows.len(), 12);
    }
    let rows = |overview: &Overview| serde_json::to_value(&overview.rows).expect("rows");
    assert_eq!(rows(&first), rows(&second));
    for project in &projects {
        assert_eq!(gate.reads(project), 1);
    }
}

#[tokio::test]
async fn a_save_during_a_read_is_not_missed() {
    let f = Fixture::new().await;
    define(&f, &f.project, vec![task("first")]).await;
    let gate = Gate::install(&f, Duration::ZERO);
    gate.hold(std::slice::from_ref(&f.project));
    let call = || {
        let runs = f.runs.clone();
        tokio::spawn(async move { runs.overview(all()).await.expect("overview") })
    };
    let first = call();
    let deadline = Instant::now() + Duration::from_secs(5);
    while gate.reads(&f.project) == 0 {
        assert!(Instant::now() < deadline, "the first call reads");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // Let the held read pass the definitions before the save.
    tokio::time::sleep(Duration::from_millis(50)).await;
    f.define("saved", "true", SaveTo::ThisPc).await;
    let second = call();
    let third = call();
    tokio::time::sleep(Duration::from_millis(100)).await;
    gate.release();

    first.await.expect("first");
    for later in [second, third] {
        let overview = later.await.expect("later");
        assert!(overview.rows.iter().any(|row| row.id == "saved"));
    }
    assert_eq!(gate.reads(&f.project), 2);
}

#[tokio::test]
async fn a_project_that_does_not_answer_is_cut_off_after_two_seconds() {
    let f = Fixture::new().await;
    let silent = add(&f, "silent").await;
    define(&f, &silent, vec![task("later")]).await;
    let gate = Gate::install(&f, Duration::ZERO);
    gate.hold(std::slice::from_ref(&silent));
    // Saving and listing hold this lock while they read the folder.
    let _lock = f.runs.owner_lock(&owner(&silent)).await;

    let started = Instant::now();
    let overview = ask(&f, all()).await;
    assert!(started.elapsed() >= Duration::from_secs(2));
    assert!(started.elapsed() < HANG);
    let reasons = unavailable(&overview);
    assert_eq!(reasons.len(), 1);
    assert_eq!(reasons[&silent], UnavailableReason::Timeout);

    let started = Instant::now();
    let again = ask(&f, all()).await;
    assert!(started.elapsed() < HANG);
    assert_eq!(unavailable(&again)[&silent], UnavailableReason::Timeout);
    assert_eq!(gate.reads(&silent), 1);

    gate.release();
    let released = ask(&f, all()).await;
    assert!(released.unavailable.is_empty());
    assert_eq!(rows_of(&released, &silent).len(), 1);
}

#[tokio::test]
async fn eight_silent_folders_do_not_hide_the_other_twelve() {
    let f = Fixture::new().await;
    let projects = many(&f, 20).await;
    let gate = Gate::install(&f, Duration::ZERO);
    gate.hold(&projects[..8]);

    let started = Instant::now();
    let first = ask(&f, all()).await;
    assert!(started.elapsed() < HANG);
    let reasons = unavailable(&first);
    assert_eq!(reasons.len(), 8);
    for project in &projects[..8] {
        assert_eq!(reasons[project], UnavailableReason::Timeout);
    }
    for project in &projects[8..] {
        assert_eq!(rows_of(&first, project).len(), 2);
    }

    let started = Instant::now();
    let second = ask(&f, all()).await;
    assert!(started.elapsed() < HANG);
    assert_eq!(second.unavailable.len(), 8);
}

#[tokio::test]
async fn a_project_whose_turn_never_came_is_not_called_slow() {
    let f = Fixture::new().await;
    let projects = many(&f, 30).await;
    let gate = Gate::install(&f, Duration::ZERO);
    let first = ask(&f, all()).await;
    assert!(first.unavailable.is_empty());
    gate.hold(&projects[..28]);

    let second = ask(&f, all()).await;
    for project in &projects[28..] {
        let entry = second
            .unavailable
            .iter()
            .find(|entry| entry.owner == owner(project))
            .expect("not reached");
        assert_eq!(entry.reason, UnavailableReason::NotReached);
        assert_eq!(entry.last_read_ms, Some(first.read_ms));
        let rows = rows_of(&second, project);
        assert_eq!(rows.len(), 2);
        let next = rows.iter().find_map(|row| row.schedule.as_ref());
        assert!(next.expect("schedule").next_ms.is_some());
    }

    let third = ask(&f, all()).await;
    let reasons = unavailable(&third);
    for project in &projects[28..] {
        assert!(!reasons.contains_key(project));
    }
}

#[tokio::test]
async fn a_call_with_an_older_list_does_not_forget_a_read_under_way() {
    let f = Fixture::new().await;
    define(&f, &f.project, vec![task("first")]).await;
    let gate = Gate::install(&f, Duration::ZERO);
    gate.hold(std::slice::from_ref(&f.project));
    let call = || {
        let runs = f.runs.clone();
        tokio::spawn(async move { runs.overview(all()).await.expect("overview") })
    };
    let first = call();
    let deadline = Instant::now() + Duration::from_secs(5);
    while gate.reads(&f.project) == 0 {
        assert!(Instant::now() < deadline, "the first call reads");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // A call that listed the projects before this one was added.
    f.runs.reads.keep(&[]);
    let second = call();
    while f.runs.reads.waiting() < 2 {
        assert!(Instant::now() < deadline, "the second call joins");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    gate.release();
    first.await.expect("first");
    second.await.expect("second");
    assert_eq!(gate.reads(&f.project), 1);
}

#[tokio::test]
async fn review_unreadable_personal_rows_hide_neither_projects_nor_errors() {
    let log = Log::default();
    let _capture = tracing::subscriber::set_default(log.clone());
    let f = Fixture::new().await;
    define(&f, &f.project, vec![task("readable")]).await;
    f.db.write(|tx| {
        tx.execute(
            "INSERT INTO runtime_definitions(owner,id,body) VALUES('personal','bad',?1)",
            [r#"{"kind":"PRIVATE_SENTINEL"}"#],
        )
    })
    .await
    .expect("damaged row");
    let error = f.runs.local(&RunOwner::Personal).await.expect_err("closed");
    tracing::warn!(?error, "read failed");
    let result = f.runs.overview(all()).await;
    let run =
        f.db.read(|tx| {
            tx.query_row(
                "SELECT ?1 AS body, 'bad' AS id, NULL AS project_id, 'personal' AS owner",
                [r#"{"restart":"PRIVATE_SENTINEL"}"#],
                |row| crate::run_store::decode(tx, row),
            )
        })
        .await
        .expect("isolate damaged run");
    assert!(run.is_none());
    assert!(!log.0.lock().expect("log").contains("PRIVATE_SENTINEL"));
    let list = result.expect("rest of overview");
    assert_eq!(rows_of(&list, &f.project).len(), 1);
    assert_eq!(list.unavailable.len(), 1);
    assert_eq!(list.unavailable[0].owner, RunOwner::Personal);
    let start = StartRun {
        owner: Some(RunOwner::Personal),
        project_id: None,
        id: "bad".into(),
        worktree: None,
    };
    assert!(f.runs.authorize_run_graph(&start).await.is_err());
}
