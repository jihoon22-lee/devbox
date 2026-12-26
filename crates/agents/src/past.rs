//! Going on with the conversation of a past task. The tool has it under an ID, and one program at
//! a time writes it: a new task takes it over only when no task that is open has it.

#[cfg(test)]
mod take_over_tests;
mod users;

pub(crate) use users::{cli_id, free, holder, last_user, mentioned};

use crate::{
    chat::{
        launch::{call_tool, place, unusable},
        model::ChatRecord,
        procs,
        store::{self as chats, ReadChat},
    },
    model::{AgentMode, AgentTask, AgentsError, GetAgent, TaskLocation},
    reserve::{named_tool, tool_name},
    service::{AgentsService, Result},
    start_task::Start,
    state::{AgentState, CloseHow},
    store,
};
use devbox_harness::{
    adapter::{self, Conversation, Family, Kept, Support, SupportItem},
    model::ReportedSettings,
};
use devbox_protocol::{Fail, Internal};
use rusqlite::Transaction;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::time::{Duration, Instant};
use ts_rs::TS;

/// How long the look for the tool's own record may take.
const KEPT: Duration = Duration::from_secs(2);

/// The answer of `agents.past`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PastTask {
    pub carry_on: CarryOn,
    /// The task whose conversation this one carries on.
    pub before: Option<TaskRef>,
    /// Those that carry this one on, the newest first. At most 20.
    pub after: Vec<TaskRef>,
    pub leaves: PastLeaves,
}

/// Enough to name a task and to go to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TaskRef {
    pub id: String,
    pub title: String,
    pub closed: bool,
}

/// Whether a new task can go on with the conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum CarryOn {
    /// With `alone` the user has to say first that no other program has it open.
    Ready {
        alone: bool,
    },
    /// This open task has the conversation already.
    Held {
        task: TaskRef,
    },
    No {
        reason: PastReason,
    },
}

/// Why a conversation cannot be carried on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PastReason {
    /// Its task is not over.
    Open,
    /// The tool in the terminal still runs, or that is not known.
    Running,
    /// The task was never a conversation.
    Command,
    /// It never got an instruction, so the tool has kept nothing.
    NeverUsed,
    /// Its folder is gone, or its path leads to another one.
    FolderGone,
    /// The tool has no record of it any more.
    RecordGone,
    /// The tool cannot open it by its ID.
    Tool,
    /// It is stored in a shape this version cannot read.
    Unreadable,
}

/// What stays when the record of the task is deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PastLeaves {
    pub folder: Option<String>,
    pub branch: Option<String>,
    /// The tool's own file of the conversation, when that is known.
    pub record: Option<String>,
    /// The work folder can still be cleaned up in the app.
    pub cleanup: bool,
}

/// What a new task takes over from an earlier one. Nothing else of it goes over: no permission, no
/// instruction, no answer.
pub(crate) struct Carried {
    /// The earlier task.
    pub task: String,
    /// The tool as the store names it.
    pub tool: String,
    pub conversation: Conversation,
    /// The model and the effort the tool last said, so that it does not go on with others unnoticed.
    pub reported: ReportedSettings,
    pub imported: bool,
    /// The earlier task worked in a folder Devbox made for it alone.
    pub managed: bool,
    /// The task that had the conversation last, in a terminal whose program does not run.
    terminal: Option<String>,
    /// [`Stored::before`].
    before: bool,
}

impl Carried {
    /// In the write that stores the new task: nobody else has the conversation. The answer is
    /// whether a terminal had it last and no tool has opened it here since
    /// ([`ChatRecord::from_terminal`]).
    pub(crate) fn take_over(
        &self,
        tx: &Transaction<'_>,
    ) -> rusqlite::Result<std::result::Result<bool, AgentsError>> {
        if let Err(error) = find(tx, &self.task)? {
            return Ok(Err(error));
        }
        let (tool, id) = (&self.tool, &self.conversation.id);
        if let Err(held) = free(tx, tool, id, None)? {
            return Ok(Err(held));
        }
        let last = last_user(tx, tool, id)?;
        // What the terminal left may still have it, also when a task that waited for that ended.
        let waited = match &last {
            Some(last) if !last.was_chat => match chats::read(tx, &last.id)? {
                ReadChat::Found(chat) => chat.record.from_terminal,
                ReadChat::Absent | ReadChat::Unreadable { .. } => false,
            },
            _ => false,
        };
        let terminal = last.filter(|last| last.was_chat).map(|last| last.id);
        // One that ended since then: nobody looked whether its program still runs.
        if terminal != self.terminal {
            let reason = PastReason::Running;
            return Ok(Err(AgentsError::PastUnavailable { reason }));
        }
        Ok(Ok(waited || terminal.is_some() || self.before))
    }
}

fn find(
    tx: &Transaction<'_>,
    id: &str,
) -> rusqlite::Result<std::result::Result<AgentTask, AgentsError>> {
    Ok(match store::get(tx, id)? {
        Some(task) => Ok(task),
        None if store::is_deleted(tx, id)? => Err(AgentsError::TaskDeleted {}),
        None => Err(AgentsError::NotFound { id: id.to_owned() }),
    })
}

/// The conversation the task had last. In a terminal the user may have gone on to another one, and
/// only the tool knows what to store for that.
fn present(task: &AgentTask, record: &ChatRecord) -> Option<Conversation> {
    let stored = record.conversation.as_ref()?;
    if !task.was_chat {
        return Some(stored.clone());
    }
    let session = task.session_id.as_deref()?;
    users::asked(&record.tool, |tool| {
        if tool.cli_id(stored).as_deref() == Some(session) {
            return Some(stored.clone());
        }
        tool.from_cli(session, stored)
    })
}

/// What the store says about a past conversation.
struct Stored {
    /// It is the one that the task moved to its terminal with, and the program there went on to
    /// another.
    before: bool,
    /// Or why it has none.
    record: std::result::Result<ChatRecord, PastReason>,
    /// `None` also when the tool cannot tell.
    conversation: Option<Conversation>,
    held: Option<TaskRef>,
    last: Option<AgentTask>,
    /// The tool did not find it any more.
    lost: bool,
}

impl Stored {
    fn read(tx: &Transaction<'_>, task: &AgentTask, before: bool) -> rusqlite::Result<Self> {
        let record = match chats::read(tx, &task.id)? {
            ReadChat::Found(chat) => Ok(chat.record),
            ReadChat::Absent if task.mode == AgentMode::Cli => Err(PastReason::Command),
            ReadChat::Absent | ReadChat::Unreadable { .. } => Err(PastReason::Unreadable),
        };
        let conversation = record.as_ref().ok().and_then(|record| {
            if before {
                return record.conversation.clone();
            }
            present(task, record)
        });
        let mut stored = Self {
            before,
            record,
            conversation,
            held: None,
            last: None,
            lost: false,
        };
        if let (Ok(record), Some(conversation)) = (&stored.record, &stored.conversation) {
            let (tool, id) = (&record.tool, &conversation.id);
            stored.held = holder(tx, tool, id, None)?;
            stored.last = last_user(tx, tool, id)?;
            stored.lost = users::is_lost(tx, tool, id)?;
        }
        Ok(stored)
    }

    /// Whether the program in the terminal had another conversation at its end than the one that
    /// came with the task.
    fn went_on(&self) -> bool {
        let came = self.record.as_ref().ok();
        let came = came.and_then(|record| record.conversation.as_ref());
        came.is_some_and(|came| {
            self.conversation
                .as_ref()
                .is_some_and(|now| now.id != came.id)
        })
    }
}

/// What was found out about a past conversation.
struct Look {
    carried: std::result::Result<Carried, PastReason>,
    held: Option<TaskRef>,
    /// The tool's own file of it.
    file: Option<String>,
}

impl AgentsService {
    /// `agents.past`. It starts no tool.
    pub async fn past(&self, p: GetAgent) -> Result<PastTask> {
        let task = self.earlier(&p.id).await?;
        let look = self.look(&task).await?;
        let carry_on = match (look.carried, look.held) {
            (Err(reason), _) => CarryOn::No { reason },
            (Ok(_), Some(task)) => CarryOn::Held { task },
            (Ok(carried), None) => CarryOn::Ready {
                alone: carried.imported,
            },
        };
        let (id, continues) = (task.id.clone(), task.continues.clone());
        let near = self.db.read(move |tx| {
            let before = match continues {
                Some(before) => users::named_task(tx, &before)?,
                None => None,
            };
            Ok((before, users::after(tx, &id)?))
        });
        let (before, after) = near.await.internal("read the tasks beside a past one")?;
        Ok(PastTask {
            carry_on,
            before,
            after,
            leaves: self.leaves(&task, look.file).await,
        })
    }

    /// A start that goes on with the conversation of the task `id`. `alone`: the user has said
    /// that no other program has it open.
    pub(crate) async fn start_past(
        self: &Arc<Self>,
        mut start: Start,
        id: &str,
        alone: bool,
    ) -> Result<AgentTask> {
        let earlier = self.earlier(id).await?;
        if start.chat.is_none() || start.profile_id != earlier.profile {
            return Err(AgentsError::InvalidInput.into());
        }
        let carried = match self.look(&earlier).await?.carried {
            Ok(carried) => carried,
            Err(reason) => {
                tracing::info!(agent = %earlier.id, ?reason, "a conversation is not carried on");
                return Err(AgentsError::PastUnavailable { reason }.into());
            }
        };
        if carried.imported && !alone {
            return Err(AgentsError::ConfirmAlone {}.into());
        }
        start.carried = Some(carried);
        start.title.get_or_insert(earlier.title);
        let started = match (earlier.location, earlier.project_id) {
            (TaskLocation::Project, Some(project)) => {
                self.start_in_project(start, project, None).await
            }
            // An old work folder too: its task is over, and two that own it would clean it up
            // under each other.
            (_, link) => {
                self.start_in_folder(start, Some(earlier.workdir), link)
                    .await
            }
        }?;
        tracing::info!(agent = %started.id, before = %earlier.id, "a conversation is carried on");
        Ok(started)
    }

    async fn earlier(&self, id: &str) -> Result<AgentTask> {
        let id = id.to_owned();
        let found = self.db.read(move |tx| find(tx, &id)).await;
        found.internal("read a past task")?.map_err(Fail::Domain)
    }

    async fn look(&self, task: &AgentTask) -> Result<Look> {
        let (mut stored, mut kept) = self.found(task, false).await?;
        // A new one that got no instruction has no record. Then the task goes on with the one it
        // moved there with.
        let gone = |stored: &Stored, kept: &Kept| stored.lost || *kept == Kept::Gone;
        if gone(&stored, &kept) && stored.went_on() {
            let before = self.found(task, true).await?;
            if !gone(&before.0, &before.1) {
                (stored, kept) = before;
            }
        }
        Ok(Look {
            held: stored.held.clone(),
            file: match &kept {
                Kept::Yes(Some(file)) => file.to_str().map(str::to_owned),
                _ => None,
            },
            carried: self.may_carry(task, stored, kept == Kept::Gone).await,
        })
    }

    /// The conversation the task had last or, with `before`, when it moved to its terminal.
    async fn found(&self, task: &AgentTask, before: bool) -> Result<(Stored, Kept)> {
        let of = task.clone();
        let stored = self.db.read(move |tx| Stored::read(tx, &of, before)).await;
        let stored = stored.internal("read a past conversation")?;
        let kept = self.kept(task, &stored).await;
        Ok((stored, kept))
    }

    /// In the order in which the reasons are told.
    async fn may_carry(
        &self,
        task: &AgentTask,
        stored: Stored,
        gone: bool,
    ) -> std::result::Result<Carried, PastReason> {
        let open = task.state != AgentState::Closed;
        let terminal = stored.last.as_ref().filter(|last| last.was_chat);
        // Its own, also when that went on to another conversation.
        let own = (task.was_chat && (open || stored.before)).then_some(task);
        for of in own.into_iter().chain(terminal.filter(|_| !open)) {
            if self.terminal_runs(of).await {
                return Err(PastReason::Running);
            }
        }
        if open {
            return Err(PastReason::Open);
        }
        let record = stored.record?;
        if !record.conversation.is_some_and(|stored| stored.used) {
            return Err(PastReason::NeverUsed);
        }
        let folder = Path::new(&task.workdir);
        let real = tokio::fs::canonicalize(folder).await;
        if !(real.is_ok_and(|real| real == folder) && folder.is_dir()) {
            return Err(PastReason::FolderGone);
        }
        let conversation = stored.conversation.ok_or(PastReason::Tool)?;
        if !self.reopens(task, &record.tool).await {
            return Err(PastReason::Tool);
        }
        if gone || stored.lost {
            return Err(PastReason::RecordGone);
        }
        Ok(Carried {
            task: task.id.clone(),
            conversation: Conversation {
                used: true,
                ..conversation
            },
            reported: ReportedSettings {
                permission: None,
                ..record.reported
            },
            imported: task.imported,
            managed: task.location == TaskLocation::Managed,
            terminal: terminal.map(|of| of.id.clone()),
            before: stored.before,
            tool: record.tool,
        })
    }

    /// Whether the profile still runs the tool that the store calls `name`, and that one opens a
    /// conversation by its ID. The start itself refuses a profile that is gone.
    async fn reopens(&self, task: &AgentTask, name: &str) -> bool {
        let no = (SupportItem::Resume, Support::No);
        if named_tool(name).is_none_or(|tool| tool.support().contains(&no)) {
            return false;
        }
        let (profile, family) = match self.chat_profile(task, name) {
            Ok(pair) => pair,
            Err(Fail::Domain(AgentsError::ProfileNotFound { .. })) => return true,
            Err(_) => return false,
        };
        unusable(family, &profile.command).is_none()
            && tool_name(family, &profile.id) == name
            && !(family == Family::Registered && self.reopens_nothing(&profile).await)
    }

    /// Whether the tool still has its record of the conversation. One that takes too long to look
    /// for is not known.
    async fn kept(&self, task: &AgentTask, stored: &Stored) -> Kept {
        let (Ok(record), Some(conversation)) = (&stored.record, &stored.conversation) else {
            return Kept::Unknown;
        };
        let Ok((profile, family)) = self.chat_profile(task, &record.tool) else {
            return Kept::Unknown;
        };
        if unusable(family, &profile.command).is_some()
            || tool_name(family, &profile.id) != record.tool
        {
            return Kept::Unknown;
        }
        let conversation = conversation.clone();
        let (folder, home) = (PathBuf::from(&task.workdir), self.paths.home.clone());
        let asked = call_tool(Instant::now() + KEPT, move || {
            let place = place(&folder, &home, &profile.command);
            adapter::tool(family).kept(&conversation, &place)
        });
        asked.await.unwrap_or(Kept::Unknown)
    }

    /// Whether the program in the terminal of a task that moved there still runs. Yes when that
    /// is not known.
    pub(crate) async fn terminal_runs(&self, task: &AgentTask) -> bool {
        let phase = self.tool_phase(task).await.ok().flatten();
        let procs = self.terminal_processes(&task.id).await;
        let family = crate::profile::resolve(&self.profiles, &task.profile)
            .and_then(|profile| crate::profile::chat_family(&profile));
        let helpers = family.map_or(&[][..], |family| adapter::tool(family).helpers());
        procs::terminal_runs(phase.as_ref(), procs.as_deref(), helpers)
    }

    async fn leaves(&self, task: &AgentTask, record: Option<String>) -> PastLeaves {
        let folder = Path::new(&task.workdir)
            .is_dir()
            .then(|| task.workdir.clone());
        let branch = match (&task.branch, task.owner_project()) {
            (Some(branch), Ok(project)) => {
                let refs = self.branches(project).await;
                // Named also when Git gave no answer.
                refs.is_none_or(|refs| refs.contains(&format!("refs/heads/{branch}")))
                    .then(|| branch.clone())
            }
            _ => None,
        };
        PastLeaves {
            folder,
            branch,
            record,
            cleanup: self.cleanup_available(task).await,
        }
    }

    /// The same question before confirmation and under the deletion lock.
    pub(crate) async fn cleanup_available(&self, task: &AgentTask) -> bool {
        task.state == AgentState::Closed
            && task.closed_how != Some(CloseHow::Archived)
            && (self.owned_worktree(task).await.is_ok()
                || self.owned_absent_branch(task).await.is_ok())
    }
}
