//! The daemon's one door to environment checks and shell environment reads. Both read the user's
//! shell, so only one of these jobs runs at a time, in arrival order.
use crate::system::Runtime;
use devbox_protocol::{
    Fail,
    system::{Check, DoctorReport, RefreshEnvResult, SystemError},
};
use devbox_terminal::tmux::Tmux;
use futures::future::BoxFuture;
use std::{
    future::Future,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::{
    sync::{oneshot, watch},
    task::JoinHandle,
};
use tokio_util::sync::CancellationToken;

/// How a job ended, for everyone waiting on it.
#[derive(Clone)]
enum Answer<T> {
    Done(T),
    /// The daemon is stopping, so it never ran.
    NotStarted,
    Panicked,
}
type Pending<T> = watch::Receiver<Option<Answer<T>>>;
/// Where a later call finds the running job it can share.
type Slot<T> = fn(&mut Queue) -> &mut Option<Pending<T>>;
/// `Ok` says whether the daemon now restarts.
type Read = Result<bool, ()>;

#[derive(Default)]
struct Queue {
    /// Jobs not over yet, the running one included.
    unfinished: usize,
    /// Ends when the latest job is over.
    last: Option<oneshot::Receiver<()>>,
    full: Option<Pending<DoctorReport>>,
    read: Option<Pending<Read>>,
}

#[derive(Default)]
struct State {
    queue: Mutex<Queue>,
    /// Nothing starts once this is cancelled: a restart is scheduled or the daemon is stopping.
    closed: CancellationToken,
    /// Set before `closed` when the reason is a restart.
    restarting: AtomicBool,
}
impl State {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().expect("doctor gate")
    }

    /// Queues `job` behind the earlier ones. It runs to its end whether or not its callers stay.
    fn start<T: Clone + Send + Sync + 'static>(
        self: &Arc<Self>,
        queue: &mut Queue,
        slot: Option<Slot<T>>,
        job: impl FnOnce() -> JoinHandle<T> + Send + 'static,
    ) -> Pending<T> {
        let (answer, pending) = watch::channel(None);
        let (over, next) = oneshot::channel::<()>();
        let before = queue.last.replace(next);
        // With nothing ahead it counts as running from now on.
        if queue.unfinished == 0
            && let Some(slot) = slot
        {
            *slot(queue) = Some(pending.clone());
        }
        queue.unfinished += 1;
        let (state, own) = (self.clone(), pending.clone());
        tokio::spawn(async move {
            let _over = over;
            let turn = async {
                if let Some(before) = before {
                    // An error is the earlier job's end: nothing is ever sent.
                    let _ = before.await;
                }
            };
            let result = tokio::select! {
                biased;
                () = state.closed.cancelled() => Answer::NotStarted,
                // Another thread can close the gate between the two polls above.
                () = turn => if state.closed.is_cancelled() {
                    Answer::NotStarted
                } else {
                    if let Some(slot) = slot {
                        *slot(&mut state.queue()) = Some(own);
                    }
                    match job().await {
                        Ok(value) => Answer::Done(value),
                        Err(_) => Answer::Panicked,
                    }
                }
            };
            {
                let mut queue = state.queue();
                queue.unfinished -= 1;
                if !matches!(result, Answer::NotStarted)
                    && let Some(slot) = slot
                {
                    *slot(&mut queue) = None;
                }
            }
            answer.send_replace(Some(result));
        });
        pending
    }
}

async fn wait<T: Clone>(mut pending: Pending<T>) -> Answer<T> {
    match pending.wait_for(Option::is_some).await {
        Ok(answer) => answer.clone().unwrap_or(Answer::Panicked),
        Err(_) => Answer::Panicked,
    }
}

type CheckJob = Arc<dyn Fn(Option<Vec<String>>) -> Vec<Check> + Send + Sync>;
type ReadJob = Arc<dyn Fn() -> BoxFuture<'static, Read> + Send + Sync>;

/// One per daemon.
pub(crate) struct DoctorGate {
    state: Arc<State>,
    check: CheckJob,
    read: ReadJob,
    #[cfg(test)]
    arrivals: std::sync::atomic::AtomicUsize,
}

impl DoctorGate {
    /// `check` blocks and runs off the async threads. `read` answers whether the daemon now
    /// restarts. `shutdown` is the daemon's.
    pub(crate) fn new<F>(
        check: impl Fn(Option<Vec<String>>) -> Vec<Check> + Send + Sync + 'static,
        read: impl Fn() -> F + Send + Sync + 'static,
        shutdown: &CancellationToken,
    ) -> Self
    where
        F: Future<Output = Read> + Send + 'static,
    {
        Self {
            state: Arc::new(State {
                closed: shutdown.child_token(),
                ..State::default()
            }),
            check: Arc::new(check),
            read: Arc::new(move || Box::pin(read())),
            #[cfg(test)]
            arrivals: Default::default(),
        }
    }

    /// The gate over this PC's tools and the user's shell.
    pub(crate) fn for_daemon(paths: &devbox_core::Paths, tmux: &Tmux, runtime: &Runtime) -> Self {
        let env_file = paths.instance_config_dir.join("env");
        let hook_binary = paths.bin_dir.join("devbox");
        let (paths, tmux, restart) = (paths.clone(), tmux.clone(), runtime.clone());
        Self::new(
            move |only| {
                let probe = crate::doctor::OsProbe::new(env_file.clone(), hook_binary.clone());
                rows(&probe, only)
            },
            move || {
                let (paths, tmux, restart) = (paths.clone(), tmux.clone(), restart.clone());
                async move { crate::system::read_env(&paths, &tmux, &restart).await }
            },
            &runtime.shutdown,
        )
    }

    /// The rows named in `only`, or every row. A full check shares the answer of the one
    /// already running.
    pub(crate) async fn check(
        &self,
        only: Option<Vec<String>>,
    ) -> Result<DoctorReport, Fail<SystemError>> {
        let pending = {
            let mut queue = self.state.queue();
            self.arrived();
            if self.state.closed.is_cancelled() {
                return Err(SystemError::DaemonRestarting.into());
            }
            match queue.full.clone().filter(|_| only.is_none()) {
                Some(running) => running,
                None => {
                    let slot: Option<Slot<DoctorReport>> = match only {
                        None => Some(|queue| &mut queue.full),
                        Some(_) => None,
                    };
                    let check = self.check.clone();
                    self.state.start(&mut queue, slot, move || {
                        tokio::task::spawn_blocking(move || DoctorReport {
                            checks: check(only),
                        })
                    })
                }
            }
        };
        match wait(pending).await {
            Answer::Done(report) => Ok(report),
            Answer::NotStarted => Err(SystemError::DaemonRestarting.into()),
            Answer::Panicked => Err(Fail::Internal("environment check did not finish".into())),
        }
    }

    /// Reads the shell environment again, or shares the answer of the read already running.
    pub(crate) async fn refresh(&self) -> Result<RefreshEnvResult, Fail<SystemError>> {
        let restarting = || self.state.restarting.load(Ordering::SeqCst);
        let pending = {
            let mut queue = self.state.queue();
            self.arrived();
            if self.state.closed.is_cancelled() {
                return match restarting() {
                    true => Ok(RefreshEnvResult { restarting: true }),
                    false => Err(SystemError::DaemonRestarting.into()),
                };
            }
            match queue.read.clone() {
                Some(running) => running,
                None => {
                    let (state, read) = (self.state.clone(), self.read.clone());
                    self.state
                        .start(&mut queue, Some(|queue| &mut queue.read), move || {
                            tokio::spawn(async move {
                                let result = read().await;
                                // Closed here, so nothing queued gets the turn after this.
                                if result == Ok(true) {
                                    state.restarting.store(true, Ordering::SeqCst);
                                    state.closed.cancel();
                                }
                                result
                            })
                        })
                }
            }
        };
        match wait(pending).await {
            Answer::Done(Ok(restarting)) => Ok(RefreshEnvResult { restarting }),
            Answer::Done(Err(())) => Err(SystemError::EnvRefreshFailed.into()),
            Answer::NotStarted if restarting() => Ok(RefreshEnvResult { restarting: true }),
            Answer::NotStarted => Err(SystemError::DaemonRestarting.into()),
            Answer::Panicked => Err(Fail::Internal(
                "shell environment read did not finish".into(),
            )),
        }
    }

    fn arrived(&self) {
        #[cfg(test)]
        self.arrivals.fetch_add(1, Ordering::SeqCst);
    }

    /// Calls that reached the gate.
    #[cfg(test)]
    fn arrivals(&self) -> usize {
        self.arrivals.load(Ordering::SeqCst)
    }
}

fn rows(probe: &crate::doctor::OsProbe, only: Option<Vec<String>>) -> Vec<Check> {
    match only {
        Some(only) => devbox_tools::doctor::checks_only(probe, &only),
        None => crate::doctor::checks(probe),
    }
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod tests;
