//! The daemon chooses a request id when it writes the delivery. The last
//! node of this graph uses that same identity, even if its reply is lost.
use super::*;
use crate::service::project_error;
use devbox_workflows::DeliveryPermit;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

mod review;
pub use review::WorkflowReview;
pub(crate) use review::{Admission, CopyReview, NodeReview};

#[cfg(test)]
mod tests;

/// An opaque preview, never deserialized from the app. Only identifiers and a
/// fingerprint survive a preview; the executable graph is prepared again.
pub struct WorkflowCheck {
    project: String,
    definition: String,
    marker: String,
    review: WorkflowReview,
    ids: Vec<String>,
    path: String,
    windows: bool,
}
impl WorkflowCheck {
    pub fn marker(&self) -> &str {
        &self.marker
    }
    pub fn uses_credentials(&self, credentials: &[u8; 32]) -> bool {
        self.review.sealed() == credentials
    }
    pub fn path(&self) -> &str {
        &self.path
    }
    pub fn windows(&self) -> bool {
        self.windows
    }
    pub fn definitions(&self) -> Vec<&str> {
        self.ids.iter().map(String::as_str).collect()
    }
}

/// A dependency can switch a worktree without replacing its directory. The
/// approval still belongs to the selected branch. Local non-Git definitions
/// remain available and never receive a claim of verified source equality.
async fn checkout(path: &str) -> R<Option<(String, String)>> {
    let at = std::path::Path::new(path);
    if let Some(identity) = devbox_git::verification::root_identity(at).await {
        let branch = devbox_git::current_branch(at)
            .await
            .map_err(|_| RuntimeError::StateChanged)?
            .ok_or(RuntimeError::StateChanged)?;
        return Ok(Some((identity, branch)));
    }
    for ancestor in at.ancestors() {
        if tokio::fs::try_exists(ancestor.join(".git"))
            .await
            .unwrap_or(true)
        {
            return Err(RuntimeError::StateChanged.into());
        }
    }
    Ok(None)
}

async fn remember_branches(graph: &mut PreparedGraph) -> R<()> {
    for path in graph.folder_ids.keys() {
        graph
            .workflow_branches
            .insert(path.clone(), checkout(path).await?);
    }
    Ok(())
}

pub(super) async fn validate_step(graph: &PreparedGraph, path: &str) -> R<()> {
    if graph.workflow_request.is_some()
        && graph.workflow_branches.get(path) != Some(&checkout(path).await?)
    {
        return Err(RuntimeError::StateChanged.into());
    }
    Ok(())
}

impl RuntimeService {
    pub async fn prepare_workflow_check(
        &self,
        project: &str,
        definition: &str,
    ) -> R<WorkflowCheck> {
        Ok(self.workflow_graph(project, definition).await?.0)
    }

    async fn workflow_graph(
        &self,
        project: &str,
        definition: &str,
    ) -> R<(WorkflowCheck, PreparedGraph)> {
        let mut graph = self
            .authorize_run_graph(&StartRun {
                owner: None,
                project_id: Some(project.into()),
                id: definition.into(),
                worktree: None,
            })
            .await?;
        graph.folder_ids = self.folder_ids(graph.nodes.iter()).await;
        remember_branches(&mut graph).await?;
        let Some(root @ RunDef::Task(_)) = graph.nodes.last() else {
            return Err(RuntimeError::StateChanged.into());
        };
        let ids = graph.ids().into_iter().map(str::to_owned).collect();
        let path = crate::personal::stored_folder(root).to_owned();
        let folders = graph
            .folder_ids
            .iter()
            .map(|(key, value)| (key.as_str(), value))
            .collect::<BTreeMap<_, _>>();
        if graph
            .nodes
            .iter()
            .any(|d| !folders.contains_key(crate::personal::stored_folder(d)))
        {
            return Err(RuntimeError::StateChanged.into());
        }
        let (registration, trust) = self
            .projects
            .reviewed_run_config(project)
            .await
            .map_err(project_error)?;
        let sealed = self
            .db
            .read(devbox_secrets::sealed_revision)
            .await
            .internal("review workflow credentials")?;
        let source = graph
            .sources
            .get(definition)
            .ok_or(RuntimeError::StateChanged)?;
        let review = WorkflowReview::graph(registration, sealed, definition, source);
        let bytes = serde_json::to_vec(&(
            project,
            definition,
            &folders,
            &graph.workflow_branches,
            &graph.sources,
            undo::fingerprint(&graph, definition),
            &review,
            trust.trust,
        ))
        .internal("identify reviewed check")?;
        let preview = WorkflowCheck {
            project: project.into(),
            definition: definition.into(),
            marker: format!("{:x}", Sha256::digest(bytes)),
            review,
            path,
            ids,
            windows: !graph.windows.is_empty(),
        };
        Ok((preview, graph))
    }

    pub async fn start_workflow_check(
        &self,
        check: WorkflowCheck,
        request: DeliveryPermit,
    ) -> R<Run> {
        let (fresh, graph) = self
            .workflow_graph(&check.project, &check.definition)
            .await?;
        if fresh.marker != check.marker {
            return Err(RuntimeError::StateChanged.into());
        }
        self.submit_workflow_graph(graph, request, check.review, None)
            .await
    }

    pub(crate) async fn submit_workflow_graph(
        &self,
        mut graph: PreparedGraph,
        delivery: DeliveryPermit,
        review: WorkflowReview,
        agent_branch: Option<&str>,
    ) -> R<Run> {
        let request = delivery.request();
        if request.get_version_num() != 4 || !matches!(graph.nodes.last(), Some(RunDef::Task(_))) {
            return Err(RuntimeError::StateChanged.into());
        }
        let _guard = self.run_lock(&format!("workflow:{request}")).await;
        match self.stored(&request.simple().to_string()).await {
            Err(Fail::Domain(RuntimeError::RunNotFound { .. })) => {}
            Ok(_) => return Err(RuntimeError::StateChanged.into()),
            Err(other) => return Err(other),
        }
        if graph.agent_test {
            graph.folder_ids = self.folder_ids(graph.nodes.iter()).await;
            remember_branches(&mut graph).await?;
            if agent_branch.is_none()
                || graph
                    .workflow_branches
                    .values()
                    .any(|target| target.as_ref().map(|(_, b)| b.as_str()) != agent_branch)
            {
                return Err(RuntimeError::StateChanged.into());
            }
        }
        if graph.nodes.iter().any(|d| {
            !graph
                .folder_ids
                .contains_key(crate::personal::stored_folder(d))
        }) {
            return Err(RuntimeError::StateChanged.into());
        }
        graph.origin = crate::evidence_model::RunOrigin::Workflow;
        graph.workflow_request = Some(Admission::new(self, &graph, delivery, review).await?);
        self.start_prepared_graph(graph).await
    }
}
