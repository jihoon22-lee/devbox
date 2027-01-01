use crate::{owner::required, *};
use devbox_core::{Db, Hub, current_rev};
use devbox_projects::{
    ProjectsError, ProjectsService, TrustPreviewStatus,
    run_config::{RunConfigChange, RunConfigEdit},
};
use devbox_protocol::{Done, Fail, Internal};
use std::collections::{HashMap, HashSet};
use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicU64, Ordering},
};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

pub(crate) const PAGE_BYTES: usize = 768 * 1024;
pub(crate) const PAGE_ROWS: usize = 256;

pub struct RuntimeService {
    pub(crate) evidence_session: String,
    pub(crate) db: Db,
    pub(crate) hub: Arc<Hub>,
    pub(crate) projects: Arc<ProjectsService>,
    pub(crate) execution: Option<crate::ExecutionConfig>,
    pub(crate) secrets: Option<Arc<devbox_secrets::SecretsService>>,
    pub(crate) run_locks: Mutex<HashMap<String, Weak<AsyncMutex<()>>>>,
    /// The wait for a personal folder.
    pub(crate) folders: crate::FolderCheck,
    // Only in-flight comparisons need a generation. Restart settles all old claims.
    pub(crate) confirmations: Arc<Mutex<HashMap<String, u64>>>,
    locks: Mutex<HashMap<String, Weak<AsyncMutex<()>>>>,
    pub(crate) observation: AsyncMutex<HashMap<String, crate::watch::ConfigObservation>>,
    pub(crate) run_watcher: AsyncMutex<Option<crate::watch::WatchHandle>>,
    pub(crate) schedule_results: crate::schedule_results::Results,
    pub(crate) scheduler: AsyncMutex<Option<crate::watch::WatchHandle>>,
    pub(crate) watcher_ready: tokio::sync::Notify,
    pub(crate) watcher: AsyncMutex<Option<crate::watch::WatchHandle>>,
    pub(crate) copy_tasks: tokio_util::task::TaskTracker,
    pub(crate) stopping: tokio_util::sync::CancellationToken,
    /// When each Windows copy attempt was last probed; held attempts are probed less often.
    pub(crate) probe_cadence: crate::windows_probe_cadence::ProbeCadence,
    /// Counts this domain's changes; the database revision is shared by all.
    pub(crate) area_rev: Arc<AtomicU64>,
    pub(crate) reads: crate::overview_read::Reads,
    pub(crate) storage: crate::storage_usage::Meter,
    pub(crate) pages: crate::overview::Pages,
}

impl RuntimeService {
    /// Construction stays synchronous; the daemon explicitly starts and stops watching.
    pub fn new(db: Db, hub: Arc<Hub>, projects: Arc<ProjectsService>) -> Self {
        Self {
            evidence_session: uuid::Uuid::new_v4().to_string(),
            db,
            hub,
            projects,
            execution: None,
            secrets: None,
            run_locks: Mutex::default(),
            folders: Default::default(),
            confirmations: Default::default(),
            locks: Mutex::default(),
            observation: AsyncMutex::default(),
            watcher: AsyncMutex::default(),
            schedule_results: Default::default(),
            scheduler: AsyncMutex::default(),
            watcher_ready: Default::default(),
            run_watcher: AsyncMutex::default(),
            copy_tasks: tokio_util::task::TaskTracker::new(),
            stopping: tokio_util::sync::CancellationToken::new(),
            probe_cadence: Default::default(),
            area_rev: Arc::default(),
            reads: Default::default(),
            storage: Default::default(),
            pages: Default::default(),
        }
    }

    pub(crate) async fn owner_lock(&self, owner: &RunOwner) -> OwnedMutexGuard<()> {
        let key = owner.key();
        let lock = {
            let mut locks = self.locks.lock().expect("runtime owner locks");
            locks.retain(|_, lock| lock.strong_count() > 0);
            if let Some(lock) = locks.get(&key).and_then(Weak::upgrade) {
                lock
            } else {
                let lock = Arc::new(AsyncMutex::new(()));
                locks.insert(key, Arc::downgrade(&lock));
                lock
            }
        };
        lock.lock_owned().await
    }

    pub(crate) fn changed(&self, owner: &RunOwner, rev: u64) {
        publish_changed(&self.hub, &self.area_rev, owner, rev);
    }

    pub(crate) async fn local(&self, owner: &RunOwner) -> R<(Vec<RunDef>, u64)> {
        let owner = owner.clone();
        self.db
            .read(move |tx| Ok((store::definitions(tx, &owner)?, current_rev(tx)?)))
            .await
            .internal("read local execution definitions")
    }

    pub async fn list(&self, p: ListRuns) -> R<DefinitionList> {
        let owner = required(p.owner, p.project_id)?;
        if p.cursor
            .as_ref()
            .is_some_and(|c| c.id.is_empty() || c.id.len() > 128 || c.id.contains('\0'))
        {
            return Err(RuntimeError::InvalidCursor.into());
        }
        let _guard = self.owner_lock(&owner).await;
        // Personal work has no project file to read or to trust.
        let (file, trust) = match owner.project_id() {
            Some(project_id) => {
                let state = self
                    .projects
                    .run_config_status(project_id)
                    .await
                    .map_err(project_error)?;
                self.observe_list(project_id, &state.digest, &state.trust)
                    .await;
                (state.config.definitions(), state.trust)
            }
            None => (Vec::new(), TrustPreviewStatus::NotRequired),
        };
        let (local, rev) = self.local(&owner).await?;
        let merged = merge(file, local)?;
        // The first page also lists live services whose definition is gone
        // (edited, branch switch, id change), so their log and stop stay reachable.
        let defined: Option<HashSet<String>> = p
            .cursor
            .is_none()
            .then(|| merged.defs.iter().map(|d| d.def.id().to_owned()).collect());
        let mut rows: Vec<_> = merged
            .defs
            .into_iter()
            .map(|d| (false, d))
            .chain(merged.shadowed.into_iter().map(|d| (true, d)))
            .collect();
        rows.sort_by(|(sa, a), (sb, b)| (a.def.id(), sa).cmp(&(b.def.id(), sb)));
        let mut rows = rows
            .into_iter()
            .filter(|(shadowed, def)| {
                p.cursor.as_ref().is_none_or(|cursor| {
                    (def.def.id(), *shadowed) > (cursor.id.as_str(), cursor.shadowed)
                })
            })
            .peekable();
        // Each bounded definition page carries its current live invocation (or
        // most recent result). A long-lived service must not fall out of a global
        // recent-history window when unrelated tasks run frequently.
        let candidates: Vec<_> = rows.by_ref().take(PAGE_ROWS + 1).collect();
        let ids: Vec<_> = candidates
            .iter()
            .map(|(_, d)| d.def.id().to_owned())
            .collect();
        let (representatives, orphans, run_rev) = self
            .db
            .read(move |tx| {
                let mut runs = HashMap::new();
                for id in ids {
                    if let Some(run) = crate::run_store::representative(tx, &owner, &id)? {
                        runs.insert(id, run.run);
                    }
                }
                let orphans: Vec<Run> = match defined {
                    Some(defined) => crate::run_store::live_services(tx, &owner, None)?
                        .into_iter()
                        .map(|stored| stored.run)
                        .filter(|run| !defined.contains(&run.def_id))
                        .take(PAGE_ROWS)
                        .collect(),
                    None => Vec::new(),
                };
                Ok((runs, orphans, current_rev(tx)?))
            })
            .await
            .internal("read definition invocation snapshot")?;
        let mut rows = candidates.into_iter().peekable();
        let mut page = DefinitionList {
            rev: run_rev.max(rev).to_string(),
            defs: vec![],
            shadowed: vec![],
            runs: vec![],
            trust,
            next_cursor: None,
        };
        // Services without a definition appear only on this page. A definition
        // after the first that would leave too little room for them moves to the
        // next page; the first keeps the whole budget `validate_definition` promises.
        let reserve = if orphans.is_empty() {
            0
        } else {
            serde_json::to_vec(&orphans)
                .internal("measure execution list")?
                .len()
        };
        let mut current_bytes = page_bytes(&page)?;
        let mut accepted = 0;
        let mut previous_cursor = None;
        while let Some((shadowed, def)) = rows.next() {
            let cursor = DefinitionCursor {
                id: def.def.id().into(),
                shadowed,
            };
            let run = (!shadowed)
                .then(|| representatives.get(def.def.id()))
                .flatten()
                .cloned();
            let def_bytes = json_bytes(&def)?;
            let def_sep = usize::from(if shadowed {
                !page.shadowed.is_empty()
            } else {
                !page.defs.is_empty()
            });
            let run_delta = match &run {
                Some(run) => json_bytes(run)? + usize::from(!page.runs.is_empty()),
                None => 0,
            };
            let cursor_delta = json_bytes(&cursor)?.saturating_sub(4);
            let next_bytes = current_bytes + def_bytes + def_sep + run_delta;
            let limit = if accepted == 0 {
                PAGE_BYTES
            } else {
                PAGE_BYTES.saturating_sub(reserve)
            };
            if next_bytes + cursor_delta > limit {
                if accepted == 0 {
                    return Err(RuntimeError::DefInvalid {
                        id: cursor.id,
                        reason: "definition exceeds list response budget".into(),
                    }
                    .into());
                }
                page.next_cursor = previous_cursor;
                break;
            }
            if let Some(run) = run {
                page.runs.push(run);
            }
            if shadowed {
                page.shadowed.push(def);
            } else {
                page.defs.push(def);
            }
            current_bytes = next_bytes;
            page.next_cursor = Some(cursor.clone());
            accepted += 1;
            previous_cursor = Some(cursor);
            if rows.peek().is_none() {
                page.next_cursor = None;
                break;
            }
            if accepted == PAGE_ROWS {
                break;
            }
        }
        // Services without a definition follow the definitions. Only a first
        // definition near the budget can still leave too little room for them.
        let cursor_delta = match &page.next_cursor {
            Some(cursor) => json_bytes(cursor)?.saturating_sub(4),
            None => 0,
        };
        for run in orphans {
            let run_delta = json_bytes(&run)? + usize::from(!page.runs.is_empty());
            if current_bytes + run_delta + cursor_delta > PAGE_BYTES {
                break;
            }
            page.runs.push(run);
            current_bytes += run_delta;
        }
        debug_assert_eq!(
            current_bytes + cursor_delta,
            page_bytes(&page).unwrap_or(usize::MAX)
        );
        Ok(page)
    }

    pub(crate) async fn keep_local(&self, owner: &RunOwner, def: RunDef) -> R<u64> {
        let stored = owner.clone();
        let hub = self.hub.clone();
        let area = self.area_rev.clone();
        let changed = owner.clone();
        let (_, rev) = self
            .db
            .write_checked_with_durability(
                *owner == RunOwner::Personal,
                move |tx| {
                    store::define(tx, &stored, &def)?;
                    Ok(Ok::<_, RuntimeError>(()))
                },
                move |_, rev| publish_changed(&hub, &area, &changed, rev),
            )
            .await
            .internal("save local execution definition")??;
        Ok(rev)
    }

    pub(crate) async fn drop_local(&self, owner: &RunOwner, id: String) -> R<u64> {
        let confirmations = self.confirmations.clone();
        let stored = owner.clone();
        let hub = self.hub.clone();
        let area = self.area_rev.clone();
        let changed = owner.clone();
        let (_, rev) = self
            .db
            .write_checked_with_durability(
                *owner == RunOwner::Personal,
                move |tx| {
                    store::undefine(tx, &stored, &id)?;
                    // With what is kept of a schedule: the same one again starts anew.
                    schedule_store::remove(tx, &stored, &id)?;
                    Ok(Ok::<_, RuntimeError>(id))
                },
                move |id, rev| {
                    if changed == RunOwner::Personal {
                        confirmations
                            .lock()
                            .expect("schedule confirmations")
                            .remove(id);
                    }
                    publish_changed(&hub, &area, &changed, rev);
                },
            )
            .await
            .internal("delete local execution definition")??;
        Ok(rev)
    }

    pub async fn define(&self, p: DefineRun) -> R<DefineResult> {
        let owner = required(p.owner, p.project_id)?;
        validate_definition(&p.def)?;
        let Some(project_id) = owner.project_id() else {
            if p.expect.is_some() {
                return Err(RuntimeError::DefinitionChanged.into());
            }
            return self.define_personal(p.def, p.save_to, p.expected).await;
        };
        if p.expected.is_some() {
            return Err(RuntimeError::DefinitionChanged.into());
        }
        let _guard = self.owner_lock(&owner).await;
        let state = self
            .projects
            .run_config_status(project_id)
            .await
            .map_err(project_error)?;
        let mut file = state.config.definitions();
        let (mut local, _) = self.local(&owner).await?;
        // Check both stores under the same lock as publication, before replacing any entry.
        if let Some(expect) = &p.expect {
            let id = p.def.id();
            let project = file.iter().find(|d| d.id() == id);
            let pc = local.iter().find(|d| d.id() == id);
            match expect {
                DefineExpectation::Absent if project.is_some() || pc.is_some() => {
                    return Err(RuntimeError::DefinitionExists { id: id.into() }.into());
                }
                DefineExpectation::Existing(original) => {
                    let (source, current, destination_taken) = if let Some(found) = project {
                        (
                            DefinitionSource::ProjectFile,
                            Some(found),
                            p.save_to == SaveTo::ThisPc && pc.is_some(),
                        )
                    } else {
                        (DefinitionSource::ThisPc, pc, false)
                    };
                    if destination_taken
                        || source != original.source
                        || current != Some(&original.def)
                    {
                        return Err(RuntimeError::DefinitionChanged.into());
                    }
                }
                DefineExpectation::Absent => {}
            }
        }
        let target = if p.save_to == SaveTo::Project {
            &mut file
        } else {
            &mut local
        };
        target.retain(|d| d.id() != p.def.id());
        target.push(p.def.clone());
        merge(file, local)?;
        let rev = match p.save_to {
            SaveTo::Project => {
                let updated = self
                    .projects
                    .update_run_config(
                        project_id,
                        RunConfigEdit {
                            expected_digest: state.digest,
                            change: RunConfigChange::Define(p.def.clone()),
                        },
                    )
                    .await
                    .map_err(project_error)?;
                // The helper owns file publication and its approval/revision transaction.
                self.observation.lock().await.insert(
                    project_id.to_owned(),
                    crate::watch::ConfigObservation::Observed(crate::watch::fingerprint(
                        &updated.digest,
                        &updated.trust,
                    )),
                );
                let rev = updated
                    .rev
                    .parse::<u64>()
                    .internal("parse project write revision")?;
                self.changed(&owner, rev);
                rev
            }
            SaveTo::ThisPc => self.keep_local(&owner, p.def.clone()).await?,
        };
        Ok(DefineResult {
            rev: rev.to_string(),
            definition: Definition {
                source: if p.save_to == SaveTo::Project {
                    DefinitionSource::ProjectFile
                } else {
                    DefinitionSource::ThisPc
                },
                def: p.def,
            },
        })
    }

    pub async fn undefine(&self, p: UndefineRun) -> R<Done> {
        let owner = required(p.owner, p.project_id)?;
        let Some(project_id) = owner.project_id() else {
            return self.undefine_personal(p.id, p.expected).await;
        };
        let _guard = self.owner_lock(&owner).await;
        let state = self
            .projects
            .run_config_status(project_id)
            .await
            .map_err(project_error)?;
        let removed_id = p.id.clone();
        let mut file = state.config.definitions();
        let (mut local, rev) = self.local(&owner).await?;
        let effective = file
            .iter()
            .find(|d| d.id() == p.id)
            .map(|d| (DefinitionSource::ProjectFile, d))
            .or_else(|| {
                local
                    .iter()
                    .find(|d| d.id() == p.id)
                    .map(|d| (DefinitionSource::ThisPc, d))
            });
        if let Some(expected) = &p.expected
            && effective != Some((expected.source, &expected.def))
        {
            return Err(RuntimeError::DefinitionChanged.into());
        }
        let Some((source, _)) = effective else {
            return Ok(Done {
                rev: rev.to_string(),
            });
        };
        let in_file = source == DefinitionSource::ProjectFile;
        if in_file {
            file.retain(|d| d.id() != p.id);
        } else {
            local.retain(|d| d.id() != p.id);
        }
        merge(file, local)?;
        let rev = if in_file {
            let updated = self
                .projects
                .update_run_config(
                    project_id,
                    RunConfigEdit {
                        expected_digest: state.digest,
                        change: RunConfigChange::Undefine { id: p.id },
                    },
                )
                .await
                .map_err(project_error)?;
            self.observation.lock().await.insert(
                project_id.to_owned(),
                crate::watch::ConfigObservation::Observed(crate::watch::fingerprint(
                    &updated.digest,
                    &updated.trust,
                )),
            );
            let rev = updated
                .rev
                .parse::<u64>()
                .internal("parse project write revision")?;
            self.changed(&owner, rev);
            rev
        } else {
            self.drop_local(&owner, p.id).await?
        };
        self.remove_schedule_state(&owner, &removed_id).await?;
        Ok(Done {
            rev: rev.to_string(),
        })
    }
}

pub(crate) fn json_bytes<T: serde::Serialize>(value: &T) -> R<usize> {
    Ok(serde_json::to_vec(value)
        .internal("measure execution list")?
        .len())
}

fn page_bytes(page: &DefinitionList) -> R<usize> {
    json_bytes(page)
}

/// The only place that publishes `runtime.changed`.
pub(crate) fn publish_changed(hub: &Hub, area: &AtomicU64, owner: &RunOwner, rev: u64) {
    area.fetch_add(1, Ordering::SeqCst);
    hub.publish::<RuntimeChanged>(
        rev,
        &RuntimeChange {
            rev: rev.to_string(),
            project_id: owner.project_id().map(str::to_owned),
        },
    );
}

pub(crate) fn project_error(error: Fail<ProjectsError>) -> Fail<RuntimeError> {
    match error {
        Fail::Domain(ProjectsError::TrustRequired { id }) => {
            RuntimeError::ProjectTrustRequired { id }.into()
        }
        Fail::Domain(ProjectsError::TrustPreviewStale { id }) => {
            RuntimeError::ProjectConfigChanged { id }.into()
        }
        Fail::Domain(ProjectsError::NotFound { id }) => RuntimeError::ProjectNotFound { id }.into(),
        Fail::Domain(ProjectsError::ConfigurationInvalid { message }) => {
            RuntimeError::ProjectConfigInvalid { message }.into()
        }
        Fail::Domain(error) => Fail::Internal(format!("project execution configuration: {error}")),
        Fail::Internal(error) => Fail::Internal(error),
    }
}
