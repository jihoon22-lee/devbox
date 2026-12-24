//! One `docker ps -a` for everybody who asks at the same time, and its last answer.
use crate::containers::{CliOutput, DockerRow, attribute, available, parse_rows};
use crate::*;
use devbox_core::project_root::ProjectRoot;
use devbox_protocol::Fail;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{sync::watch, time::Instant};
use tokio_util::sync::CancellationToken;

const NOW_AGE: Duration = Duration::from_secs(2);
const RECENT_AGE: Duration = Duration::from_secs(30);
/// What ending a timed out process may take before its callers stop waiting.
const END_GRACE: Duration = Duration::from_millis(500);

/// How old a kept answer may be for the caller.
#[derive(Debug, Clone, Copy)]
pub enum ReadAge {
    /// A successful answer of the last 2 seconds, or a new read.
    Now,
    /// The last answer of the last 30 seconds, a failed one too.
    Recent,
}
/// Why the containers were not read. Docker's own text is never part of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockerUnread {
    NotInstalled,
    NotAnswering,
    TooSlow,
    Unreadable,
}

pub(crate) enum Answer {
    Rows(Vec<DockerRow>),
    Missing,
    Down,
}
/// Kept in full: the container list answers each failure in its own way.
pub(crate) enum ReadError {
    Domain(ContainerError),
    Internal(String),
}
type Outcome = Result<Answer, ReadError>;

pub struct DockerRead {
    outcome: Arc<Outcome>,
    /// When Docker last answered with its containers.
    pub read_ms: Option<u64>,
}
impl DockerRead {
    /// The rows, attributed by the projects of the moment of asking.
    pub fn containers(&self, roots: &[ProjectRoot]) -> Result<Vec<ContainerInfo>, DockerUnread> {
        match &*self.outcome {
            Ok(Answer::Rows(rows)) => Ok(attribute(rows, roots)),
            Ok(Answer::Missing) => Err(DockerUnread::NotInstalled),
            Ok(Answer::Down) => Err(DockerUnread::NotAnswering),
            Err(ReadError::Domain(ContainerError::Timeout)) => Err(DockerUnread::TooSlow),
            Err(_) => Err(DockerUnread::Unreadable),
        }
    }
}

#[derive(Default)]
pub(crate) struct Cache {
    pub(crate) last: Option<Stored>,
    /// The read that a new caller may still join.
    pub(crate) flight: Option<Arc<Flight>>,
    read_ms: Option<u64>,
}
pub(crate) struct Stored {
    outcome: Arc<Outcome>,
    pub(crate) at: Instant,
    read_ms: Option<u64>,
}
type Done = Option<(Arc<Outcome>, Option<u64>)>;
pub(crate) struct Flight {
    cancel: CancellationToken,
    done: watch::Receiver<Done>,
    waiters: AtomicUsize,
    /// A process that cannot be killed never answers: nobody waits past this.
    deadline: Instant,
}
impl Flight {
    fn new(done: watch::Receiver<Done>, limit: Duration) -> Self {
        Self {
            cancel: CancellationToken::new(),
            done,
            waiters: AtomicUsize::new(0),
            deadline: Instant::now() + limit + END_GRACE,
        }
    }
    #[cfg(test)]
    pub(crate) fn waiters(&self) -> usize {
        self.waiters.load(Ordering::Relaxed)
    }
}
/// One caller of a flight. The last one to leave ends the process.
struct Waiter {
    cache: Arc<Mutex<Cache>>,
    flight: Arc<Flight>,
}
impl Drop for Waiter {
    fn drop(&mut self) {
        // Counted under the lock, so nobody joins a read that is being ended.
        let mut cache = lock(&self.cache);
        if self.flight.waiters.fetch_sub(1, Ordering::Relaxed) == 1 {
            self.flight.cancel.cancel();
            if is_current(&cache, &self.flight) {
                cache.flight = None;
            }
        }
    }
}
fn lock(cache: &Mutex<Cache>) -> std::sync::MutexGuard<'_, Cache> {
    cache.lock().expect("docker read cache")
}
fn is_current(cache: &Cache, flight: &Arc<Flight>) -> bool {
    cache
        .flight
        .as_ref()
        .is_some_and(|f| Arc::ptr_eq(f, flight))
}

impl DockerContainers {
    /// The last answer and its time, read now if it is too old.
    pub async fn read(&self, age: ReadAge) -> DockerRead {
        // Dropping the future is how this caller leaves.
        let (outcome, read_ms) = match self.shared(age, &CancellationToken::new()).await {
            Ok(answer) => answer,
            Err(error) => (Arc::new(Err(error)), None),
        };
        DockerRead { outcome, read_ms }
    }
    pub(crate) async fn list_answer(
        &self,
        roots: &[ProjectRoot],
        cancel: &CancellationToken,
    ) -> Result<ContainersResult, Fail<ContainerError>> {
        let (outcome, _) = self
            .shared(ReadAge::Now, cancel)
            .await
            .map_err(|error| error.fail())?;
        match &*outcome {
            Ok(Answer::Rows(rows)) => Ok(available(rows, roots)),
            Ok(Answer::Missing) => Ok(unavailable(ContainerUnavailableReason::CliMissing)),
            Ok(Answer::Down) => Ok(unavailable(ContainerUnavailableReason::DaemonUnavailable)),
            Err(error) => Err(error.fail()),
        }
    }
    /// After an action: the kept answer and any read that began before now are of the past.
    pub(crate) fn forget(&self) {
        let mut cache = lock(&self.cache);
        cache.last = None;
        cache.flight = None;
    }
    async fn shared(
        &self,
        age: ReadAge,
        cancel: &CancellationToken,
    ) -> Result<(Arc<Outcome>, Option<u64>), ReadError> {
        if cancel.is_cancelled() {
            return Err(ReadError::Domain(ContainerError::Cancelled));
        }
        let waiter = {
            let mut cache = lock(&self.cache);
            if let Some(last) = &cache.last {
                let fresh = match age {
                    ReadAge::Now => {
                        matches!(*last.outcome, Ok(Answer::Rows(_))) && last.at.elapsed() < NOW_AGE
                    }
                    ReadAge::Recent => last.at.elapsed() < RECENT_AGE,
                };
                if fresh {
                    return Ok((last.outcome.clone(), last.read_ms));
                }
            }
            let flight = match &cache.flight {
                Some(flight) => flight.clone(),
                None => self.start(&mut cache),
            };
            flight.waiters.fetch_add(1, Ordering::Relaxed);
            Waiter {
                cache: self.cache.clone(),
                flight,
            }
        };
        let mut done = waiter.flight.done.clone();
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(ReadError::Domain(ContainerError::Cancelled)),
            answer = done.wait_for(Option::is_some) => answer
                .ok()
                .and_then(|answer| answer.clone())
                .ok_or_else(|| ReadError::Internal("join container CLI".into())),
            _ = tokio::time::sleep_until(waiter.flight.deadline) => Ok(self.let_go(&waiter.flight)),
        }
    }
    /// Answers for a read that does not end, so that the next one starts its own process.
    fn let_go(&self, flight: &Arc<Flight>) -> (Arc<Outcome>, Option<u64>) {
        let mut cache = lock(&self.cache);
        let outcome = Arc::new(Err(ReadError::Domain(ContainerError::Timeout)));
        let read_ms = cache.read_ms;
        if is_current(&cache, flight) {
            cache.flight = None;
            cache.last = Some(Stored {
                outcome: outcome.clone(),
                at: Instant::now(),
                read_ms,
            });
        }
        (outcome, read_ms)
    }
    fn start(&self, cache: &mut Cache) -> Arc<Flight> {
        let (send, done) = watch::channel(None);
        let flight = Arc::new(Flight::new(done, self.list_timeout));
        cache.flight = Some(flight.clone());
        let (docker, own) = (self.clone(), flight.clone());
        tokio::spawn(async move {
            let outcome = Arc::new(docker.ps(own.cancel.clone()).await);
            let mut cache = lock(&docker.cache);
            let read_ms = match *outcome {
                Ok(Answer::Rows(_)) => Some(now_ms()),
                _ => cache.read_ms,
            };
            // A read that was ended or overtaken by an action is not kept.
            if is_current(&cache, &own) {
                cache.flight = None;
                cache.read_ms = read_ms;
                cache.last = Some(Stored {
                    outcome: outcome.clone(),
                    at: Instant::now(),
                    read_ms,
                });
            }
            send.send_replace(Some((outcome, read_ms)));
        });
        flight
    }
    async fn ps(&self, cancel: CancellationToken) -> Outcome {
        let args = ["ps", "-a", "--format", "json"].map(str::to_owned).to_vec();
        let warn = Some(self.last_list_warn.clone());
        match self.execute(args, self.list_timeout, cancel, warn).await {
            Ok(CliOutput::Missing) => Ok(Answer::Missing),
            Ok(CliOutput::Finished { success: false, .. }) => Ok(Answer::Down),
            Ok(CliOutput::Finished { stdout, .. }) => parse_rows(&stdout)
                .map(Answer::Rows)
                .map_err(ReadError::from),
            Err(error) => Err(error.into()),
        }
    }
}
impl From<Fail<ContainerError>> for ReadError {
    fn from(error: Fail<ContainerError>) -> Self {
        match error {
            Fail::Domain(error) => Self::Domain(error),
            Fail::Internal(text) => Self::Internal(text),
        }
    }
}
impl ReadError {
    fn fail(&self) -> Fail<ContainerError> {
        match self {
            Self::Domain(error) => Fail::Domain(error.clone()),
            Self::Internal(text) => Fail::Internal(text.clone()),
        }
    }
}
fn unavailable(reason: ContainerUnavailableReason) -> ContainersResult {
    ContainersResult {
        available: false,
        projects_unavailable: false,
        reason: Some(reason),
        items: vec![],
    }
}
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}
#[cfg(test)]
#[path = "docker_read_tests.rs"]
mod tests;
