//! A named collection of registered projects. Preparation is coordinated by the daemon,
//! which holds the operation guard while validating and starting the requested members.
mod model;
mod store;
#[cfg(test)]
mod tests;
mod validation;

use crate::{ListProjects, ProjectsService};
use devbox_core::current_rev;
use devbox_protocol::{Done, Exporter, Fail, Internal, method, topic};
pub use model::*;
use rusqlite::Transaction;
use tokio::sync::OwnedMutexGuard;

method!(pub WorkspacesList = "workspaces.list", query, ListProjects => WorkspaceList, WorkspaceError);
method!(pub WorkspacesSave = "workspaces.save", mutation(always), WorkspaceDraft => Workspace, WorkspaceError);
method!(pub WorkspacesStatus = "workspaces.status", query, WorkspaceKey => WorkspaceStatus, WorkspaceError);
method!(pub WorkspacesPrepare = "workspaces.prepare", mutation(always), WorkspaceAction => WorkspaceStatus, WorkspaceError);
method!(pub WorkspacesRemove = "workspaces.remove", mutation(always), WorkspaceDelete => Done, WorkspaceError);
topic!(pub WorkspacesChangedTopic = "workspaces.changed", WorkspaceChanged);

pub(crate) fn export<X: Exporter>(x: &mut X) {
    x.method::<WorkspacesList>();
    x.method::<WorkspacesSave>();
    x.method::<WorkspacesStatus>();
    x.method::<WorkspacesPrepare>();
    x.method::<WorkspacesRemove>();
    x.topic::<WorkspacesChangedTopic>();
}

type R<T> = Result<T, Fail<WorkspaceError>>;

impl ProjectsService {
    /// Keep all preparations, manual assignments and removals mutually exclusive. A
    /// second click never queues a new action behind a potentially slow external start.
    pub fn workspace_lock(&self) -> R<OwnedMutexGuard<()>> {
        self.workspace_writes
            .clone()
            .try_lock_owned()
            .map_err(|_| WorkspaceError::Busy.into())
    }

    pub async fn workspaces(&self) -> R<WorkspaceList> {
        self.db
            .read(|tx| {
                Ok(WorkspaceList {
                    items: store::headers(tx)?,
                    rev: current_rev(tx)?.to_string(),
                })
            })
            .await
            .internal("list workspaces")
    }

    pub async fn workspace(&self, id: &str) -> R<(Workspace, String)> {
        validation::uuid(id)?;
        let id = id.to_owned();
        let (item, rev) = self
            .db
            .read(move |tx| Ok((store::get(tx, &id)?, current_rev(tx)?)))
            .await
            .internal("read workspace")?;
        Ok((item.ok_or(WorkspaceError::NotFound)?, rev.to_string()))
    }

    async fn workspace_write(
        &self,
        f: impl FnOnce(&Transaction<'_>) -> store::Write + Send + 'static,
    ) -> R<(Workspace, u64)> {
        let hub = self.hub.clone();
        // A receipt must be durable before a task can start. Publish changes even if the
        // requesting window was closed between the commit and the response.
        let committed = self
            .db
            .write_checked_with_durability(true, f, move |workspace, rev| {
                hub.publish::<WorkspacesChangedTopic>(
                    rev,
                    &WorkspaceChanged {
                        id: workspace.id.clone(),
                        version: workspace.version,
                        rev: rev.to_string(),
                    },
                );
            })
            .await
            .internal("commit workspace")??;
        Ok(committed)
    }

    pub async fn workspace_save(&self, draft: WorkspaceDraft) -> R<Workspace> {
        validation::draft(&draft)?;
        let (saved, _) = self
            .workspace_write(move |tx| store::save(tx, draft))
            .await?;
        Ok(saved)
    }

    pub async fn workspace_remove(&self, req: WorkspaceDelete) -> R<Done> {
        validation::uuid(&req.id)?;
        let (_, rev) = self
            .workspace_write(move |tx| store::remove(tx, req))
            .await?;
        Ok(Done {
            rev: rev.to_string(),
        })
    }

    pub async fn workspace_claim(
        &self,
        id: &str,
        version: u32,
        claims: Vec<(String, String)>,
    ) -> R<Workspace> {
        validation::uuid(id)?;
        validation::claims(&claims)?;
        let id = id.to_owned();
        let (claimed, _) = self
            .workspace_write(move |tx| store::claim(tx, &id, version, claims))
            .await?;
        Ok(claimed)
    }

    pub async fn workspace_record(
        &self,
        id: &str,
        project_id: &str,
        request: &str,
        task: Option<String>,
        issue: Option<WorkspaceIssue>,
    ) -> R<Workspace> {
        validation::uuid(id)?;
        validation::project(project_id)?;
        validation::uuid(request)?;
        if let Some(task) = &task {
            validation::task(task)?;
        } else if issue.is_none() {
            return Err(WorkspaceError::InvalidInput.into());
        }
        let id = id.to_owned();
        let project = project_id.to_owned();
        let request = request.to_owned();
        let (recorded, _) = self
            .workspace_write(move |tx| store::record(tx, &id, &project, &request, task, issue))
            .await?;
        Ok(recorded)
    }
}
