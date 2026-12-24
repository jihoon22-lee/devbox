//! A schedule runs at most once: after a kill at every step, an orderly stop and a clock jump.
use super::*;
use crate::{
    exit_record::{ExitRecord, ExitSource, ExitStore, Exited},
    fake_manager_test_support::{FAKE_MANAGER, in_a_fake_manager},
    personal_run_tests::{fixture, folder, save},
    run_store::StoredRun,
    scheduler::start_runner,
    watch::WatchHandle,
};
use std::{path::Path, sync::atomic::AtomicUsize, time::Duration};
use tokio_util::sync::CancellationToken;

const MINUTE: i64 = 60_000;
/// BASE is 08:00 UTC.
const NOON: i64 = BASE + 4 * 60 * MINUTE;
const AT_NOON: &str = "0 12 * * *";

async fn define(f: &Fixture, owner: RunOwner, def: RunDef) {
    f.runs
        .define(DefineRun {
            owner: Some(owner),
            project_id: None,
            def,
            save_to: SaveTo::ThisPc,
            expected: None,
        })
        .await
        .expect("definition");
}

/// The project and this PC have the same schedule of a task of the same name.
async fn both_owners(cron: &str, missed: MissedPolicy) -> Fixture {
    let f = fixture().await;
    f.define("task", "true", SaveTo::ThisPc).await;
    save(&f, "task", &folder(&f, "work"), &[]).await;
    define_schedule(&f, cron, missed).await;
    let schedule = RunDef::Schedule(ScheduleDef {
        id: "daily".into(),
        task: "task".into(),
        cron: cron.into(),
        tz: Some("UTC".into()),
        missed,
    });
    define(&f, RunOwner::Personal, schedule).await;
    f
}

/// Another daemon on the same database and data folder.
fn daemon(f: &Fixture) -> Arc<RuntimeService> {
    let config = f.runs.execution().expect("configured").clone();
    Arc::new(
        RuntimeService::new(f.db.clone(), f.hub.clone(), f.projects.clone()).with_execution(config),
    )
}

/// Every claim, a personal one first: whose, for when and what became of it.
async fn claims(f: &Fixture) -> Vec<(String, i64, ScheduleOutcome)> {
    f.db.read(|tx| {
        tx.prepare("SELECT owner,at_ms,result FROM runtime_schedule_claims ORDER BY at_ms,owner")?
            .query_map([], |row| {
                let result: String = row.get(2)?;
                let result = serde_json::from_str(&result).expect("outcome");
                Ok((row.get(0)?, row.get(1)?, result))
            })?
            .collect()
    })
    .await
    .expect("claims")
}

fn for_both(f: &Fixture, at: i64, outcome: ScheduleOutcome) -> Vec<(String, i64, ScheduleOutcome)> {
    [RunOwner::Personal, RunOwner::of(Some(&f.project))]
        .map(|owner| (owner.key(), at, outcome))
        .into()
}

async fn rows(f: &Fixture) -> Vec<Run> {
    f.runs
        .runs(RunsQuery {
            limit: 100,
            ..Default::default()
        })
        .await
        .expect("runs")
        .items
}

/// What was raised so far, without waiting.
async fn raised(alerts: &mut devbox_core::HubReceiver) -> usize {
    let mut count = 0;
    loop {
        tokio::select! {
            biased;
            alert = alerts.recv() => { alert.expect("open hub"); count += 1 }
            _ = std::future::ready(()) => return count,
        }
    }
}

/// Waits by the clock of the PC, which no test stops.
async fn until(what: &str, mut met: impl AsyncFnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !met().await {
        assert!(std::time::Instant::now() < deadline, "never: {what}");
        tokio::task::yield_now().await;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Killed {
    BeforeTheClaim,
    AfterTheClaim,
    AnEarlierStep,
    BeforeTheUnit,
    AfterTheExit,
    AfterItsUnit,
    WithThePc,
}

fn record(runs: &RuntimeService, run: &str) -> ExitStore {
    let paths = &runs.execution().expect("configured").paths;
    ExitStore::new(&paths.data_dir.join("runs"), run).expect("record")
}

/// What the start of a scheduled run has written when the daemon is killed there.
async fn written(runs: &RuntimeService, graph: &PreparedGraph, killed: Killed) {
    if killed == Killed::AfterTheClaim {
        return;
    }
    let mut run = fake_run(graph, RunState::Starting);
    let unit = launch::unit_name(&run.id, &runs.execution().expect("configured").paths);
    run.unit = unit.clone();
    let earlier = killed == Killed::AnEarlierStep;
    if earlier {
        run.def_id = "earlier".into();
        run.kind = RunKind::Task;
    }
    let store = record(runs, &run.id);
    runs.save_starting_run(&StoredRun {
        source_cwd: None,
        run,
        secret_definition: None,
        windows: None,
        schedule: graph.schedule.clone().filter(|_| !earlier),
        restart: RestartPolicy::No,
        start_limit: None,
        worktree: None,
        start_limit_notified: false,
    })
    .await
    .expect("row");
    if killed != Killed::BeforeTheUnit && !earlier {
        store.begin("attempt").expect("start marker");
    }
    if killed == Killed::AfterItsUnit {
        let units = std::env::var_os(FAKE_MANAGER).expect("user manager");
        std::fs::write(Path::new(&units).join(&unit), "ended").expect("unit");
    }
    if killed == Killed::AfterTheExit {
        store.finish(&ended(0)).expect("exit record");
    }
}

fn ended(code: i32) -> ExitRecord {
    ExitRecord {
        attempt_id: "attempt".into(),
        code: Some(code),
        signal: None,
        ended_ms: BASE as u64 + 1,
        by: ExitSource::Wrapper,
        service_result: None,
    }
}

/// A daemon whose schedules are due at noon and which is killed there or before.
async fn killed_at_noon(f: &Fixture, now: &Arc<AtomicI64>, killed: Killed) {
    let clock = now.clone();
    let runs = f.runs.clone();
    let there = Arc::new(AtomicUsize::new(0));
    let reached = there.clone();
    let scheduler = test_scheduler(
        f.runs.clone(),
        Arc::new(move || clock.load(Ordering::SeqCst)),
        Arc::new(move |graph| {
            let (runs, reached) = (runs.clone(), reached.clone());
            Box::pin(async move {
                written(&runs, &graph, killed).await;
                reached.fetch_add(1, Ordering::SeqCst);
                std::future::pending().await
            })
        }),
    );
    scheduler.tick(true).await.expect("baseline");
    if killed != Killed::BeforeTheClaim {
        now.store(NOON, Ordering::SeqCst);
        scheduler.tick(false).await.expect("due");
        until("both runs are on their way", async || {
            there.load(Ordering::SeqCst) == 2
        })
        .await;
    }
    scheduler.stop().await;
}

#[tokio::test]
async fn each_stop_leaves_at_most_one_run() {
    if !in_a_fake_manager(module_path!(), "each_stop_leaves_at_most_one_run") {
        return;
    }
    use ScheduleOutcome::*;
    for missed in [MissedPolicy::Skip, MissedPolicy::RunOnce] {
        let late = match missed {
            MissedPolicy::Skip => (0, SkippedMissed),
            MissedPolicy::RunOnce => (1, Running),
        };
        for (killed, (again, outcome), row) in [
            (Killed::BeforeTheClaim, late, None),
            (Killed::AfterTheClaim, (0, Unknown), None),
            (Killed::AnEarlierStep, (0, Unknown), Some(RunState::Failed)),
            (Killed::BeforeTheUnit, (0, Failed), Some(RunState::Failed)),
            (Killed::AfterTheExit, (0, Succeeded), Some(RunState::Exited)),
            (Killed::AfterItsUnit, (0, Failed), Some(RunState::Failed)),
            (Killed::WithThePc, (0, Unknown), Some(RunState::Failed)),
        ] {
            let case = format!("{missed:?} {killed:?}");
            let mut f = both_owners(AT_NOON, missed).await;
            let now = Arc::new(AtomicI64::new(BASE));
            killed_at_noon(&f, &now, killed).await;
            let mut alerts = f.hub.subscribe("notify.raised");

            now.store(NOON + 120 * MINUTE, Ordering::SeqCst);
            f.runs = daemon(&f);
            f.runs.initialize_runs().await.expect("reconciled");
            let started = Arc::new(Mutex::new(vec![]));
            let scheduler = make_scheduler(&f, now.clone(), started.clone());
            scheduler.tick(true).await.expect("startup");
            scheduler.tick(false).await.expect("afterwards");
            scheduler.drain().await;

            let count = started.lock().expect("starts").len();
            assert_eq!(count, 2 * again, "{case}");
            assert_eq!(claims(&f).await, for_both(&f, NOON, outcome), "{case}");
            let states: Vec<_> = rows(&f).await.iter().map(|run| run.state).collect();
            assert_eq!(
                states,
                vec![row; 2].into_iter().flatten().collect::<Vec<_>>()
            );
            // A result nobody knows is no failure to report.
            let failures = if outcome == Failed { 2 } else { 0 };
            assert_eq!(raised(&mut alerts).await, failures, "{case}");
            f.runs.shutdown().await;
        }
    }
}

/// Schedules by the clock of the test and starts for real, as the daemon does.
async fn launch_schedules(f: &Fixture, now: &Arc<AtomicI64>) {
    let clock = now.clone();
    let scheduler = test_scheduler(
        f.runs.clone(),
        Arc::new(move || clock.load(Ordering::SeqCst)),
        start_runner(f.runs.clone()),
    );
    let handle = scheduler.start().await.expect("schedules");
    *f.runs.scheduler.lock().await = Some(handle);
}

/// The project's schedule of `task` comes due under a running daemon.
async fn due(f: &Fixture, now: &Arc<AtomicI64>) {
    define_schedule(f, AT_NOON, MissedPolicy::RunOnce).await;
    launch_schedules(f, now).await;
    now.store(NOON, Ordering::SeqCst);
    f.runs.changed(&RunOwner::of(Some(&f.project)), f.db.rev());
}

async fn outcomes(f: &Fixture) -> Vec<ScheduleOutcome> {
    claims(f).await.into_iter().map(|claim| claim.2).collect()
}

/// The states of the runs of one definition.
async fn states(f: &Fixture, id: &str) -> Vec<RunState> {
    let runs = rows(f).await.into_iter();
    runs.filter(|run| run.def_id == id)
        .map(|run| run.state)
        .collect()
}

#[tokio::test]
async fn an_orderly_stop_is_not_a_failure() {
    if !in_a_fake_manager(module_path!(), "an_orderly_stop_is_not_a_failure") {
        return;
    }
    let task = |dependency: &str| {
        RunDef::Task(TaskDef {
            id: "task".into(),
            command: "true".into(),
            depends_on: vec![dependency.into()],
            ..Default::default()
        })
    };
    let mut f = fixture().await;
    let project = RunOwner::of(Some(&f.project));
    let database = RunDef::Service(ServiceDef {
        id: "database".into(),
        command: "serve".into(),
        // Nothing listens there, so it never gets ready.
        ports_hint: vec![1],
        ready_timeout_sec: 600,
        ..Default::default()
    });
    define(&f, project.clone(), database).await;
    define(&f, project.clone(), task("database")).await;
    let mut alerts = f.hub.subscribe("notify.raised");
    let now = Arc::new(AtomicI64::new(BASE));
    due(&f, &now).await;
    until("the database runs", async || {
        states(&f, "database").await == [RunState::Running]
    })
    .await;
    f.runs.begin_shutdown();
    // The daemon ends its connections in between; the waiting start ends meanwhile.
    tokio::time::sleep(Duration::from_millis(200)).await;
    f.runs.shutdown().await;
    assert_eq!(outcomes(&f).await, [ScheduleOutcome::Claimed]);

    f.runs = daemon(&f);
    f.runs.initialize_runs().await.expect("reconciled");
    launch_schedules(&f, &now).await;
    assert_eq!(outcomes(&f).await, [ScheduleOutcome::Unknown]);
    assert_eq!(states(&f, "task").await, []);
    assert_eq!(states(&f, "database").await, [RunState::Running]);
    assert_eq!(raised(&mut alerts).await, 0);
    f.runs.shutdown().await;

    // A dependency that fails by itself is one.
    let f = fixture().await;
    f.define("broken", "exit 1", SaveTo::ThisPc).await;
    define(&f, RunOwner::of(Some(&f.project)), task("broken")).await;
    let mut alerts = f.hub.subscribe("notify.raised");
    due(&f, &Arc::new(AtomicI64::new(BASE))).await;
    until("the schedule fails", async || {
        outcomes(&f).await == [ScheduleOutcome::Failed]
    })
    .await;
    f.runs.shutdown().await;
    assert_eq!(states(&f, "task").await, []);
    assert_eq!(raised(&mut alerts).await, 1);

    // What comes due while the daemon stops is left to the next one.
    let next_day = Arc::new(AtomicI64::new(NOON + 24 * 60 * MINUTE));
    let scheduler = make_scheduler(&f, next_day, Arc::default());
    scheduler.tick(false).await.expect("while stopping");
    assert_eq!(outcomes(&f).await.len(), 1);
}

#[tokio::test]
async fn a_rerun_scheduled_run_does_not_keep_its_claim_open() {
    if !in_a_fake_manager(
        module_path!(),
        "a_rerun_scheduled_run_does_not_keep_its_claim_open",
    ) {
        return;
    }
    let mut f = fixture().await;
    f.define("task", "serve", SaveTo::ThisPc).await;
    due(&f, &Arc::new(AtomicI64::new(BASE))).await;
    until("the scheduled run runs", async || {
        states(&f, "task").await == [RunState::Running]
            && outcomes(&f).await == [ScheduleOutcome::Running]
    })
    .await;
    let run_id = rows(&f).await.remove(0).id;
    let rerun = f.runs.restart(RunId {
        run_id: run_id.clone(),
    });
    assert_eq!(rerun.await.expect("rerun").id, run_id);
    f.runs.shutdown().await;

    f.runs = daemon(&f);
    f.runs.initialize_runs().await.expect("reconciled");
    assert_eq!(outcomes(&f).await, [ScheduleOutcome::Unknown]);
    assert_eq!(states(&f, "task").await, [RunState::Running]);
    f.runs.shutdown().await;
}

#[tokio::test]
async fn an_unknown_result_is_final() {
    if !in_a_fake_manager(module_path!(), "an_unknown_result_is_final") {
        return;
    }
    let mut f = both_owners(AT_NOON, MissedPolicy::RunOnce).await;
    killed_at_noon(&f, &Arc::new(AtomicI64::new(BASE)), Killed::WithThePc).await;
    f.runs = daemon(&f);
    f.runs.initialize_runs().await.expect("reconciled");
    let unknown = for_both(&f, NOON, ScheduleOutcome::Unknown);
    assert_eq!(claims(&f).await, unknown);

    let mut alerts = f.hub.subscribe("notify.raised");
    for run in rows(&f).await {
        let store = record(&f.runs, &run.id);
        store.finish(&ended(7)).expect("a late exit record");
        let exited = f.runs.exited(Exited {
            run_id: run.id,
            attempt_id: "attempt".into(),
        });
        exited.await.expect("late report");
    }
    for run in rows(&f).await {
        assert_eq!(run.exit.expect("exit").code, Some(7));
    }
    assert_eq!(claims(&f).await, unknown);
    assert_eq!(raised(&mut alerts).await, 0);
    f.runs.shutdown().await;
}

/// A scheduler by a wall clock and a monotonic clock that only the test moves.
struct Clocks {
    f: Fixture,
    now: Arc<AtomicI64>,
    reads: Arc<AtomicUsize>,
    /// How many runs were started; each ends well once `ready` is cancelled.
    started: Arc<AtomicUsize>,
    ready: CancellationToken,
    handle: WatchHandle,
    _still: std::sync::mpsc::Sender<()>,
}
impl Clocks {
    async fn start(cron: &str, missed: MissedPolicy) -> Self {
        let f = both_owners(cron, missed).await;
        // tokio moves a paused clock on by itself unless a blocking task runs.
        let (_still, held) = std::sync::mpsc::channel::<()>();
        tokio::task::spawn_blocking(move || held.recv());
        tokio::time::pause();
        let now = Arc::new(AtomicI64::new(BASE));
        let (reads, started) = (Arc::<AtomicUsize>::default(), Arc::<AtomicUsize>::default());
        let ready = CancellationToken::new();
        let (clock, counted) = (now.clone(), reads.clone());
        let (starts, steps) = (started.clone(), ready.clone());
        let scheduler = test_scheduler(
            f.runs.clone(),
            Arc::new(move || {
                counted.fetch_add(1, Ordering::SeqCst);
                clock.load(Ordering::SeqCst)
            }),
            Arc::new(move |graph| {
                starts.fetch_add(1, Ordering::SeqCst);
                let steps = steps.clone();
                Box::pin(async move {
                    steps.cancelled().await;
                    Ok(fake_run(&graph, RunState::Exited))
                })
            }),
        );
        let handle = scheduler.start().await.expect("scheduler");
        let clocks = Self {
            f,
            now,
            reads,
            started,
            ready,
            handle,
            _still,
        };
        clocks.slept(1).await;
        clocks
    }
    /// Each scan reads the wall clock, and so does the loop before it sleeps again.
    async fn slept(&self, times: usize) {
        until("the scheduler sleeps", async || {
            self.reads.load(Ordering::SeqCst) >= 2 * times
        })
        .await;
    }
    /// The wall clock says `at`, and 60 seconds pass for the sleeping scheduler. Timers round
    /// up to a millisecond.
    async fn a_minute_after(&self, at: i64) {
        self.now.store(at, Ordering::SeqCst);
        tokio::time::advance(Duration::from_millis(60_001)).await;
    }
    /// One second passes while the scheduler sleeps. In a scan it would end the wait for a
    /// folder, which has a limit.
    async fn a_second(&self) {
        until("the scan ends", async || {
            self.reads.load(Ordering::SeqCst).is_multiple_of(2)
        })
        .await;
        tokio::time::advance(Duration::from_secs(1)).await;
    }
    /// Lets time pass until a whole scan has seen the wall clock at `at`. The first read may
    /// be that of a loop about to sleep.
    async fn scanned_at(&self, at: i64) {
        let before = self.reads.load(Ordering::SeqCst);
        self.now.store(at, Ordering::SeqCst);
        until("the scheduler looked again", async || {
            self.a_second().await;
            self.reads.load(Ordering::SeqCst) >= before + 3
        })
        .await;
    }
    async fn settled(&self, at: i64, outcome: ScheduleOutcome, starts: usize) {
        let expected = for_both(&self.f, at, outcome);
        until(&format!("{outcome:?}"), async || {
            claims(&self.f).await == expected
        })
        .await;
        assert_eq!(self.started.load(Ordering::SeqCst), starts);
    }
    async fn stop(self) {
        self.handle.stop().await;
        self.f.runs.shutdown().await;
        tokio::time::resume();
    }
}

#[tokio::test]
async fn a_clock_jump_follows_the_missed_policy() {
    for (missed, outcome, starts) in [
        (MissedPolicy::Skip, ScheduleOutcome::SkippedMissed, 0),
        (MissedPolicy::RunOnce, ScheduleOutcome::Succeeded, 2),
    ] {
        for readable in [true, false] {
            let clocks = Clocks::start(AT_NOON, missed).await;
            clocks.ready.cancel();
            let list = async |added: &'static str| {
                let sql = format!("UPDATE projects_projects SET added_ms={added}");
                let db = &clocks.f.db;
                db.write(move |tx| tx.execute_batch(&sql))
                    .await
                    .expect("projects");
            };
            if !readable {
                list("'unreadable'").await;
            }
            clocks.a_minute_after(BASE + 9 * 60 * MINUTE).await;
            if !readable {
                clocks.slept(2).await;
                list("0").await;
                until("the project is read again", async || {
                    clocks.a_second().await;
                    claims(&clocks.f).await.len() == 2
                })
                .await;
            }
            clocks.settled(NOON, outcome, starts).await;
            // Back before that time, and over it again as slowly as any other minute.
            for at in [BASE, NOON - 2 * MINUTE, NOON + 2 * MINUTE] {
                clocks.scanned_at(at).await;
            }
            clocks.settled(NOON, outcome, starts).await;
            clocks.stop().await;
        }
    }
    // Up to five minutes more than the scheduler slept are no outage.
    for ahead in [4, 6] {
        let clocks = Clocks::start("2 8 * * *", MissedPolicy::Skip).await;
        clocks.ready.cancel();
        clocks.a_minute_after(BASE + ahead * MINUTE).await;
        clocks
            .settled(BASE + 2 * MINUTE, ScheduleOutcome::Succeeded, 2)
            .await;
        clocks.stop().await;
    }
}

#[tokio::test]
async fn two_ticks_at_once_claim_once() {
    let f = both_owners(AT_NOON, MissedPolicy::Skip).await;
    let now = Arc::new(AtomicI64::new(BASE));
    let started = Arc::new(Mutex::new(vec![]));
    let [one, other] = [(); 2].map(|()| make_scheduler(&f, now.clone(), started.clone()));
    one.tick(true).await.expect("baseline");
    now.store(NOON, Ordering::SeqCst);
    let (first, second) = tokio::join!(one.tick(false), other.tick(false));
    first.expect("one tick");
    second.expect("the other tick");
    one.drain().await;
    other.drain().await;
    assert_eq!(started.lock().expect("starts").len(), 2, "one per owner");
    assert_eq!(
        claims(&f).await,
        for_both(&f, NOON, ScheduleOutcome::Running)
    );
}

#[tokio::test]
async fn a_waiting_dependency_is_not_called_unknown() {
    let clocks = Clocks::start(AT_NOON, MissedPolicy::Skip).await;
    let runs = &clocks.f.runs;
    runs.initialize_runs().await.expect("reconciled");
    let project = RunOwner::of(Some(&clocks.f.project));
    for owner in [&RunOwner::Personal, &project].into_iter().cycle().take(6) {
        runs.changed(owner, clocks.f.db.rev());
        clocks.scanned_at(NOON).await;
    }
    clocks.settled(NOON, ScheduleOutcome::Claimed, 2).await;
    clocks.ready.cancel();
    clocks.settled(NOON, ScheduleOutcome::Succeeded, 2).await;
    clocks.stop().await;
}
