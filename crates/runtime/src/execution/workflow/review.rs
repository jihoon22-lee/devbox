//! A review survives the wait for earlier nodes. File reads and definition
//! selection happen outside the writer. Only the selected local rows, the
//! registration, its approval and the sealed data are checked inside it.
use super::{DeliveryPermit, checkout};
use crate::{evidence, run_store, *};
use devbox_core::Db;
use devbox_projects::ProjectsService;
use devbox_projects::trust::{AuthorizedConfig, RunReview};
use devbox_protocol::Internal;
use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowReview {
    project: RunReview,
    sealed: [u8; 32],
    // The source fingerprint includes every transitive prerequisite and its
    // source, before environment expansion and automatic port allocation.
    selection: Option<(String, String)>,
}

impl WorkflowReview {
    pub(super) fn graph(project: RunReview, sealed: [u8; 32], id: &str, source: &str) -> Self {
        Self {
            project,
            sealed,
            selection: Some((id.to_owned(), source.to_owned())),
        }
    }

    pub fn agent(project: RunReview, sealed: [u8; 32]) -> Self {
        Self {
            project,
            sealed,
            selection: None,
        }
    }

    pub(crate) fn covers_test(&self, snapshot: &AuthorizedConfig) -> bool {
        self.selection.is_none() && self.project.covers(snapshot)
    }

    pub(super) fn sealed(&self) -> &[u8; 32] {
        &self.sealed
    }

    async fn current_file(&self, projects: &ProjectsService) -> R<RunConfigState> {
        let (review, state) = projects
            .reviewed_run_config(self.project.project_id())
            .await
            .map_err(|_| RuntimeError::StateChanged)?;
        if review != self.project {
            return Err(RuntimeError::StateChanged.into());
        }
        Ok(state)
    }

    // Avoid a second graph preparation. It would allocate ports, resolve
    // secrets and, for agent tests, reacquire the owner's existing lock.
    async fn check(
        self,
        service: &RuntimeService,
        node: Option<&str>,
    ) -> R<(Checked, Option<RunDef>)> {
        let state = self.current_file(&service.projects).await?;
        let mut local = BTreeMap::new();
        let mut selected = None;
        if let Some((root, source)) = &self.selection {
            let owner = RunOwner::of(Some(self.project.project_id()));
            let (rows, _) = service.local(&owner).await?;
            let defs =
                merge(state.config.definitions(), rows).map_err(|_| RuntimeError::StateChanged)?;
            let order = defs.order_for(root);
            let sources = evidence::sources(&defs, &order);
            if sources.get(root) != Some(source)
                || (defs.uses_project_file(&order)
                    && !matches!(state.trust, devbox_projects::TrustPreviewStatus::Approved))
            {
                return Err(RuntimeError::StateChanged.into());
            }
            for entry in defs.defs {
                let id = entry.def.id();
                if !sources.contains_key(id) {
                    continue;
                }
                if entry.source == DefinitionSource::ThisPc {
                    local.insert(id.to_owned(), evidence::digest(&entry.def));
                }
                if Some(id) == node {
                    selected = Some(entry.def);
                }
            }
        }
        Ok((
            Checked {
                review: self,
                local,
            },
            selected,
        ))
    }
}

struct Checked {
    review: WorkflowReview,
    local: BTreeMap<String, String>,
}

impl Checked {
    fn current(&self, tx: &Transaction<'_>) -> rusqlite::Result<bool> {
        if !self.review.project.current(tx)?
            || devbox_secrets::sealed_revision(tx)? != self.review.sealed
        {
            return Ok(false);
        }
        let project = self.review.project.project_id();
        let owner = RunOwner::of(Some(project)).key();
        let mut query = tx.prepare_cached(
            "SELECT body FROM runtime_definitions WHERE owner=?1 AND project_id=?2 AND id=?3",
        )?;
        for (id, expected) in &self.local {
            let body = query
                .query_row([&owner, project, id], |r| r.get::<_, String>(0))
                .optional()?;
            let Some(def) = body.and_then(|b| serde_json::from_str::<RunDef>(&b).ok()) else {
                return Ok(false);
            };
            if evidence::digest(&def) != *expected {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

#[derive(Clone)]
pub(crate) struct Admission {
    permit: DeliveryPermit,
    checked: Arc<Checked>,
}

impl Admission {
    pub(super) async fn new(
        service: &RuntimeService,
        graph: &PreparedGraph,
        permit: DeliveryPermit,
        review: WorkflowReview,
    ) -> R<Self> {
        if graph.owner.project_id() != Some(review.project.project_id())
            || graph.agent_test != review.selection.is_none()
            || review.selection.as_ref().is_some_and(|(id, source)| {
                graph.nodes.last().map(RunDef::id) != Some(id.as_str())
                    || graph.sources.get(id) != Some(source)
            })
        {
            return Err(RuntimeError::StateChanged.into());
        }
        let (checked, _) = review.check(service, None).await?;
        Ok(Self {
            permit,
            checked: Arc::new(checked),
        })
    }

    pub(crate) fn request(&self) -> uuid::Uuid {
        self.permit.request()
    }

    pub(crate) async fn check_file(&self, service: &RuntimeService) -> R<()> {
        self.checked
            .review
            .current_file(&service.projects)
            .await
            .map(drop)
    }

    pub(crate) fn permits(&self, tx: &Transaction<'_>) -> rusqlite::Result<bool> {
        Ok(self.permit.permits(tx)? && self.checked.current(tx)?)
    }

    pub(crate) fn node(&self, graph: &PreparedGraph, path: &str) -> R<NodeReview> {
        Ok(NodeReview {
            review: self.checked.review.clone(),
            folder: graph
                .folder_ids
                .get(path)
                .ok_or(RuntimeError::StateChanged)?
                .clone(),
            branch: graph
                .workflow_branches
                .get(path)
                .ok_or(RuntimeError::StateChanged)?
                .clone(),
        })
    }
}

/// A copy worker owns this check while waiting on the Windows path probes.
/// It never takes the caller's run lock or starts another graph.
pub(crate) struct CopyReview {
    pub(crate) admission: Admission,
    projects: Arc<ProjectsService>,
    folders: FolderCheck,
    id: String,
    path: String,
    node: NodeReview,
}

impl CopyReview {
    pub(crate) fn new(
        service: &RuntimeService,
        admission: &Admission,
        graph: &PreparedGraph,
        def: &RunDef,
    ) -> R<Self> {
        let path = crate::personal::stored_folder(def);
        Ok(Self {
            admission: admission.clone(),
            projects: service.projects.clone(),
            folders: service.folders,
            id: def.id().into(),
            path: path.into(),
            node: admission.node(graph, path)?,
        })
    }

    pub(crate) async fn check(&self, db: &Db, execution: &ExecutionConfig) -> R<()> {
        self.node
            .location(self.folders, execution, &self.id, &self.path)
            .await?;
        self.node.review.current_file(&self.projects).await?;
        let admission = self.admission.clone();
        if !db
            .read(move |tx| admission.permits(tx))
            .await
            .internal("review Windows copy")?
        {
            return Err(RuntimeError::StateChanged.into());
        }
        Ok(())
    }
}

/// Only this part survives a restart for a wrapper with secret references.
/// No command, environment or plaintext is saved in the review.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct NodeReview {
    review: WorkflowReview,
    folder: String,
    branch: Option<(String, String)>,
}

impl NodeReview {
    async fn location(
        &self,
        folders: FolderCheck,
        execution: &ExecutionConfig,
        id: &str,
        path: &str,
    ) -> R<()> {
        folders
            .unchanged(&execution.paths, id, path, Some(&self.folder))
            .await?;
        if checkout(path).await? != self.branch {
            return Err(RuntimeError::StateChanged.into());
        }
        Ok(())
    }

    pub(crate) async fn resolve(
        &self,
        service: &RuntimeService,
        stored: &run_store::StoredRun,
    ) -> R<zeroize::Zeroizing<Vec<u8>>> {
        let run = &stored.run;
        let path = stored
            .source_cwd
            .as_deref()
            .ok_or(RuntimeError::StateChanged)?;
        self.location(service.folders, service.execution()?, &run.def_id, path)
            .await?;
        if run.project_id.as_deref() != Some(self.review.project.project_id()) {
            return Err(RuntimeError::StateChanged.into());
        }
        let (checked, selected) = self
            .review
            .clone()
            .check(service, Some(&run.def_id))
            .await?;
        let def = selected.ok_or(RuntimeError::StateChanged)?;
        if !crate::secret_input::requires(&def) {
            return Err(RuntimeError::StateChanged.into());
        }
        let expected = stored.clone();
        service
            .checked_payload(&def, move |tx| {
                let Some(current) = run_store::get(tx, &expected.run.id)? else {
                    return Ok(false);
                };
                Ok(current.run.state.is_live()
                    && current.run.started_ms == expected.run.started_ms
                    && current.run.project_id == expected.run.project_id
                    && current.run.def_id == expected.run.def_id
                    && current.source_cwd == expected.source_cwd
                    && current.secret_definition == expected.secret_definition
                    && checked.current(tx)?)
            })
            .await
    }
}
