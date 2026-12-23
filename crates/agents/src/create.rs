use crate::{
    model::*,
    service::{AgentsService, Result, changed, now_ms},
    state::AgentState,
    store,
    tracker::Binding,
};
use devbox_protocol::{Fail, Internal};
use std::{collections::HashSet, path::Path, sync::Arc};

fn allocate_port(tasks: &[AgentTask]) -> std::result::Result<u16, AgentsError> {
    allocate_port_from(tasks, 20000)
}
fn allocate_port_from(tasks: &[AgentTask], start: u16) -> std::result::Result<u16, AgentsError> {
    let used: HashSet<_> = tasks
        .iter()
        .filter(|t| t.state != AgentState::Closed)
        .map(|t| t.port)
        .collect();
    for base in (u32::from(start)..=65520).step_by(10) {
        let base = base as u16;
        if used.contains(&base) {
            continue;
        }
        let listeners: std::io::Result<Vec<_>> = (base..=base + 9)
            .map(|p| std::net::TcpListener::bind(("127.0.0.1", p)))
            .collect();
        if listeners.is_ok() {
            return Ok(base);
        }
    }
    Err(AgentsError::InvalidInput)
}
impl AgentsService {
    pub async fn create(self: &Arc<Self>, p: CreateAgentTask) -> Result<AgentTask> {
        let snapshot = self
            .projects
            .setup_snapshot(&p.project_id)
            .await
            .map_err(project_trust_failure)?;
        self.create_with_snapshot(p, snapshot).await
    }

    /// Composite launch supplies the same approved configuration as its terminals.
    pub async fn create_with_snapshot(
        self: &Arc<Self>,
        p: CreateAgentTask,
        snapshot: devbox_projects::trust::SetupSnapshot,
    ) -> Result<AgentTask> {
        crate::limits::input(&p.prompt)?;
        let title = crate::plan::checked_title(&p.title)?.to_owned();
        // A branch name the client gave is checked like the title, before anything is looked up or
        // reserved. It names the branch of a work folder, so a task without one has nothing to name.
        let given = match p.branch.as_deref() {
            Some(_) if !p.worktree => return Err(AgentsError::InvalidInput.into()),
            Some(name) => Some(crate::plan::explicit_slug(name)?.to_owned()),
            None => None,
        };
        // The CLI is looked up before the reservation lock, so a slow shell does not hold up
        // other starts. Its result is checked below, in its usual place.
        let profile = crate::profile::resolve(&self.profiles, &p.profile);
        let tool = match &profile {
            Some(profile) => self.resolve_tool(profile).await,
            None => Ok(None),
        };
        let _reservation = self.reservations.lock().await;
        let project = self
            .projects
            .get(&p.project_id)
            .await
            .map_err(|e| Fail::Internal(format!("agent project: {e:?}")))?
            .ok_or_else(|| AgentsError::ProjectNotFound {
                id: p.project_id.clone(),
            })?;
        let profile = profile.ok_or_else(|| AgentsError::ProfileNotFound {
            id: p.profile.clone(),
        })?;
        // A missing CLI ends the start here, before any task, branch or worktree exists.
        let tool = tool?;
        crate::antigravity_service::work_folder_check(&profile, p.worktree)?;
        crate::first_instruction::admit(&profile, &p.prompt)?;
        crate::prompt_arg::admit(&profile, &p.prompt)?;
        if snapshot.project_id() != p.project_id || snapshot.canonical_path() != project.path {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        let base = match p.base_branch {
            Some(b) => b,
            None => devbox_git::current_branch(Path::new(&project.path))
                .await
                .map_err(git_failure)?
                .ok_or(AgentsError::InvalidInput)?,
        };
        devbox_git::run::resolve(Path::new(&project.path), &base)
            .await
            .map_err(|error| match error {
                devbox_git::GitError::Failed { .. } => AgentsError::InvalidInput.into(),
                other => git_failure(other),
            })?;
        // A branch `agent/a/b` takes `a` as well: Git cannot make `agent/a` while `agent/a/…` exists.
        let branches = devbox_git::branches(Path::new(&project.path))
            .await
            .map_err(git_failure)?;
        if p.worktree && branches.iter().any(|branch| branch == "agent") {
            return Err(AgentsError::BranchExists {
                branch: "agent".into(),
            }
            .into());
        }
        let mut taken: HashSet<String> = branches
            .into_iter()
            .filter_map(|b| {
                b.strip_prefix("agent/")?
                    .split('/')
                    .next()
                    .map(str::to_owned)
            })
            .collect();
        let now = now_ms();
        let id = format!("a{}", uuid::Uuid::new_v4().simple());
        // Before the task is written: a start of the watcher tried again meanwhile must know it.
        self.note_created(&id);
        // pi starts the session devbox names, so the task has it before anything is launched.
        let session_id = (profile.hooks == crate::profile::Hooks::Pi)
            .then(|| uuid::Uuid::new_v4().hyphenated().to_string());
        let repo = std::path::PathBuf::from(&project.path);
        let svc = self.clone();
        let hub = self.hub.clone();
        let handle = tokio::runtime::Handle::current();
        let prep_project = project.clone();
        let committed_reservation = self.background.token();
        let committed = self
            .db
            .write_checked_with_commit(
                move |tx| {
                    let project_exists: bool = tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM projects_projects WHERE id=?1)",
                        [&project.id],
                        |row| row.get(0),
                    )?;
                    if !project_exists {
                        return Ok(Err(AgentsError::ProjectNotFound { id: project.id }));
                    }
                    let existing = store::list(tx, i64::MIN)?;
                    for task in &existing {
                        if task.owner_project().ok() == Some(project.id.as_str())
                            && let Some(branch) = &task.branch
                            && let Some(slug) = branch.strip_prefix("agent/")
                        {
                            taken.insert(slug.into());
                        }
                    }
                    let (branch, worktree) = if p.worktree {
                        let (slug, path) = match crate::plan::choose(
                            &repo,
                            &title,
                            now as u64,
                            given.as_deref(),
                            &mut taken,
                        ) {
                            Ok(chosen) => chosen,
                            Err(e) => return Ok(Err(e)),
                        };
                        (
                            Some(
                                crate::plan::branch_for(&slug)
                                    .map_err(|_| rusqlite::Error::InvalidQuery)?,
                            ),
                            Some(path.to_string_lossy().into_owned()),
                        )
                    } else {
                        (None, None)
                    };
                    if let Err(e) =
                        crate::antigravity_service::hooks_folder_free(&profile, worktree.as_deref())
                    {
                        return Ok(Err(e));
                    }
                    let port = match allocate_port(&existing) {
                        Ok(v) => v,
                        Err(e) => return Ok(Err(e)),
                    };
                    let first_instruction =
                        crate::first_instruction::queued(&profile, &p.prompt, now);
                    let task = AgentTask {
                        id,
                        project_id: Some(project.id),
                        title,
                        profile: profile.id.clone(),
                        base_branch: Some(base),
                        branch,
                        worktree_path: worktree.clone(),
                        workdir: worktree.unwrap_or(project.path),
                        session_id,
                        terminal_id: None,
                        tool_exited: false,
                        state: AgentState::Preparing,
                        reason: None,
                        attention: None,
                        port,
                        prompt: p.prompt,
                        follow_ups: vec![],
                        tokens: None,
                        pr_url: None,
                        closed_how: None,
                        created_ms: now,
                        updated_ms: now,
                        closed_ms: None,
                        closed_commits: None,
                        closed_head_oid: None,
                        closed_merge_oid: None,
                        cleanup_error: None,
                        tokens_truncated: false,
                        activity_seq: 0,
                        // The launch below starts now; pi says when it reads its input.
                        starting_since_ms: (profile.hooks == crate::profile::Hooks::Pi)
                            .then_some(now),
                        first_instruction,
                        location: if p.worktree {
                            TaskLocation::Worktree
                        } else {
                            TaskLocation::Project
                        },
                    };
                    if let Err(error) = crate::limits::serialized(&task, crate::limits::TASK_BYTES)
                    {
                        return Ok(Err(match error {
                            Fail::Domain(error) => error,
                            Fail::Internal(_) => AgentsError::InvalidInput,
                        }));
                    }
                    store::put(tx, &task)?;
                    let mut binding = Binding::new(now);
                    binding.launch_id = Some(uuid::Uuid::new_v4().simple().to_string());
                    // agy gets no prompt argument: its first launch waits at its prompt for an
                    // instruction, like a resumed session's (`Binding::resumed_session`).
                    binding.resumed_session = profile.hooks == crate::profile::Hooks::Antigravity;
                    store::put_binding(tx, &task.id, &binding)?;
                    Ok(Ok((task, profile)))
                },
                move |(task, profile), rev| {
                    let _tracked_reservation = committed_reservation;
                    if task.first_instruction.is_some() {
                        tracing::info!(agent = %task.id, outcome = "queued", "first instruction");
                    }
                    changed(&hub, task, rev, false);
                    let task = task.clone();
                    let profile = profile.clone();
                    let background = svc.background.clone();
                    let svc = svc.clone();
                    let _entered = handle.enter();
                    background.spawn(async move {
                        if let Err(error) = svc
                            .prepare(&task, &profile, tool.as_ref(), &prep_project, &snapshot)
                            .await
                        {
                            tracing::error!(?error,agent=%task.id,"agent preparation failed");
                            let _ = svc.preparation_failed(&task.id, &error).await;
                        }
                    });
                },
            )
            .await
            .internal("reserve agent")?
            .map_err(Fail::Domain)?;
        Ok(committed.0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocate_port_skips_blocks_with_a_listening_port() {
        // Keep the fourth listener from the probe so another test cannot claim it in between.
        let (base, listener) = (20000..65520)
            .step_by(10)
            .find_map(|base| {
                let mut block = (base..=base + 9)
                    .map(|port| std::net::TcpListener::bind(("127.0.0.1", port)))
                    .collect::<std::io::Result<Vec<_>>>()
                    .ok()?;
                Some((base, block.swap_remove(3)))
            })
            .expect("available owned block");
        assert!(allocate_port_from(&[], base).expect("owned fixture") >= base + 10);
        drop(listener);
    }
}
