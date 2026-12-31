//! A schedule by the clocks: the PC slept, or the wall clock was set.
use super::*;
use crate::watch::WatchHandle;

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
        clocks.slept(2).await;
        clocks
    }
    /// Each of the two independent loops reads once per scan and once before sleeping.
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
        // The two loops can be in different phases, so the sum of their
        // reads no longer tells whether either one is still scanning.
        tokio::task::yield_now().await;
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
            claims(&self.f).await == expected && self.started.load(Ordering::SeqCst) == starts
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
            let held = if readable {
                None
            } else {
                list("'unreadable'").await;
                Some(clocks.f.runs.owner_lock(&RunOwner::Personal).await)
            };
            let before = clocks.reads.load(Ordering::SeqCst);
            clocks.a_minute_after(BASE + 9 * 60 * MINUTE).await;
            if let Some(held) = held {
                // The personal scan blocks after one read. Three new reads mean the project
                // loop has both started its scan and returned from reading the broken list.
                until("the broken project list was scanned", async || {
                    clocks.reads.load(Ordering::SeqCst) >= before + 3
                })
                .await;
                drop(held);
                // Advancing the retry clock would also advance the personal folder deadline.
                let only_personal = async || {
                    clocks.started.load(Ordering::SeqCst) == starts / 2
                        && claims(&clocks.f).await == [("personal".into(), NOON, outcome)]
                };
                let phase = format!("personal {outcome:?} before list repair");
                until(&phase, only_personal).await;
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

/// Its project file is broken at the jump, and still when the scheduler looks again.
#[tokio::test]
async fn a_project_that_cannot_be_read_keeps_its_missed_policy() {
    let clocks = Clocks::start(AT_NOON, MissedPolicy::Skip).await;
    let project = RunOwner::of(Some(&clocks.f.project));
    let saved = || clocks.f.runs.changed(&project, clocks.f.db.rev());
    clocks.f.write("not valid toml = [");
    clocks.a_minute_after(BASE + 9 * 60 * MINUTE).await;
    clocks.slept(2).await;
    saved();
    until(
        "only the personal claim while the project is unreadable",
        async || {
            claims(&clocks.f).await == [("personal".into(), NOON, ScheduleOutcome::SkippedMissed)]
        },
    )
    .await;
    clocks.f.write("");
    saved();
    clocks.slept(4).await;
    clocks
        .settled(NOON, ScheduleOutcome::SkippedMissed, 0)
        .await;
    clocks.stop().await;
}

#[tokio::test]
async fn a_waiting_dependency_is_not_called_unknown() {
    let clocks = Clocks::start(AT_NOON, MissedPolicy::Skip).await;
    let runs = &clocks.f.runs;
    runs.initialize_runs().await.expect("reconciled");
    clocks.a_minute_after(NOON).await;
    clocks.settled(NOON, ScheduleOutcome::Claimed, 2).await;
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
