//! What an overview reads: each project's definitions, then the runs in one
//! transaction.
use crate::{
    overview_rows::{rows, state},
    personal_schedule::bound_digest,
    run_store::StoredRun,
    schedule_store, *,
};
use devbox_projects::{Project, ProjectsError, TrustPreviewStatus};
use devbox_protocol::{Fail, Internal};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore, watch},
    time::{Instant, timeout, timeout_at},
};

/// One project, from the moment its read starts.
const PROJECT_WAIT: Duration = Duration::from_secs(2);
/// All projects of one call together.
const CALL_WAIT: Duration = Duration::from_secs(3);
/// Reads one call starts at once; a slower one gives up its place and goes on.
const SLOTS: usize = 4;
const SLOT_HOLD: Duration = Duration::from_millis(500);
/// An invalid definition names itself on every page, so its texts are bounded.
const REASON_BYTES: usize = 1024;

/// What a row needs of a definition; commands and environments are not kept.
pub(crate) struct CachedDef {
    pub id: String,
    pub group: OverviewGroup,
    pub source: DefinitionSource,
    pub needs_approval: bool,
    /// The schedule and the text the scheduler knows it by.
    pub schedule: Option<(ScheduleDef, String)>,
    /// Of a personal schedule: what the user has to have confirmed.
    pub digest: Option<String>,
}
pub(crate) type Defs = Arc<Vec<CachedDef>>;

#[derive(Clone)]
enum Read {
    Defs(Defs),
    /// The project was removed during the read.
    Removed,
    Unavailable(UnavailableReason),
}

#[derive(Clone)]
struct Flight {
    started: Instant,
    /// The revision seen by the call that started it.
    rev: u64,
    done: watch::Receiver<Option<Read>>,
}

impl Flight {
    fn running(&self) -> bool {
        self.done.borrow().is_none() && self.done.has_changed().is_ok()
    }
}

#[derive(Default)]
struct Slot {
    flight: Option<Flight>,
    /// The last definitions read and when that read began.
    last: Option<(Defs, i64)>,
}

#[cfg(test)]
pub(crate) type ReadHook =
    Arc<dyn Fn(String) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// One read per project at a time, however many calls ask.
#[derive(Default)]
pub(crate) struct Reads {
    projects: Mutex<HashMap<String, Slot>>,
    #[cfg(test)]
    hook: Mutex<Option<ReadHook>>,
    /// Calls that have a read to wait for.
    #[cfg(test)]
    waiting: std::sync::atomic::AtomicUsize,
}

impl Reads {
    fn slots(&self) -> std::sync::MutexGuard<'_, HashMap<String, Slot>> {
        self.projects.lock().expect("overview reads")
    }
    #[cfg(test)]
    pub(crate) fn waiting(&self) -> usize {
        self.waiting.load(std::sync::atomic::Ordering::SeqCst)
    }
    /// Forget removed projects. A slot with a read under way stays: the list of this call can
    /// be older than the project.
    pub(crate) fn keep(&self, projects: &[Project]) {
        self.slots().retain(|id, slot| {
            projects.iter().any(|p| p.id == *id)
                || slot.flight.as_ref().is_some_and(Flight::running)
        });
    }
    fn running(&self, project: &str) -> Option<Flight> {
        let slots = self.slots();
        slots.get(project)?.flight.clone().filter(Flight::running)
    }
    /// A read this call can wait for: one under way, or one that began after
    /// the call read its revision.
    fn usable(slot: &Slot, call: Call) -> Option<Flight> {
        slot.flight
            .clone()
            .filter(|f| f.running() || f.started >= call.listed)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Call {
    pub rev: u64,
    pub read_ms: i64,
    /// The base of the call's deadline.
    pub started: Instant,
    /// When the revision had been read.
    pub listed: Instant,
}

impl Call {
    fn deadline(self) -> Instant {
        self.started + CALL_WAIT
    }
}

/// The sorted and filtered result of one read.
pub(crate) struct Listing {
    pub rows: Vec<OverviewRow>,
    pub unavailable: Vec<UnavailableOwner>,
}

/// One owner of the scope with what is known about it.
pub(crate) struct Known {
    pub owner: RunOwner,
    pub defs: Option<Defs>,
    /// Its schedules show their next time: read now, or only not reached.
    pub current: bool,
}

#[derive(Default)]
pub(crate) struct Stored {
    pub live: Vec<StoredRun>,
    pub newest: HashMap<(RunOwner, String), StoredRun>,
    pub schedules: HashMap<(RunOwner, String), ScheduleRecord>,
}
pub(crate) type ScheduleRecord = (
    Option<schedule_store::State>,
    Option<(i64, ScheduleOutcome, Option<String>)>,
);

impl RuntimeService {
    #[cfg(test)]
    pub(crate) fn hook_reads(&self, hook: ReadHook) {
        *self.reads.hook.lock().expect("read hook") = Some(hook);
    }

    pub(crate) async fn overview_listing(
        self: &Arc<Self>,
        query: &OverviewQuery,
        scoped: &[Project],
        projects: &[Project],
        call: Call,
    ) -> R<Listing> {
        // `known` keeps the order of `scoped`; rows are sorted by that position.
        let ids: Vec<String> = scoped.iter().map(|p| p.id.clone()).collect();
        let answers = self.read_projects(&ids, call).await?;
        let mut known = Vec::new();
        let mut unavailable = Vec::new();
        // Outside a project's scope, and ahead of every project by name.
        if !matches!(query.scope, OverviewScope::Project { .. }) {
            let owner = RunOwner::Personal;
            let defs = match self.read_personal().await? {
                Ok(defs) => Some(defs),
                Err(reason) => {
                    unavailable.push(UnavailableOwner {
                        owner: owner.clone(),
                        reason,
                        last_read_ms: None,
                    });
                    None
                }
            };
            known.push(Known {
                owner,
                defs,
                current: true,
            });
        }
        for (project, answer) in ids.into_iter().zip(answers) {
            let (defs, current) = match answer {
                Read::Removed => continue,
                Read::Defs(defs) => (Some(defs), true),
                Read::Unavailable(reason) => {
                    let last = self
                        .reads
                        .slots()
                        .get(&project)
                        .and_then(|s| s.last.clone());
                    let current = reason == UnavailableReason::NotReached;
                    unavailable.push(UnavailableOwner {
                        owner: RunOwner::Project {
                            id: project.clone(),
                        },
                        reason,
                        last_read_ms: last.as_ref().map(|(_, at)| *at),
                    });
                    (last.map(|(defs, _)| defs), current)
                }
            };
            known.push(Known {
                owner: RunOwner::Project { id: project },
                defs,
                current,
            });
        }
        let stored = self.read_runs(&known).await?;
        // Every registered folder, also outside the scope.
        let roots: Vec<PathBuf> = projects.iter().map(|p| PathBuf::from(&p.path)).collect();
        let mut rows = rows(known, stored, &roots, call.read_ms)?;
        let text = query.text.as_ref().map(|text| text.to_lowercase());
        rows.retain(|(_, row)| {
            text.as_ref()
                .is_none_or(|text| row.id.to_lowercase().contains(text))
                && (query.kinds.is_empty() || query.kinds.contains(&row.group))
                && (query.states.is_empty() || query.states.contains(&state(row)))
        });
        rows.sort_by(|(a_project, a), (b_project, b)| {
            (a.group, a_project, &a.id, run_id(a)).cmp(&(b.group, b_project, &b.id, run_id(b)))
        });
        Ok(Listing {
            rows: rows.into_iter().map(|(_, row)| row).collect(),
            unavailable,
        })
    }

    /// Answers in the order of `projects`, which is also the order reads start in.
    async fn read_projects(self: &Arc<Self>, projects: &[String], call: Call) -> R<Vec<Read>> {
        let slots = Arc::new(Semaphore::new(SLOTS));
        let follow = |project: String, flight: Flight| {
            let (service, slots) = (self.clone(), slots.clone());
            tokio::spawn(async move { service.follow(project, flight, slots, call).await })
        };
        // Reads already under way are joined before any new one waits for a slot.
        let mut waits: Vec<_> = projects
            .iter()
            .map(|id| Some(follow(id.clone(), self.reads.running(id)?)))
            .collect();
        for (project, wait) in projects.iter().zip(&mut waits) {
            if wait.is_none()
                && let Some(flight) = self.join_or_start(project, &slots, call).await
            {
                *wait = Some(follow(project.clone(), flight));
            }
        }
        let mut answers = Vec::with_capacity(waits.len());
        for wait in waits {
            answers.push(match wait {
                Some(wait) => wait.await.internal("wait for a project read")?,
                None => Read::Unavailable(UnavailableReason::NotReached),
            });
        }
        Ok(answers)
    }

    /// `None` when the call's time ran out before a slot was free.
    async fn join_or_start(
        self: &Arc<Self>,
        project: &str,
        slots: &Arc<Semaphore>,
        call: Call,
    ) -> Option<Flight> {
        if let Some(flight) = self
            .reads
            .slots()
            .get(project)
            .and_then(|s| Reads::usable(s, call))
        {
            return Some(flight);
        }
        let permit = timeout_at(call.deadline(), slots.clone().acquire_owned())
            .await
            .ok()?
            .ok()?;
        let mut reads = self.reads.slots();
        let slot = reads.entry(project.to_owned()).or_default();
        if let Some(flight) = Reads::usable(slot, call) {
            return Some(flight);
        }
        let flight = self.start_read(project.to_owned(), permit, call);
        slot.flight = Some(flight.clone());
        Some(flight)
    }

    /// The read runs to its end whether or not anyone still waits for it.
    fn start_read(
        self: &Arc<Self>,
        project: String,
        permit: OwnedSemaphorePermit,
        call: Call,
    ) -> Flight {
        let (send, done) = watch::channel(None);
        // Before the spawn: the read must not begin ahead of its own mark.
        let started = Instant::now();
        let service = self.clone();
        tokio::spawn(async move {
            let read = async {
                let read = service.read_project(&project).await;
                #[cfg(test)]
                {
                    let hook = service.reads.hook.lock().expect("read hook").clone();
                    if let Some(hook) = hook {
                        hook(project.clone()).await;
                    }
                }
                read
            };
            tokio::pin!(read);
            let read = match timeout(SLOT_HOLD, &mut read).await {
                Ok(read) => read,
                Err(_) => {
                    drop(permit);
                    read.await
                }
            };
            if let Read::Defs(defs) = &read
                && let Some(slot) = service.reads.slots().get_mut(&project)
            {
                slot.last = Some((defs.clone(), call.read_ms));
            }
            send.send_replace(Some(read));
        });
        Flight {
            started,
            rev: call.rev,
            done,
        }
    }

    /// Wait for a read. One that began before this call's revision cannot show
    /// what was saved since, so it is followed by one more.
    async fn follow(
        self: Arc<Self>,
        project: String,
        mut flight: Flight,
        slots: Arc<Semaphore>,
        call: Call,
    ) -> Read {
        #[cfg(test)]
        self.reads
            .waiting
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        loop {
            let read = match wait(&mut flight, call).await {
                Ok(read) => read,
                Err(reason) => return Read::Unavailable(reason),
            };
            if flight.rev >= call.rev || flight.started >= call.listed {
                return read;
            }
            flight = match self.join_or_start(&project, &slots, call).await {
                Some(next) => next,
                None => return Read::Unavailable(UnavailableReason::NotReached),
            };
        }
    }

    /// Only scheduled folders are probed, under a shared deadline.
    async fn read_personal(&self) -> R<Result<Defs, UnavailableReason>> {
        let local = match self
            .db
            .read(|tx| store::definitions(tx, &RunOwner::Personal))
            .await
        {
            Ok(defs) => defs,
            Err(devbox_core::CoreError::Db(
                rusqlite::Error::FromSqlConversionFailure(..)
                | rusqlite::Error::InvalidColumnType(..),
            )) => {
                tracing::warn!("unreadable personal definitions");
                return Ok(Err(UnavailableReason::Failed));
            }
            Err(error) => return Err(error).internal("read personal definitions"),
        };
        Ok(match merge(Vec::new(), local) {
            Ok(merged) => {
                let folders = self.scheduled_folders(&merged).await;
                Ok(
                    cached(Some(&folders), &merged, false)
                        .internal("encode a personal schedule")?,
                )
            }
            Err(error) => Err(unmerged(error)),
        })
    }

    /// Without `owner_lock`: saving holds it while it reads and writes the
    /// folder, and one slow folder must not stop the list.
    async fn read_project(&self, id: &str) -> Read {
        let unavailable = |reason: UnavailableReason, kind: &str| {
            // Only the kind: the errors behind it carry paths and file text.
            tracing::debug!(project_id = id, kind, "project definitions not read");
            Read::Unavailable(reason)
        };
        let state = match self.projects.run_config_status(id).await {
            Ok(state) => state,
            Err(Fail::Domain(
                ProjectsError::PathInvalid { .. } | ProjectsError::NotDirectory { .. },
            )) => return unavailable(UnavailableReason::Folder, "folder"),
            Err(Fail::Domain(ProjectsError::ConfigurationInvalid { .. })) => {
                return unavailable(UnavailableReason::Config, "config");
            }
            Err(Fail::Domain(ProjectsError::NotFound { .. })) => return Read::Removed,
            Err(_) => return unavailable(UnavailableReason::Failed, "status"),
        };
        self.observe_list(id, &state.digest, &state.trust).await;
        let owner = RunOwner::Project { id: id.into() };
        let Ok((local, _)) = self.local(&owner).await else {
            return unavailable(UnavailableReason::Failed, "local definitions");
        };
        let merged = match merge(state.config.definitions(), local) {
            Ok(merged) => merged,
            Err(error) => return unavailable(unmerged(error), "definition"),
        };
        let approval = matches!(state.trust, TrustPreviewStatus::ApprovalRequired);
        match cached(None, &merged, approval) {
            Ok(defs) => Read::Defs(defs),
            Err(_) => unavailable(UnavailableReason::Failed, "schedule"),
        }
    }

    /// Every live run, the newest run of each definition and the last claim of
    /// each schedule, as of one moment.
    async fn read_runs(&self, known: &[Known]) -> R<Stored> {
        let wanted: Vec<(RunOwner, Defs)> = known
            .iter()
            .filter_map(|k| Some((k.owner.clone(), k.defs.clone()?)))
            .collect();
        self.db
            .read(move |tx| {
                let mut stored = Stored {
                    live: crate::run_store::live_runs(tx)?,
                    ..Default::default()
                };
                let live: std::collections::HashSet<(Option<&str>, &str)> = stored
                    .live
                    .iter()
                    .filter(|s| s.run.kind != RunKind::AgentTest)
                    .map(|s| (s.run.project_id.as_deref(), s.run.def_id.as_str()))
                    .collect();
                for (owner, defs) in &wanted {
                    for def in defs.iter() {
                        let key = || (owner.clone(), def.id.clone());
                        if let Some((schedule, _)) = &def.schedule {
                            let record = (
                                schedule_store::state(tx, owner, &def.id)?,
                                schedule_store::last(tx, owner, &def.id, &schedule.task)?,
                            );
                            stored.schedules.insert(key(), record);
                        } else if !live.contains(&(owner.project_id(), def.id.as_str()))
                            && let Some(run) = crate::run_store::newest(tx, owner, &def.id)?
                        {
                            stored.newest.insert(key(), run);
                        }
                    }
                }
                Ok(stored)
            })
            .await
            .internal("read overview runs")
    }
}

fn unmerged(error: RuntimeError) -> UnavailableReason {
    match error {
        RuntimeError::DefInvalid { id, reason } => UnavailableReason::Definition {
            id: clip(id),
            reason: clip(reason),
        },
        _ => UnavailableReason::Failed,
    }
}

fn cached(
    folders: Option<&crate::folder_identity::FolderIds>,
    merged: &MergedDefinitions,
    approval: bool,
) -> serde_json::Result<Defs> {
    let approval = if approval {
        merged.approval_ids()
    } else {
        Default::default()
    };
    let mut defs = Vec::with_capacity(merged.defs.len());
    for definition in &merged.defs {
        let (group, schedule) = match &definition.def {
            RunDef::Service(_) => (OverviewGroup::Service, None),
            RunDef::Task(_) => (OverviewGroup::Task, None),
            RunDef::Schedule(d) => {
                let encoded = serde_json::to_string(definition)?;
                (OverviewGroup::Schedule, Some((d.clone(), encoded)))
            }
        };
        let digest = match &definition.def {
            RunDef::Schedule(d) => folders.map(|ids| bound_digest(merged, d, ids)),
            _ => None,
        };
        defs.push(CachedDef {
            id: definition.def.id().into(),
            group,
            source: definition.source,
            needs_approval: approval.contains(definition.def.id()),
            schedule,
            digest,
        });
    }
    Ok(Arc::new(defs))
}

/// The answer of a read, within its own two seconds and the call's three.
async fn wait(flight: &mut Flight, call: Call) -> Result<Read, UnavailableReason> {
    if let Some(read) = flight.done.borrow().clone() {
        return Ok(read);
    }
    let own = flight.started + PROJECT_WAIT;
    if Instant::now() >= own {
        return Err(UnavailableReason::Timeout);
    }
    match timeout_at(
        own.min(call.deadline()),
        flight.done.wait_for(Option::is_some),
    )
    .await
    {
        Ok(Ok(read)) => read.clone().ok_or(UnavailableReason::Failed),
        // The read panicked.
        Ok(Err(_)) => Err(UnavailableReason::Failed),
        Err(_) if own <= call.deadline() => Err(UnavailableReason::Timeout),
        Err(_) => Err(UnavailableReason::NotReached),
    }
}

fn run_id(row: &OverviewRow) -> Option<&str> {
    row.run.as_ref().map(|entry| entry.run.id.as_str())
}

fn clip(mut text: String) -> String {
    if text.len() > REASON_BYTES {
        let end = (0..=REASON_BYTES)
            .rev()
            .find(|i| text.is_char_boundary(*i))
            .unwrap_or(0);
        text.truncate(end);
    }
    text
}
