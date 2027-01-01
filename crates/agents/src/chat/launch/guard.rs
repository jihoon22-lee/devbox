//! Checks that must still hold when the host takes over.
use super::{
    AgentTask, AgentsService, ChatRow, Instant, LaunchError, Open, Path, StartFile, ToolProfile,
    adapter, tool_line,
};
use crate::{
    AgentsError, StartBinding, TaskLocation,
    chat::{command::prepare_probe, model::UsedTrust, probe::rpc_version, wire::TrustAnswer},
    command_path::ResolvedCommand,
    service::Result as AgentResult,
};
use devbox_projects::trust::SetupSnapshot;

/// Consumed by generation one, even if the actor first waits for another tool.
#[derive(Default)]
pub(crate) struct Admission {
    pub tool: Option<ResolvedCommand>,
    pub bound: Option<Box<BoundOpening>>,
}

pub(crate) struct BoundOpening {
    pub guard: StartBinding,
    pub setup: SetupSnapshot,
    pub checkout: Option<String>,
}

/// The folder settings used by the tool and the user's permission selection.
/// The actor's original ChatRow predates last_look and cannot supply these.
pub(super) struct OpeningTrust {
    used: UsedTrust,
    once: Option<TrustAnswer>,
    permission: Option<String>,
}

impl OpeningTrust {
    pub(super) fn of(chat: &ChatRow, open: Open) -> Self {
        Self {
            used: UsedTrust {
                settings: open.trust,
                shown: open.shown,
            },
            once: chat.record.generation_trust.clone(),
            // recall can supply a mode from the command that the UI never offers.
            permission: chat.record.opening.permission.clone(),
        }
    }
}

impl BoundOpening {
    pub(super) async fn confirm(
        &self,
        svc: &AgentsService,
        chat: &ChatRow,
        task: &AgentTask,
        start: &StartFile,
        trust: &OpeningTrust,
    ) -> AgentResult<()> {
        let (profile, _) = svc.chat_profile(task, &chat.record.tool)?;
        if task.owner_project().ok() != Some(self.setup.project_id())
            || chat.record.folder != task.workdir
            || start.folder != Path::new(&task.workdir)
            || start.prepare != self.setup.setup()
        {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        self.guard.validate(svc, &profile, &self.setup).await?;
        // Settings in a new worktree can change independently of its project.
        let (used, once) = svc
            .task_trust(
                (task, &chat.record.tool),
                &start.folder,
                trust.permission.as_deref(),
                trust.once.clone(),
                false,
                true,
            )
            .await?
            .used()?;
        if used != trust.used || once != trust.once {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        match (task.location, self.checkout.as_deref()) {
            (TaskLocation::Project, None) if task.workdir == self.guard.path() => Ok(()),
            (TaskLocation::Worktree, Some(id)) => self.guard.confirm_folder(svc, task, id).await,
            _ => Err(AgentsError::UnsafeWorktree.into()),
        }
    }
}

const UNSUPPORTED: &str = "MCP 서버를 끌 수 있는 omp 버전인지 확인하지 못해 설정 없이 열 수 없습니다. omp 19.8.0 이상을 설치하고 다시 확인하세요.";

pub(super) async fn selector(
    profile: &ToolProfile,
    seen: Option<ResolvedCommand>,
    mut version: Option<String>,
    data: &Path,
    home: &Path,
    until: Instant,
) -> std::result::Result<Option<String>, LaunchError> {
    if version.is_none() {
        let mut line = tool_line(profile, seen, &[]);
        if prepare_probe(&mut line, profile, adapter::Family::Omp, home).is_some() {
            version = rpc_version(
                adapter::Family::Omp,
                &line,
                &data.join("agent-probe"),
                until,
            )
            .await;
        }
    }
    supported(version)
}

fn supported(version: Option<String>) -> std::result::Result<Option<String>, LaunchError> {
    if version
        .as_deref()
        .and_then(|v| adapter::older(v, adapter::omp::OMP_MIN_VERSION))
        != Some(false)
    {
        return Err(LaunchError::Refused {
            text: UNSUPPORTED.into(),
        });
    }
    Ok(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_unsupported_or_unknown_versions_cannot_select_mcp() {
        for version in [None, Some("older"), Some("19.4.1")] {
            assert!(supported(version.map(Into::into)).is_err());
        }
        assert!(supported(Some("19.8.0".into())).is_ok());
    }
}
