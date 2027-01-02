use crate::{service::project_error, *};
use devbox_projects::trust::AuthorizedConfig;
use std::path::PathBuf;

/// Internal bridge from the agents domain. No RPC accepts a command or this capability.
pub struct AgentTestRequest {
    pub agent_id: String,
    pub project_id: String,
    pub cwd: PathBuf,
    pub command: String,
    pub snapshot: AuthorizedConfig,
}
impl RuntimeService {
    pub async fn start_agent_test(&self, request: AgentTestRequest) -> R<Run> {
        self.agent_test_graph(request, None, None).await
    }

    pub async fn workflow_agent_test(
        &self,
        request: AgentTestRequest,
        request_id: devbox_workflows::DeliveryPermit,
        expected_branch: String,
        review: WorkflowReview,
    ) -> R<Run> {
        if !review.covers_test(&request.snapshot) {
            return Err(RuntimeError::StateChanged.into());
        }
        self.agent_test_graph(request, None, Some((request_id, expected_branch, review)))
            .await
    }

    pub async fn recheck_agent_test(
        &self,
        request: AgentTestRequest,
        review: crate::evidence_model::RecheckRun,
    ) -> R<Run> {
        self.agent_test_graph(request, Some(review), None).await
    }

    async fn agent_test_graph(
        &self,
        request: AgentTestRequest,
        review: Option<crate::evidence_model::RecheckRun>,
        workflow_request: Option<(devbox_workflows::DeliveryPermit, String, WorkflowReview)>,
    ) -> R<Run> {
        let owner = RunOwner::Project {
            id: request.project_id.clone(),
        };
        let _guard = self.owner_lock(&owner).await;
        if request.snapshot.project_id() != request.project_id
            || request.snapshot.config().agent.test.as_deref() != Some(&request.command)
        {
            return Err(RuntimeError::ProjectTrustRequired {
                id: request.project_id,
            }
            .into());
        }
        self.projects
            .validate_test_snapshot(&request.snapshot)
            .await
            .map_err(project_error)?;
        let def = RunDef::Task(TaskDef {
            id: "[agent] test".into(),
            command: request.command,
            cwd: Some(request.cwd.to_string_lossy().into_owned()),
            ..Default::default()
        });
        let id = def.id().to_owned();
        let mut prepared = crate::graph::prepare(
            self,
            &crate::graph::StartTarget {
                owner,
                id: id.clone(),
                worktree: None,
            },
            request.snapshot.canonical_path(),
            MergedDefinitions {
                defs: vec![Definition {
                    source: DefinitionSource::ProjectFile,
                    def,
                }],
                shadowed: vec![],
            },
            &[id],
        )
        .await?;
        prepared.agent_test = true;
        // This stores the agent identity; it is never interpreted as a raw cwd.
        prepared.worktree = Some(request.agent_id);
        if let Some((request, branch, review)) = workflow_request {
            return self
                .submit_workflow_graph(prepared, request, review, Some(&branch))
                .await;
        }
        prepared.origin = crate::evidence_model::RunOrigin::Agent;
        match review {
            Some(p) => self.submit_recheck(p, prepared).await,
            None => self.start_prepared_graph(prepared).await,
        }
    }
}
