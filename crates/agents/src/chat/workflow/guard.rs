//! Only an already open, owned chat may be targeted. External reads happen
//! outside the writer. The database watermark is checked before those reads,
//! after them, and in the actor transaction that consumes the request.
use super::{WorkTarget, eligible, status};
use crate::{
    AgentTask, AgentsError, AgentsService, TaskLocation,
    chat::{
        model::ChatProcess,
        settings,
        store::{self as chats, ChatRow},
        trust::answer_key,
    },
    delegation::{again, calls::Grant},
    model::project_trust_failure,
    service::Result,
    state::AgentState,
};
use devbox_harness::settings_hash::{FolderId, of_worktree, same_folder};
use devbox_projects::TrustPreviewStatus;
use devbox_protocol::Internal;
use rusqlite::{OptionalExtension, Transaction, params};
use sha2::{Digest, Sha256};
use std::path::Path;

pub(in crate::chat) struct Guard {
    pub target: WorkTarget,
    key: String,
    state: String,
}

fn digest(value: &impl serde::Serialize) -> rusqlite::Result<String> {
    let bytes = serde_json::to_vec(value)
        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

/// Both the active source and its eventual outcome must belong to this live chat.
pub(super) fn online(chat: &ChatRow, task: &AgentTask) -> bool {
    let r = &chat.record;
    eligible(task)
        && task.id == chat.id
        && !task.tool_exited
        && task.closed_ms.is_none()
        && chat.generation > 0
        && r.process == ChatProcess::On
        && r.started
        && r.sent_write == r.written
        && r.failure.is_none()
        && r.awaiting_turn.is_none()
        && !r.lost_turn
        && r.direct.is_none()
        && r.paused.is_none()
        && r.capacity_pause.is_none()
        && r.blocked_reopen.is_none()
        && !r.folder_held
        && !r.folder_changed
        && !r.interrupted_under_trust
        && r.stopping.is_none()
        && !r.interrupting
        && r.interrupt_delivery.is_none()
        && r.stop_answers.is_empty()
        && (r.sends == 0 || r.stopped < r.sends)
        && r.compacting.is_none()
        && r.pending.is_empty()
        && r.asked.is_none()
        && settings::setting(r).is_none()
        && !matches!(r.grant, Some(Grant::Waiting(_)))
        && r.generation_trust.is_none()
        && !r.not_found
        && r.folder == task.workdir
        && r.trust.is_some()
        && r.open.as_ref().is_some_and(|open| {
            open.generation == chat.generation && open.folder == Path::new(&r.folder)
        })
}

fn ready(chat: &ChatRow, task: &AgentTask) -> bool {
    task.state == AgentState::Idle
        && chat.record.turn.is_none()
        && chat.record.work.as_ref().is_none_or(Vec::is_empty)
        && online(chat, task)
}

pub(super) fn available(
    tx: &Transaction<'_>,
    chat: &ChatRow,
    task: &AgentTask,
) -> rusqlite::Result<bool> {
    if !ready(chat, task)
        || !chats::unfinished(tx, &chat.id)?.is_empty()
        || !chats::open_requests(tx, &chat.id)?.is_empty()
        || !status::settled(tx, task, chat)?
        || again::room(tx, &chat.id)?.is_err()
        || tx
            .prepare_cached("SELECT 1 FROM agents_children WHERE task=?1")?
            .exists([&chat.id])?
    {
        return Ok(false);
    }
    Ok(true)
}

fn stamp(
    tx: &Transaction<'_>,
    chat: &ChatRow,
    task: &AgentTask,
    key: &str,
) -> rusqlite::Result<Option<String>> {
    if !available(tx, chat, task)? {
        return Ok(None);
    }
    let Some((path, project)) = tx
        .query_row(
            "SELECT p.path,p.added_ms,t.canonical_path,t.digest,t.scope_version,t.approved_ms
         FROM projects_projects p LEFT JOIN projects_command_trust t ON t.project_id=p.id
         WHERE p.id=?1",
            [&task.project_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    (
                        r.get::<_, i64>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, Option<u32>>(4)?,
                        r.get::<_, Option<i64>>(5)?,
                    ),
                ))
            },
        )
        .optional()?
    else {
        return Ok(None);
    };
    let folder = tx.query_row(
        "SELECT inode,answer,files,answered_ms FROM agents_folder_trust WHERE tool=?1 AND path=?2",
        params![key, path],
        |r| Ok((r.get::<_,String>(0)?, r.get::<_,String>(1)?, r.get::<_,String>(2)?, r.get::<_,i64>(3)?)),
    ).optional()?;
    let delegation = tx
        .query_row(
            "SELECT version,enabled FROM agents_delegation WHERE parent=?1",
            [&task.id],
            |r| Ok((r.get::<_, u32>(0)?, r.get::<_, bool>(1)?)),
        )
        .optional()?;
    let r = &chat.record;
    let ownership = (
        &task.id,
        task.created_ms,
        &task.project_id,
        &task.profile,
        task.location,
        &task.workdir,
        &task.worktree_path,
        &task.base_branch,
        &task.branch,
        task.activity_seq,
    );
    let connection = (
        chat.generation,
        &r.tool,
        &r.folder_identity,
        &r.open,
        &r.trust,
        &r.conversation,
        &r.chosen,
        &r.reported,
        r.settings_version,
        &r.version,
    );
    let latest = status::latest(tx, &task.id)?;
    let watermark = (chat.change, r.head, r.sends, r.turned, r.stopped, latest);
    digest(&(
        ownership, connection, watermark, path, project, folder, delegation,
    ))
    .map(Some)
}

impl Guard {
    pub(in crate::chat) fn agrees(
        &self,
        tx: &Transaction<'_>,
        chat: &ChatRow,
        task: &AgentTask,
    ) -> rusqlite::Result<bool> {
        Ok(stamp(tx, chat, task, &self.key)?.as_ref() == Some(&self.state))
    }

    async fn read(
        svc: &AgentsService,
        chat: &ChatRow,
        task: &AgentTask,
        key: &str,
    ) -> Result<String> {
        let (task, chat, key) = (task.clone(), chat.clone(), key.to_owned());
        svc.db
            .read(move |tx| stamp(tx, &chat, &task, &key))
            .await
            .internal("read workflow approval watermark")?
            .ok_or_else(|| AgentsError::ChatOff {}.into())
    }

    pub(in crate::chat) async fn preview(
        svc: &AgentsService,
        chat: &ChatRow,
        task: &AgentTask,
    ) -> Result<Self> {
        if !ready(chat, task) {
            return Err(AgentsError::ChatOff {}.into());
        }
        let (profile, family) = svc.chat_profile(task, &chat.record.tool)?;
        let key = answer_key(family, &profile.id, profile.acp.as_deref())?;
        let state = Self::read(svc, chat, task, &key).await?;
        let project_id = task.owner_project()?;
        let project = svc
            .projects
            .get(project_id)
            .await
            .map_err(project_trust_failure)?
            .ok_or(AgentsError::UnsafeWorktree)?;
        let work = svc.query_directory(task).await?;
        let owner = Path::new(&project.path);
        let work_id = chat
            .record
            .folder_identity
            .as_deref()
            .ok_or(AgentsError::UnsafeWorktree)?;
        let owner_id = FolderId::of(owner)
            .map_err(|_| AgentsError::UnsafeWorktree)?
            .to_string();
        if work != Path::new(&task.workdir)
            || !same_folder(&work, work_id)
            || !same_folder(owner, &owner_id)
        {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        let base = task.base()?;
        let branch = match task.location {
            TaskLocation::Project
                if owner == work && task.worktree_path.is_none() && task.branch.is_none() =>
            {
                base
            }
            TaskLocation::Worktree
                if owner != work && task.worktree_path.as_ref() == Some(&task.workdir) =>
            {
                task.branch.as_deref().ok_or(AgentsError::NoBaseBranch)?
            }
            _ => return Err(AgentsError::UnsafeWorktree.into()),
        };
        let checkout = devbox_git::verification::root_identity(&work)
            .await
            .ok_or(AgentsError::UnsafeWorktree)?;
        if devbox_git::current_branch(&work)
            .await
            .map_err(|_| AgentsError::NoBaseBranch)?
            .as_deref()
            != Some(branch)
        {
            return Err(AgentsError::NoBaseBranch.into());
        }
        let head = devbox_git::checked_out::branch_commit(&work, branch)
            .await
            .map_err(|_| AgentsError::NoBaseBranch)?;
        let base_head = devbox_git::checked_out::branch_commit(owner, base)
            .await
            .map_err(|_| AgentsError::NoBaseBranch)?;
        let config = svc
            .projects
            .run_config_status(project_id)
            .await
            .map_err(project_trust_failure)?;
        if !matches!(
            config.trust,
            TrustPreviewStatus::Approved | TrustPreviewStatus::NotRequired
        ) {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        let record = &chat.record;
        let (used, once) = svc
            .task_trust(
                (task, &record.tool),
                &work,
                record.chosen.permission.as_deref(),
                None,
                false,
                true,
            )
            .await?
            .used()?;
        if once.is_some()
            || Some(&used) != record.trust.as_ref()
            || !record.open.as_ref().is_some_and(|open| used.is_of(open))
        {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        let files = {
            let (work, owner) = (work.clone(), owner.to_owned());
            let shown = used.shown;
            tokio::task::spawn_blocking(move || of_worktree(&work, &owner, &shown))
                .await
                .internal("check workflow folder settings")?
                .map_err(|_| AgentsError::UnsafeWorktree)?
        };
        if !same_folder(&work, work_id)
            || !same_folder(owner, &owner_id)
            || Self::read(svc, chat, task, &key).await? != state
        {
            return Err(AgentsError::UnsafeWorktree.into());
        }
        let marker = digest(&(
            &state,
            &profile,
            owner_id,
            checkout,
            head,
            base_head,
            config.digest,
            config.approval_stamp,
            config.trust,
            files,
        ))
        .internal("identify workflow target")?;
        let target = WorkTarget {
            marker,
            project_id: project_id.to_owned(),
            path: task.workdir.clone(),
            branch: branch.to_owned(),
            profile: task.profile.clone(),
            model: record
                .reported
                .model
                .clone()
                .or_else(|| record.chosen.model.clone()),
            permission: record
                .reported
                .permission
                .as_ref()
                .and_then(|p| p.value.clone())
                .or_else(|| record.chosen.permission.clone()),
            generation: chat.generation,
        };
        Ok(Self { target, key, state })
    }
}
