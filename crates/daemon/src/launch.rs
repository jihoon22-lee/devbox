//! Compose project configuration with terminal and agent services without domain cycles.
use super::state::Services;
use devbox_agents::{CreateAgentTask, state::AgentState};
use devbox_projects::*;
use devbox_protocol::Fail;
use devbox_terminal::CreateSession;
use futures::{StreamExt, stream};
use std::{path::Path, sync::Arc};

type Result<T> = std::result::Result<T, Fail<ProjectsError>>;

// Only public domain codes enter the launch error. Raw process causes stay in diagnostics.
fn launch_failure<E: devbox_protocol::DomainError>(
    error: Fail<E>,
    result: &LaunchResult,
    resource: &str,
) -> Fail<ProjectsError> {
    let reason = match error {
        Fail::Domain(error) => devbox_protocol::to_wire(&error).code,
        Fail::Internal(reason) => {
            tracing::error!(%reason, resource, "project launch failed");
            "internal".into()
        }
    };
    ProjectsError::LaunchFailed {
        terminals: result.terminals,
        agents: result.agents,
        services: result.services,
        run_ids: result.run_ids.clone(),
        message: format!("{resource}: {reason}"),
    }
    .into()
}

pub async fn launch(s: Arc<Services>, params: LaunchProject) -> Result<LaunchResult> {
    let project = s
        .projects
        .get(&params.id)
        .await?
        .ok_or_else(|| ProjectsError::NotFound {
            id: params.id.clone(),
        })?;
    let snapshot = s.projects.launch_snapshot(&project.id).await?;
    if snapshot.preparation().canonical_path() != project.path {
        return Err(ProjectsError::PathInvalid { path: project.path }.into());
    }
    let config = snapshot.launch().clone();
    // Preflight before the first terminal or agent is created: the project folder, every
    // terminal command and title, every agent profile and prompt, the work folder an agent's
    // tool family needs, then each agent's CLI, the agents' base branch and the services.
    if !tokio::fs::metadata(&project.path)
        .await
        .is_ok_and(|m| m.is_dir())
    {
        return Err(ProjectsError::PathInvalid { path: project.path }.into());
    }
    let mut result = LaunchResult::default();
    for (index, terminal) in config.terminals.iter().enumerate() {
        devbox_terminal::validate_command(terminal.command.as_deref().unwrap_or("bash -l"))
            .map_err(|error| launch_failure(error, &result, &format!("terminal {}", index + 1)))?;
        devbox_terminal::validate_title(&terminal.name)
            .map_err(|error| launch_failure(error, &result, &format!("terminal {}", index + 1)))?;
    }
    let profiles = s.agents.profiles();
    for (index, agent) in config.agents.iter().enumerate() {
        if !profiles
            .items
            .iter()
            .any(|profile| profile.id == agent.tool)
        {
            return Err(ProjectsError::LaunchProfileNotFound {
                id: agent.tool.clone(),
            }
            .into());
        }
        devbox_agents::validate_input(agent.prompt.as_deref().unwrap_or_default())
            .map_err(|error| launch_failure(error, &result, &format!("agent {}", index + 1)))?;
        s.agents
            .admits_prompt(&agent.tool, agent.prompt.as_deref().unwrap_or_default())
            .map_err(|error| launch_failure(error, &result, &format!("agent {}", index + 1)))?;
    }
    // An agent whose tool family keeps its connection beside the work folder needs one.
    for agent in &config.agents {
        if let Err(devbox_agents::AgentsError::WorkFolderRequired { tool }) =
            s.agents.work_folder_required(&agent.tool, agent.worktree)
        {
            return Err(ProjectsError::LaunchWorkFolderRequired { tool }.into());
        }
    }
    // Each agent's CLI, looked up the way its start looks. The start reuses the shell's answer;
    // without one it asks the shell again.
    for agent in &config.agents {
        if let Some(command) = s.agents.missing_tool(&agent.tool).await {
            return Err(ProjectsError::LaunchToolMissing { command }.into());
        }
    }
    let base = if config.agents.is_empty() {
        None
    } else {
        let repo = Path::new(&project.path);
        let branch = devbox_git::current_branch(repo)
            .await
            .map_err(|error| {
                launch_failure(
                    devbox_agents::model::git_failure(error),
                    &result,
                    "agent preflight",
                )
            })?
            .unwrap_or_else(|| "main".into());
        devbox_git::branches(repo).await.map_err(|error| {
            launch_failure(
                devbox_agents::model::git_failure(error),
                &result,
                "agent preflight",
            )
        })?;
        devbox_git::run::resolve(repo, &branch)
            .await
            .map_err(|error| {
                launch_failure(
                    devbox_agents::model::git_failure(error),
                    &result,
                    "agent preflight",
                )
            })?;
        Some(branch)
    };
    let prepared_services = s
        .runs
        .prepare_launch_snapshot(&snapshot)
        .await
        .map_err(|error| launch_failure(error, &result, "service preflight"))?;
    for (index, terminal) in config.terminals.into_iter().enumerate() {
        let created = s
            .terminal
            .create_launched(CreateSession {
                project_id: Some(project.id.clone()),
                cwd: None,
                title: Some(terminal.name),
                command: terminal.command,
                attach_zellij: None,
            })
            .await
            .map_err(|error| launch_failure(error, &result, &format!("terminal {}", index + 1)))?;
        result.terminal_ids.push(created.id);
        result.terminals += 1;
    }
    for (index, agent) in config.agents.into_iter().enumerate() {
        // Existing agents.create owns branch/slug collision handling and preparation lifecycle.
        s.agents
            .create_with_snapshot(
                CreateAgentTask {
                    project_id: project.id.clone(),
                    title: format!("시작 구성 {}", index + 1),
                    profile: agent.tool,
                    base_branch: base.clone(),
                    worktree: agent.worktree,
                    prompt: agent.prompt.unwrap_or_default(),
                    branch: None,
                },
                snapshot.preparation().clone(),
            )
            .await
            .map_err(|error| launch_failure(error, &result, &format!("agent {}", index + 1)))?;
        result.agents += 1;
    }
    if let Some(prepared) = prepared_services {
        let mut started = Vec::new();
        let outcome = s
            .runs
            .start_prepared_graph_reporting(prepared, &mut started)
            .await;
        for run in started {
            if run.kind == devbox_runtime::RunKind::Service {
                result.services += 1;
            }
            result.run_ids.push(run.id);
        }
        outcome.map_err(|error| launch_failure(error, &result, "service"))?;
    }
    result.rev = s.db.rev().to_string();
    Ok(result)
}

pub async fn summary(s: Arc<Services>, _: SummaryProjects) -> Result<ProjectSummaryList> {
    let projects = s.projects.list(ListProjects {}).await?.items;
    let (terminals, agents) = tokio::try_join!(
        async {
            s.terminal
                .all_sessions(None)
                .await
                .map_err(|error| Fail::Internal(format!("project terminal summary: {error:?}")))
        },
        async {
            s.agents
                .all_tasks(Some(0))
                .await
                .map_err(|error| Fail::Internal(format!("project agent summary: {error:?}")))
        }
    )?;
    let mut items = stream::iter(projects.into_iter().enumerate().map(|(index, project)| {
        let terminals = &terminals;
        let agents = &agents;
        async move {
            let mut item = ProjectSummary {
                id: project.id.clone(), branch: None, dirty: None, ahead: None, behind: None,
                terminals: terminals.iter().filter(|terminal| terminal.alive && terminal.project_id.as_deref() == Some(&project.id)).count() as u32,
                agents: ProjectAgentCounts {
                    open: agents.iter().filter(|agent| agent.project_id.as_deref() == Some(project.id.as_str()) && agent.state != AgentState::Closed).count() as u32,
                    attention: agents.iter().filter(|agent| agent.project_id.as_deref() == Some(project.id.as_str()) && agent.state != AgentState::Closed && devbox_agents::state::is_attention(agent.state)).count() as u32,
                }, error: None,
            };
            let path = Path::new(&project.path);
            if !tokio::fs::metadata(path).await.is_ok_and(|m| m.is_dir()) {
                item.error = Some(ProjectSummaryIssue { message: "projects.path_invalid".into() });
            } else {
                match devbox_git::status(path).await {
                    Ok(status) => {
                        item.branch = status.branch;
                        item.dirty = Some(!status.clean);
                        item.ahead = Some(status.ahead);
                        item.behind = Some(status.behind);
                    }
                    Err(devbox_git::GitError::NotRepo)
                        if tokio::fs::symlink_metadata(path.join(".git"))
                            .await
                            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound) => {
                        item.dirty = Some(false);
                        item.ahead = Some(0);
                        item.behind = Some(0);
                    }
                    Err(error) => {
                        tracing::warn!(project = %project.id, ?error, "project Git summary unavailable");
                        item.error = Some(ProjectSummaryIssue { message: devbox_protocol::to_wire(&error).code });
                    }
                }
            }
            (index, item)
        }
    })).buffer_unordered(4).collect::<Vec<_>>().await;
    items.sort_by_key(|(index, _)| *index);
    Ok(ProjectSummaryList {
        items: items.into_iter().map(|(_, item)| item).collect(),
    })
}
