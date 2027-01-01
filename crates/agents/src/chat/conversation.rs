//! `agents.conversation`: the state around the timeline, read from what is stored alone. Nothing
//! is started for it and the tool is not asked.

use super::{
    model::*,
    queue::chat_queue,
    store::{self as chats, ChatRow, InstructionRow, ReadChat},
    wire::{ChatApplies, ChatConversation, ChatTurn, PermissionLock},
};
use crate::{
    model::{AgentTask, AgentsError, GetAgent},
    profile::ToolProfile,
    reserve::named_tool,
    service::{AgentsService, Result},
};
use devbox_harness::{
    adapter::{self, ChatFeatures, Family, FolderSettings},
    model::{Applies, ChatItemBody, PermissionChoice, RequestState, SettingKey},
};
use devbox_protocol::Internal;
use rusqlite::{Connection, Transaction};

/// What the tool can do: as it told itself, or else as known before it is asked.
pub(crate) fn features_of(record: &ChatRecord) -> ChatFeatures {
    let known = named_tool(&record.tool)
        .map(|tool| tool.features())
        .unwrap_or(ChatFeatures {
            slash_text: true,
            ..Default::default()
        });
    // A saved probe can predate these rules. Only the negotiated capabilities come from it.
    ChatFeatures {
        slash_text: known.slash_text,
        stops_subagents: known.stops_subagents,
        ..record.features.unwrap_or(known)
    }
}

fn applies(record: &ChatRecord, permissions: &[PermissionChoice]) -> ChatApplies {
    let tool = named_tool(&record.tool);
    let how = |key, value: Option<&str>| {
        tool.map_or(Applies::WithInstruction, |tool| tool.applies(key, value))
    };
    let permission = |choice: &PermissionChoice| how(SettingKey::Permission, Some(&choice.value));
    ChatApplies {
        model: how(SettingKey::Model, record.chosen.model.as_deref()),
        effort: how(SettingKey::Effort, record.chosen.effort.as_deref()),
        permission: permissions.iter().map(permission).collect(),
        permission_default: how(SettingKey::Permission, None),
    }
}

/// When the instruction that has no turn yet was sent.
fn sending_since(c: &Connection, chat: &ChatRow) -> rusqlite::Result<Option<i64>> {
    if chat.record.turn.is_some() {
        return Ok(None);
    }
    let since = |row: &InstructionRow| row.stored.as_ref().map_or(0, StoredInstruction::sent_at);
    let awaiting = match &chat.record.awaiting_turn {
        Some(id) => chats::instruction(c, id)?.map(|(_, row)| since(&row)),
        None => None,
    };
    let rows = chats::unfinished(c, &chat.id)?;
    let sending = rows
        .iter()
        .filter(|row| row.state == InstructionState::Sending)
        .map(since);
    Ok(sending.chain(awaiting).min())
}

/// The places of the requests that wait for an answer, oldest first.
pub(crate) fn open_requests(c: &Connection, id: &str) -> rusqlite::Result<Vec<u64>> {
    let open = |body: &ChatItemBody| matches!(body, ChatItemBody::Request(request) if request.state == RequestState::Open);
    let requests = chats::open_requests(c, id)?.into_iter();
    Ok(requests
        .filter(|row| open(&row.stored.item))
        .map(|row| row.position)
        .collect())
}

/// What is read beside the conversation's own row.
#[derive(Default)]
struct Around {
    delegates: bool,
    delegated_by: Option<crate::TaskRef>,
    queue: ChatQueue,
    sending: Option<i64>,
    requests: Vec<u64>,
    permissions: Vec<PermissionChoice>,
    locked_by: Option<PermissionLock>,
}

fn view(chat: ChatRow, around: Around) -> ChatConversation {
    let record = chat.record;
    ChatConversation {
        delegates: around.delegates,
        delegated_by: around.delegated_by,
        id: chat.id,
        generation: chat.generation,
        head: record.head,
        process: record.process,
        needs_new_task: record.needs_new_task(),
        sending: around.sending,
        stopping: record.stopping,
        interrupting: record.interrupting,
        compacting: record.compacting,
        requests: around.requests,
        queue: around.queue,
        settings_version: record.settings_version,
        applies: applies(&record, &around.permissions),
        permissions: around.permissions,
        permission_locked_by: around.locked_by,
        features: features_of(&record),
        folder_settings: record.open.as_ref().map(|open| open.trust),
        turn: record.turn.map(|turn| ChatTurn {
            id: turn.id,
            by: turn.by,
            started_ms: turn.started_ms,
        }),
        tool: record.tool,
        failure: record.failure,
        chosen: record.chosen,
        reported: record.reported,
        pending: record.pending.into_iter().map(|row| row.shown).collect(),
        carried: record.carried,
        models: record.models,
        commands: record.commands,
        context: record.context,
        tokens: record.tokens,
        work: record.work,
        waits_tool: record.waits_tool,
    }
}

/// The profile of a task and its tool, unless either is gone.
pub(crate) type Offers = Option<(ToolProfile, Family)>;

/// The permissions that can be chosen: those that the present command of the profile and the
/// folder's settings this generation was opened with leave.
pub(crate) fn permissions(offers: &Offers, record: &ChatRecord) -> Vec<PermissionChoice> {
    let Some((profile, family)) = offers else {
        return Vec::new();
    };
    let (trust, shown) = match &record.open {
        Some(open) => (open.trust, open.shown.as_slice()),
        None => (FolderSettings::NotAsked, &[][..]),
    };
    adapter::tool(*family).permissions(trust, shown, &profile.command)
}

/// Why none of them can be chosen.
fn locked_by(offers: &Offers, permissions: &[PermissionChoice]) -> Option<PermissionLock> {
    let (profile, family) = offers.as_ref().filter(|_| permissions.is_empty())?;
    let tool = adapter::tool(*family);
    let without_files = tool.permissions(FolderSettings::NotAsked, &[], &profile.command);
    Some(if without_files.is_empty() {
        PermissionLock::Command
    } else {
        PermissionLock::Folder
    })
}

impl AgentsService {
    pub(crate) fn chat_profile(
        &self,
        task: &AgentTask,
        original: &str,
    ) -> Result<(ToolProfile, Family)> {
        let profile = crate::profile::resolve(&self.profiles, &task.profile).ok_or_else(|| {
            AgentsError::ProfileNotFound {
                id: task.profile.clone(),
            }
        })?;
        matching(profile, original)
    }

    pub async fn conversation(&self, p: GetAgent) -> Result<ChatConversation> {
        let task = self.get(&p.id).await?;
        let profile = crate::profile::resolve(&self.profiles, &task.profile);
        let read = move |tx: &Transaction<'_>| {
            let around = Around {
                delegates: tx
                    .prepare("SELECT 1 FROM agents_delegation WHERE parent=?1 AND version>0")?
                    .exists([&p.id])?,
                delegated_by: task
                    .delegated_by
                    .as_deref()
                    .map(|id| crate::past::users::named_task(tx, id))
                    .transpose()?
                    .flatten(),
                ..Default::default()
            };
            let chat = match chats::read(tx, &p.id)? {
                ReadChat::Found(chat) => *chat,
                ReadChat::Absent => return Ok(None),
                ReadChat::Unreadable { generation } => {
                    let record = ChatRecord {
                        process: ChatProcess::Unknown,
                        ..Default::default()
                    };
                    let chat = ChatRow {
                        id: p.id,
                        generation,
                        applied_seq: 0,
                        change: 0,
                        record,
                        adapter: None,
                    };
                    return Ok(Some(view(chat, around)));
                }
            };
            let offers = profile.and_then(|p| matching(p, &chat.record.tool).ok());
            let permissions = permissions(&offers, &chat.record);
            let around = Around {
                queue: chat_queue(tx, &chat)?,
                sending: sending_since(tx, &chat)?,
                requests: open_requests(tx, &chat.id)?,
                locked_by: locked_by(&offers, &permissions),
                permissions,
                ..around
            };
            Ok(Some(view(chat, around)))
        };
        let read = self.db.read(read).await.internal("read conversation")?;
        read.ok_or_else(|| AgentsError::NotChat {}.into())
    }
}

/// Only the family recorded at admission can give this host instructions.
fn matching(profile: ToolProfile, original: &str) -> Result<(ToolProfile, Family)> {
    let family = crate::profile::chat_family(&profile);
    if let Some(family) = family
        && crate::reserve::tool_name(family, &profile.id) == original
    {
        return Ok((profile, family));
    }
    let label = |name: &str| match name {
        "opencode" => "OpenCode".to_owned(),
        "antigravity" => "Antigravity".to_owned(),
        "claude" => "Claude Code".to_owned(),
        "codex" => "Codex".to_owned(),
        _ => name.to_owned(),
    };
    let current = family.map_or(profile.label, |family| {
        label(&crate::reserve::tool_name(family, &profile.id))
    });
    Err(AgentsError::ChatToolChanged {
        original: label(original),
        current,
    }
    .into())
}
