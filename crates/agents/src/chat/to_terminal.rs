//! A conversation goes on in the terminal. The same task becomes what a command-line task is once
//! its tool has ended, and the resume of those opens the terminal. One program at a time writes a
//! conversation of a tool, so everything the task runs has ended before that.

use super::{
    model::{ChatRecord, InstructionState, PauseReason, TimelineChanged},
    queue::{direct_promotion, pause},
    store::{self as chats, ChatRow, ReadChat},
    takes_input, terminal_policy,
};
use crate::{
    AgentsTimelineChangedTopic,
    actions::can_end,
    events::changed,
    limits::identity,
    model::{AgentMode, AgentTask, AgentsError, GetAgent},
    past::{PastReason, cli_id, free},
    prepare::{private_dir, private_file},
    profile::{Hooks, ToolProfile},
    reserve::tool_name,
    service::{AgentsService, Result, now_ms},
    state::AgentState,
    store,
    tracker::Binding,
};
use devbox_harness::adapter::Family;
use devbox_protocol::{Fail, Internal};
use rusqlite::Transaction;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{path::Path, sync::Arc};
use ts_rs::TS;

pub use super::wire::{MovedToTerminal, ToTerminal};

type Checked<T> = rusqlite::Result<std::result::Result<T, AgentsError>>;

/// A terminal can switch conversations. Only this task's original one inherits its chat settings
/// and, for Codex, the app-server origin of its record.
pub(crate) fn original_chat(
    tx: &Transaction<'_>,
    id: &str,
    tool: &str,
    session: &str,
) -> rusqlite::Result<Option<Box<ChatRow>>> {
    let ReadChat::Found(chat) = chats::read(tx, id)? else {
        return Ok(None);
    };
    let original = chat.record.conversation.as_ref().filter(|talk| talk.used);
    let same = chat.record.tool == tool
        && original.and_then(|talk| cli_id(tool, &talk.id)).as_deref() == Some(session);
    Ok(same.then_some(chat))
}

/// A choice alone cannot grant rights. `carried` is set at Opened or acceptance of an
/// instruction. `opening` can still be an unsuccessful attempt, and a report can be unnamed
/// (for example Codex with an automatic reviewer).
fn terminal_permission(record: &ChatRecord) -> Option<(&str, Vec<String>)> {
    let carried = record
        .carried
        .as_ref()
        .and_then(|s| s.permission.as_deref());
    let chosen = record.chosen.permission.as_deref().or(carried)?;
    let confirmed = record
        .reported
        .permission
        .as_ref()
        .and_then(|p| p.value.as_deref())
        .or(carried)?;
    let tool = crate::reserve::named_tool(&record.tool)?;
    let args = tool.cli_permission(confirmed)?;
    if chosen != confirmed {
        let levels = tool.permissions(devbox_harness::adapter::FolderSettings::Without, &[], "");
        if !super::settings::widens(&levels, Some(confirmed), Some(chosen)) {
            return Some((chosen, tool.cli_permission(chosen)?));
        }
    }
    Some((confirmed, args))
}

#[cfg(test)]
pub(crate) fn permission_args(record: &ChatRecord) -> Option<Vec<String>> {
    terminal_permission(record).map(|(_, args)| args)
}

/// What will be appended to this profile's command, for both preview and launch.
fn permission_flags(record: &ChatRecord) -> (String, Option<String>) {
    let mut command = String::new();
    let permission = terminal_permission(record).map(|(name, words)| {
        for word in words {
            command.push(' ');
            command.push_str(&crate::plan::sh_quote(&word));
        }
        name.to_owned()
    });
    (command, permission)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TerminalFolderSettings {
    Allow,
    Exclude,
    Confirm,
}

pub use super::terminal_policy::TerminalPlan;
use super::terminal_policy::checked_plan;

/// A tool may keep options the conversation does not ignore. Report only the option
/// names, including recognizable ones in a command the shell could rewrite.
pub(super) fn profile_rights(family: Family, command: &str) -> (Vec<String>, bool) {
    let ignored = super::capabilities::ignored(family, command);
    let mut names = Vec::new();
    let mut add = |name: &str| {
        let name = name.split(['=', ' ']).next().unwrap_or_default();
        if name.starts_with('-') && !names.iter().any(|other| other == name) {
            names.push(name.to_owned());
        }
    };
    if let Some(options) = &ignored {
        for option in options.iter().filter(|option| option.rights) {
            add(&option.name);
        }
    }
    let words = crate::command_path::plain_words(command).unwrap_or_else(|| {
        command
            .split_whitespace()
            .map(|word| word.trim_matches(['\'', '"']).to_owned())
            .collect()
    });
    for word in &words {
        let name = word.split('=').next().unwrap_or_default();
        if matches!(
            name,
            "--dangerously-skip-permissions"
                | "--allow-dangerously-skip-permissions"
                | "--permission-mode"
                | "--permission-prompt-tool"
                | "--allowedTools"
                | "--disallowedTools"
                | "--allowed-tools"
                | "--disallowed-tools"
                | "--tools"
                | "--agent"
                | "--add-dir"
                | "--settings"
                | "--sandbox"
                | "--approval-mode"
                | "--auto-approve"
                | "--yolo"
                | "--plan-yolo"
                | "--dangerously-bypass-approvals-and-sandbox"
                | "--ask-for-approval"
                | "--full-auto"
                | "--profile"
                | "--config"
        ) || family == Family::Antigravity && name == "--mode"
        {
            add(name);
        } else if family == Family::Codex
            && ["-s", "-a", "-c", "-p"]
                .iter()
                .any(|opt| name.starts_with(opt))
        {
            add(&name[..2]);
        }
    }
    (names, ignored.is_some())
}

pub(super) fn preview(
    chat: &ChatRow,
    profile: &ToolProfile,
    family: Family,
) -> Result<TerminalPlan> {
    let record = &chat.record;
    if tool_name(family, &profile.id) != record.tool {
        return Err(AgentsError::PastUnavailable {
            reason: PastReason::Tool,
        }
        .into());
    }
    let (permission_flags, carried_permission) = permission_flags(record);
    let command = format!("{}{permission_flags}", profile.command);
    let folder_settings = terminal_policy::policy(profile, Some(record));
    let carried_permission = carried_permission.or_else(|| {
        (folder_settings == TerminalFolderSettings::Exclude && terminal_policy::asks(record))
            .then(|| devbox_harness::adapter::opencode::ASK.to_owned())
    });
    let (rights, rights_known) = profile_rights(family, &profile.command);
    let talk = record.conversation.as_ref();
    let used = talk.is_some_and(|talk| talk.used);
    let chosen_permission = record.chosen.permission.clone();
    let uncarried_permission = chosen_permission
        .clone()
        .filter(|_| carried_permission.is_none());
    let reported = record.reported.permission.as_ref();
    let current_permission = reported
        .and_then(|p| p.value.clone())
        .or_else(|| record.carried.as_ref()?.permission.clone());
    let current_detail = reported
        .filter(|p| p.value.is_none())
        .map(|p| p.detail.clone());
    let generation = chat.generation;
    let settings_version = record.settings_version;
    let data = serde_json::to_vec(&(
        (
            folder_settings,
            &record.trust,
            &record.folder,
            &record.opening.permission,
        ),
        &chat.id,
        &profile.id,
        &record.tool,
        &profile.command,
        command,
        talk.map(|t| &t.id),
        used,
        generation,
        settings_version,
        &chosen_permission,
        reported,
        record.carried.as_ref().and_then(|s| s.permission.as_ref()),
    ))
    .internal("describe the terminal command")?;
    let plan = format!("{:x}", Sha256::digest(data));
    Ok(TerminalPlan {
        base: plan.clone(),
        permission_flags,
        ask_each_time: false,
        needs_confirmation: false,
        session: None,
        folder_files: Vec::new(),
        more_folder_files: None,
        folder_settings: Some(folder_settings),
        generation,
        settings_version,
        used,
        plan,
        rights,
        rights_known,
        chosen_permission,
        current_permission,
        current_detail,
        carried_permission,
        uncarried_permission,
    })
}

impl AgentsService {
    /// Reading the plan never starts the tool. Even an unused conversation has an answer.
    pub async fn terminal_plan(&self, p: GetAgent) -> Result<TerminalPlan> {
        let task = self.get(&p.id).await?;
        let binding = if task.mode == AgentMode::Cli && task.state != AgentState::Closed {
            let binding = self.launch_binding(&p.id).await?;
            if let Some(candidate) = binding.pending_switch() {
                return self.codex_switch_plan(task, candidate).await;
            }
            if !task.was_chat {
                takes_input(&task)?;
            }
            Some(binding)
        } else {
            takes_input(&task)?;
            None
        };
        let chat = self
            .db
            .read(move |tx| chats::read(tx, &p.id))
            .await
            .internal("read the terminal plan")?;
        match chat {
            ReadChat::Found(chat) => {
                let (profile, family) = self.chat_profile(&task, &chat.record.tool)?;
                checked_plan(
                    &chat,
                    &profile,
                    family,
                    &task,
                    &self.paths.home,
                    binding.as_ref(),
                )
            }
            ReadChat::Unreadable { .. } => Err(AgentsError::ChatUnreadable {}.into()),
            ReadChat::Absent => Err(AgentsError::NotChat {}.into()),
        }
    }
}

/// A conversation that its terminal program can open.
struct Movable {
    task: AgentTask,
    chat: ChatRow,
    /// What that program calls it.
    session: String,
    /// The one change to reservation order that stopping the tool will make.
    promotion: Option<(usize, usize)>,
}

impl Movable {
    /// What holds before its tool ends and after that.
    fn read(tx: &Transaction<'_>, p: &ToTerminal) -> Checked<Self> {
        let unavailable = |reason| Ok(Err(AgentsError::PastUnavailable { reason }));
        let Some(task) = store::get(tx, &p.id)? else {
            return Ok(Err(AgentsError::NotFound { id: p.id.clone() }));
        };
        if let Err(over) = takes_input(&task) {
            return Ok(Err(over));
        }
        let chat = match chats::read(tx, &p.id)? {
            ReadChat::Found(chat) => *chat,
            ReadChat::Unreadable { .. } => return Ok(Err(AgentsError::ChatUnreadable {})),
            ReadChat::Absent => return Ok(Err(AgentsError::NotChat {})),
        };
        if chat.generation != p.generation {
            let generation = chat.generation;
            return Ok(Err(AgentsError::ChatChanged { generation }));
        }
        let used = chat.record.conversation.as_ref().filter(|talk| talk.used);
        let Some(conversation) = used else {
            return unavailable(PastReason::NeverUsed);
        };
        let (tool, id) = (&chat.record.tool, &conversation.id);
        // It becomes a word of a command line, and no option of it.
        let session = cli_id(tool, id)
            .filter(|session| identity(session).is_ok() && !session.starts_with('-'));
        let Some(session) = session else {
            return unavailable(PastReason::Tool);
        };
        if let Err(held) = free(tx, tool, id, Some(&p.id))? {
            return Ok(Err(held));
        }
        Ok(Ok(Self {
            task,
            chat,
            session,
            promotion: None,
        }))
    }

    /// The same for one in which nothing is under way. That is never cut, whatever the user has
    /// confirmed: it is stopped or answered first.
    fn at_rest(tx: &Transaction<'_>, p: &ToTerminal, held: bool) -> Checked<Self> {
        let mut found = match Self::read(tx, p)? {
            Ok(found) => found,
            Err(error) => return Ok(Err(error)),
        };
        let mut instructions = chats::unfinished(tx, &p.id)?;
        let some = |state| instructions.iter().any(|row| row.state == state);
        if answers(&found.chat.record)
            || some(InstructionState::Sending)
            || !chats::open_requests(tx, &p.id)?.is_empty()
        {
            return Ok(Err(AgentsError::TurnRunning {}));
        }
        if some(InstructionState::Refused) {
            return Ok(Err(AgentsError::MoveRefused {}));
        }
        if some(InstructionState::Unknown) {
            return Ok(Err(AgentsError::DeliveryUnknown));
        }
        if let Some(direct) = &found.chat.record.direct {
            found.promotion = direct_promotion(&instructions, direct);
            // A new actor pauses on startup, an existing actor on shutdown.
            // While held, compare the order both will have after the pause.
            if held && let Some((first, at)) = found.promotion {
                instructions[first..=at].rotate_right(1);
            }
        }
        // Check before shutdown and again in the transaction that withdraws
        // the rows. A changed or unreadable row must remain in the chat.
        let backed_up = p.reservations.as_deref().unwrap_or_default();
        if instructions.len() != backed_up.len()
            || instructions
                .iter()
                .zip(backed_up)
                .any(|(row, (id, version))| {
                    row.stored.is_none() || row.id != *id || row.version != *version
                })
        {
            return Ok(Err(AgentsError::InstructionChanged {}));
        }
        Ok(Ok(found))
    }
}

fn answers(record: &ChatRecord) -> bool {
    record.turn.is_some()
        || record.awaiting_turn.is_some()
        || record.stopping.is_some()
        || record.interrupting
        || record.compacting.is_some()
}

/// What the write that moves a task told.
pub(super) struct Moved {
    reported: bool,
    answer: MovedToTerminal,
    timeline: TimelineChanged,
}

/// The one write of the move. `launch` is the number of a launch whose tool has ended, as its
/// phase file says already.
pub(super) fn put_moved(
    tx: &Transaction<'_>,
    p: &ToTerminal,
    launch: String,
    profile: &ToolProfile,
    family: Family,
    home: &Path,
) -> Checked<Moved> {
    let Movable {
        mut task,
        mut chat,
        session,
        ..
    } = match Movable::at_rest(tx, p, false)? {
        Ok(found) => found,
        Err(AgentsError::ChatUnreadable {} | AgentsError::NotChat {}) => {
            return Ok(Err(terminal_policy::changed()));
        }
        Err(error) => return Ok(Err(error)),
    };
    // The host may have reported a change during shutdown. Nothing is withdrawn
    // until the final stored state agrees with the confirmation.
    let checked = match checked_plan(&chat, profile, family, &task, home, None) {
        Ok(plan) if plan.plan == p.plan && task.profile == profile.id => plan,
        _ => return Ok(Err(terminal_policy::changed())),
    };
    let codex = profile.hooks == Hooks::Codex;
    // Puts an instruction that was to go out first in its place among the reservations.
    pause(tx, &mut chat, PauseReason::User)?;
    let withdrawn = chats::unfinished(tx, &p.id)?
        .into_iter()
        .filter(|row| row.state == InstructionState::Queued)
        .filter_map(|row| Some(row.stored?.content))
        .collect();
    chat.record.head += 1;
    chats::update(tx, &chat)?;
    let reported = chats::withdraw(tx, &mut task)?;

    let now = now_ms();
    let before = store::binding(tx, &p.id)?.unwrap_or_else(|| Binding::new(now));
    let binding = Binding {
        launch_id: Some(launch),
        // The scopes of the hosts and of the launches count on together.
        generation: before.generation.max(chat.generation),
        owned_rebase: before.owned_rebase,
        resources: before.resources,
        thread_id: codex.then(|| session.clone()),
        from_chat: true,
        terminal_plan: Some(p.plan.clone()),
        terminal_base: Some(checked.base.clone()),
        ..Binding::new(now)
    };
    store::put_binding(tx, &p.id, &binding)?;
    task.mode = AgentMode::Cli;
    task.was_chat = true;
    task.chat = None;
    task.session_id = Some(session);
    task.terminal_id = None;
    // What a command-line task is after its tool ended with code 0.
    task.tool_exited = true;
    task.state = AgentState::Review;
    task.reason = None;
    task.attention = None;
    task.activity_seq = task.activity_seq.wrapping_add(1);
    task.updated_ms = now;
    crate::delegation::ends::moved(tx, &task)?;
    store::put(tx, &task)?;
    if let ReadChat::Found(now) = chats::read(tx, &p.id)? {
        chat = *now;
    }
    Ok(Ok(Moved {
        reported,
        timeline: TimelineChanged {
            id: p.id.clone(),
            change: chat.change,
            head: chat.record.head,
            live: vec![],
        },
        answer: MovedToTerminal {
            task,
            withdrawn,
            carried_permission: checked.carried_permission,
            uncarried_permission: checked.uncarried_permission,
        },
    }))
}

impl AgentsService {
    /// `agents.to_terminal`. It goes on when nobody waits for the answer any more: a move that was
    /// cut in half would leave the user without the conversation and without the terminal.
    pub async fn to_terminal(self: &Arc<Self>, p: ToTerminal) -> Result<MovedToTerminal> {
        let service = self.clone();
        let (reply, answer) = tokio::sync::oneshot::channel();
        self.background.spawn(async move {
            let _ = reply.send(service.move_to_terminal(p).await);
        });
        answer.await.internal("move to the terminal")?
    }

    async fn move_to_terminal(self: &Arc<Self>, p: ToTerminal) -> Result<MovedToTerminal> {
        let mut moved = self.leave_chat(&p).await?;
        // It has moved, and what was taken back has to reach the window: from here on nothing is a
        // failure. The user opens the terminal of the ended task again.
        match self.resume_confirmed(&p.id, Some(p.plan)).await {
            Ok(task) => moved.task = task,
            Err(error) => {
                let code = match &error {
                    Fail::Domain(code) => code.to_string(),
                    Fail::Internal(_) => "internal".to_owned(),
                };
                tracing::warn!(agent = %p.id, code, "the terminal of a moved conversation did not open");
                if let Ok(task) = self.get(&p.id).await {
                    moved.task = task;
                }
            }
        }
        Ok(moved)
    }

    /// The move without the terminal: the conversation's processes end and the task becomes a
    /// command-line task whose tool has ended.
    pub(crate) async fn leave_chat(&self, p: &ToTerminal) -> Result<MovedToTerminal> {
        let _guard = self.actions.lock().await;
        let Movable {
            task, promotion, ..
        } = self.at_rest(p, false).await?;
        // The initial order matched the window. Predict only the actor's own promotion.
        let mut p = p.clone();
        if let (Some((first, at)), Some(rows)) = (promotion, &mut p.reservations) {
            rows[first..=at].rotate_right(1);
        }
        can_end(&task)?;
        let _held = self
            .hold_chat(&task, p.stop_running, p.confirmed.as_deref())
            .await?;
        // What the tool said until then is stored now, and no instruction goes out any more.
        let Movable { task, chat, .. } = self.at_rest(&p, true).await?;
        let (profile, family) = self.chat_profile(&task, &chat.record.tool)?;
        let checked = checked_plan(&chat, &profile, family, &task, &self.paths.home, None)?;
        if p.plan != checked.plan {
            return Err(AgentsError::StateChanged {
                head: checked.plan,
                base: String::new(),
                unmerged: 0,
            }
            .into());
        }
        if let Err(error) = self.quiesce(&task).await {
            return Err(match error {
                Fail::Domain(error) => error.into(),
                Fail::Internal(_) => {
                    tracing::warn!(agent = %p.id, "a conversation did not end and stays");
                    AgentsError::OldProcess {}.into()
                }
            });
        }
        // Before the task names it: without that write it is one file more.
        let launch = uuid::Uuid::new_v4().simple().to_string();
        let folder = self.paths.data_dir.join("agents").join(&task.id);
        private_dir(&folder).internal("data folder of a moved conversation")?;
        private_file(&self.phase_path(&task, &launch), "exit:0\n", false)
            .internal("phase of a moved conversation")?;
        let hub = self.hub.clone();
        let home = self.paths.home.clone();
        let (moved, _) = self
            .db
            .write_checked_with_commit(
                move |tx| put_moved(tx, &p, launch, &profile, family, &home),
                move |moved: &Moved, rev| {
                    if moved.reported
                        && let Some(parent) = &moved.answer.task.delegated_by
                    {
                        crate::events::changed_id(&hub, parent, rev);
                    }
                    changed(&hub, &moved.answer.task, rev, false);
                    hub.publish::<AgentsTimelineChangedTopic>(rev, &moved.timeline);
                },
            )
            .await
            .internal("move a conversation to the terminal")?
            .map_err(Fail::Domain)?;
        let withdrawn = moved.answer.withdrawn.len();
        tracing::info!(agent = %task.id, withdrawn, "a conversation moved to the terminal");
        Ok(moved.answer)
    }

    async fn at_rest(&self, p: &ToTerminal, held: bool) -> Result<Movable> {
        let p = p.clone();
        let read = self.db.read(move |tx| Movable::at_rest(tx, &p, held)).await;
        read.internal("read a conversation that moves")?
            .map_err(Fail::Domain)
    }
}
