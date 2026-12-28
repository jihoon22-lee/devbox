//! The settings belong to one task. Only the line's budget can be shared.
use super::{
    DelegationPair, PairChoice, PairPlace, RUNNING, Recheck, RefusedStart, STARTS, ends, seats,
    store::{self, DelegationRow, Stored, StoredPair},
    workers::others,
};
use crate::{
    AgentMode, AgentTask, AgentsError, AgentsService, ChatProcess, GetAgent, TaskRef, TrustAnswer,
    chat::{
        ChatWrite,
        fault::Fault,
        store::{self as chats, ChatRow, ReadChat},
        trust::{Answers, Reply},
    },
    profile,
    reserve::named_family,
    service::Result,
    state::AgentState,
};
use devbox_harness::{adapter, rights::Rights};
use devbox_protocol::{Fail, Internal};
use rusqlite::{Transaction, params};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::Arc};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Delegation {
    pub version: u32,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub budget_uncertain: bool,
    pub pairs: Vec<SeenPair>,
    pub used: u32,
    pub limit: u32,
    pub running_limit: u32,
    pub step: Option<Rights>,
    pub link: DelegateLink,
    pub refused: Option<RefusedStart>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SeenPair {
    #[serde(flatten)]
    pub pair: DelegationPair,
    pub recheck: Option<Recheck>,
    pub label: String,
    pub note: String,
    pub others: Vec<TaskRef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "camelCase")]
pub enum DelegateLink {
    #[default]
    Off,
    Waiting,
    On,
    Missing,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetDelegation {
    pub id: String,
    pub generation: u32,
    pub version: u32,
    pub enabled: bool,
    pub pairs: Vec<PairChoice>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub stop_running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub confirmed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub trust: Option<TrustAnswer>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetFolderWorkers {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PermissionSteps {
    pub value: String,
    pub parent: Rights,
    pub child: Rights,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PairProblem {
    Wider,
    Permission,
    Shared,
    Changed,
    Profile,
    Launcher,
    AskEveryTime,
    Project,
    Settings,
}

pub(crate) fn disable(tx: &Transaction<'_>, chat: &mut ChatRow) -> rusqlite::Result<()> {
    chat.record.announce |= switch_off(tx, &chat.id)?;
    chat.record.grant = None;
    // Close the old grant's calls even if the same targets are enabled again.
    super::calls::end_turn(tx, chat, super::calls::Why::Off)
}

pub(super) fn switch_off(tx: &Transaction<'_>, parent: &str) -> rusqlite::Result<bool> {
    super::send::withhold(tx, Some(parent), None)?;
    let changed = tx.execute(
        "UPDATE agents_delegation SET enabled=0,version=version+1 WHERE parent=?1 AND version>0",
        [parent],
    )?;
    let returned = seats::give_back(tx, parent, None)?;
    Ok(changed > 0 || returned > 0)
}

struct Snapshot {
    link: DelegateLink,
    row: Option<DelegationRow>,
    step: Option<Rights>,
    budget: ends::Budget,
    others: Vec<Vec<TaskRef>>,
}

impl Snapshot {
    fn read(svc: &AgentsService, tx: &Transaction<'_>, task: &AgentTask) -> rusqlite::Result<Self> {
        let id = task.id.as_str();
        let row = store::delegation(tx, id)?;
        let (step, link) = match chats::read(tx, id)? {
            ReadChat::Found(chat) => (step(svc, task, &chat), chat.record.delegate),
            _ => (None, DelegateLink::Off),
        };
        let mut nearby = vec![];
        let budget = ends::budget(tx, task, row.as_ref())?;
        if let Some(row) = &row {
            for target in &row.stored.pairs {
                nearby.push(match target.pair.place {
                    PairPlace::Folder { .. } => others(
                        tx,
                        Path::new(&target.seen.folder),
                        Some(&row.line),
                        Some(id),
                    )?,
                    PairPlace::Project { .. } => vec![],
                });
            }
        }
        Ok(Self {
            link,
            row,
            step,
            budget,
            others: nearby,
        })
    }

    async fn show(self, svc: &AgentsService) -> Delegation {
        let mut result = Delegation {
            version: 0,
            enabled: false,
            pairs: vec![],
            budget_uncertain: self.budget.uncertain,
            used: self.budget.used,
            limit: STARTS,
            running_limit: RUNNING,
            step: self.step.filter(|_| !self.budget.uncertain),
            link: self.link,
            refused: None,
        };
        if let Some(row) = self.row {
            result.version = row.version;
            result.enabled = row.enabled;
            result.refused = row.stored.refused;
            for (target, others) in row.stored.pairs.into_iter().zip(self.others) {
                let recheck = svc.recheck(&target).await;
                let (label, note) = permission_text(svc, &target).unwrap_or_default();
                result.pairs.push(SeenPair {
                    pair: target.pair,
                    recheck,
                    label,
                    note,
                    others,
                });
            }
        }
        result
    }
}

pub(super) fn permission_text(
    svc: &AgentsService,
    target: &StoredPair,
) -> Option<(String, String)> {
    let profile = profile::resolve(&svc.profiles, &target.pair.profile)?;
    let tool = adapter::tool(profile::chat_family(&profile)?);
    let permission = target.pair.settings.permission.as_ref()?;
    let folder = Path::new(&target.seen.folder);
    let shown = target
        .seen
        .files
        .iter()
        .filter(|f| !f.branch)
        .map(|f| folder.join(&f.name))
        .collect::<Vec<_>>();
    let choice = tool
        .permissions(target.seen.settings, &shown, &profile.command)
        .into_iter()
        .find(|c| c.value == *permission)?;
    Some((choice.label, choice.note))
}

fn step(svc: &AgentsService, task: &AgentTask, chat: &ChatRow) -> Option<Rights> {
    let offers = svc.chat_profile(task, &chat.record.tool).ok();
    let record = &chat.record;
    let (_, family) = offers.as_ref()?;
    if Some(*family) != named_family(&record.tool) {
        return None;
    }
    let choices = crate::chat::conversation::permissions(&offers, record);
    if choices.is_empty() {
        return None;
    }
    seats::parent_step(record)
}

struct Basis {
    row: Option<DelegationRow>,
    step: Option<Rights>,
    reopen: bool,
    busy: bool,
}

fn basis(
    svc: &AgentsService,
    tx: &Transaction<'_>,
    task: &AgentTask,
    chat: &ChatRow,
    p: &SetDelegation,
) -> Result<Basis> {
    if chat.generation != p.generation {
        return Err(AgentsError::ChatChanged {
            generation: chat.generation,
        }
        .into());
    }
    if task.state == AgentState::Closed {
        return Err(AgentsError::BadState {
            state: "closed".into(),
        }
        .into());
    }
    if task.mode != AgentMode::Chat || task.was_chat {
        return Err(AgentsError::NotChat {}.into());
    }
    if super::is_child(tx, task).internal("check delegation owner")? {
        return Err(AgentsError::DelegationChild {}.into());
    }
    let (row, version) = if p.enabled {
        let row = store::delegation(tx, &task.id).internal("read delegation settings")?;
        let version = row.as_ref().map_or(0, |r| r.version);
        (row, version)
    } else {
        let version = tx
            .query_row(
                "SELECT coalesce((SELECT version FROM agents_delegation WHERE parent=?1),0)",
                [&task.id],
                |r| r.get(0),
            )
            .internal("read delegation version")?;
        (None, version)
    };
    if version != p.version {
        return Err(AgentsError::DelegationChanged { version }.into());
    }
    if !p.enabled {
        return Ok(Basis {
            row,
            step: None,
            reopen: false,
            busy: false,
        });
    }
    if let Some(row) = row.as_ref().filter(|r| r.version > 0) {
        ends::preview(tx, &task.id, Some(&row.line)).internal("check delegation budget")??;
    }
    let record = &chat.record;
    let supported = named_family(&record.tool).is_some_and(|family| {
        super::supported(family, record.version.as_deref(), svc.delegation_available)
    });
    if task.imported || !supported {
        return Err(AgentsError::DelegationUnavailable {
            tool: profile::resolve(&svc.profiles, &task.profile)
                .map_or_else(|| record.tool.clone(), |p| p.label),
        }
        .into());
    }
    if p.pairs.is_empty() {
        return Err(AgentsError::DelegationEmpty {}.into());
    }
    let step = step(svc, task, chat).ok_or(AgentsError::DelegationStep {})?;
    let reopen = reopens(chat);
    let busy = reopen
        && (record.process != ChatProcess::On
            || record.turn.is_some()
            || record.stopping.is_some()
            || record.compacting.is_some()
            || record.asked.is_some()
            || record.awaiting_turn.is_some()
            || record.direct.is_some()
            || chats::sending(tx, &task.id).internal("check sending")?
            || !chats::open_requests(tx, &task.id)
                .internal("check requests")?
                .is_empty());
    Ok(Basis {
        row,
        step: Some(step),
        reopen,
        busy,
    })
}

fn reopens(chat: &ChatRow) -> bool {
    chat.record.process != ChatProcess::Off
        && chat
            .record
            .open
            .as_ref()
            .and_then(|o| o.delegate.as_ref())
            .is_none()
}

/// Target inspection can take time. The actor checks these assumptions in
/// the save itself and only that write decides whether it needs a new host.
pub(crate) struct Save {
    request: SetDelegation,
    inspected: Option<Inspected>,
    answers: Option<Answers>,
}

struct Inspected {
    folder: String,
    step: Rights,
    stored: Stored,
}

impl Save {
    pub(crate) fn reopens(&self, chat: &ChatRow) -> bool {
        self.request.enabled && reopens(chat)
    }

    pub(crate) async fn trust(
        &self,
        svc: &AgentsService,
        task: &AgentTask,
        chat: &ChatRow,
    ) -> Result<Option<TrustAnswer>> {
        let folder = tokio::fs::canonicalize(&task.workdir).await.map_err(|_| {
            AgentsError::FolderInvalid {
                path: task.workdir.clone(),
            }
        })?;
        let mut answers = self.answers.clone();
        let (_, once) = svc
            .task_answer(
                (task, &chat.record.tool),
                &folder,
                chat.record.chosen.permission.as_deref(),
                Reply::Multiple(answers.as_mut()),
            )
            .await?
            .used()?;
        if let Some(answers) = answers {
            answers.finish()?;
        }
        Ok(once)
    }
}

impl AgentsService {
    pub async fn folder_workers(&self, p: GetFolderWorkers) -> Result<Vec<TaskRef>> {
        let folder = self.checked_folder(&p.path).await?;
        self.db
            .read(move |tx| {
                let row = match &p.id {
                    Some(id) => store::delegation(tx, id)?,
                    None => None,
                };
                others(
                    tx,
                    &folder,
                    row.as_ref().map(|row| row.line.as_str()),
                    p.id.as_deref(),
                )
            })
            .await
            .internal("read folder workers")
    }

    pub async fn delegation(self: &Arc<Self>, p: GetAgent) -> Result<Delegation> {
        let svc = self.clone();
        let snapshot = self
            .db
            .read(move |tx| {
                let Some(task) = crate::store::get(tx, &p.id)? else {
                    return Ok(Err(AgentsError::NotFound { id: p.id }));
                };
                if task.mode != AgentMode::Chat {
                    return Ok(Err(AgentsError::NotChat {}));
                }
                let snapshot = Snapshot::read(&svc, tx, &task)?;
                if snapshot.budget.uncertain
                    && snapshot.row.as_ref().is_none_or(|row| row.version == 0)
                {
                    return Ok(Err(ends::uncertain()));
                }
                Ok(Ok(snapshot))
            })
            .await
            .internal("read delegation")??;
        Ok(snapshot.show(self).await)
    }

    pub async fn set_delegation(self: &Arc<Self>, p: SetDelegation) -> Result<Delegation> {
        let id = p.id.clone();
        if !p.enabled {
            self.store_delegation(
                Save {
                    request: p,
                    inspected: None,
                    answers: None,
                },
                false,
            )
            .await?;
            return self.delegation(GetAgent { id }).await;
        }
        let svc = self.clone();
        let request = p.clone();
        let (task, before) = self
            .db
            .read(move |tx| {
                let id = &request.id;
                let Some(task) = crate::store::get(tx, id)? else {
                    return Ok(Err(AgentsError::NotFound { id: id.clone() }.into()));
                };
                let chat = match chats::read(tx, id)? {
                    ReadChat::Found(chat) => chat,
                    ReadChat::Unreadable { generation } if generation != request.generation => {
                        return Ok(Err(AgentsError::ChatChanged { generation }.into()));
                    }
                    ReadChat::Unreadable { .. } => {
                        return Ok(Err(AgentsError::ChatUnreadable {}.into()));
                    }
                    ReadChat::Absent => return Ok(Err(AgentsError::NotChat {}.into())),
                };
                Ok(basis(&svc, tx, &task, &chat, &request).map(|basis| (task, basis)))
            })
            .await
            .internal("read delegation owner")??;
        self.at(Fault::DelegationRead).await;
        let step = before.step.ok_or(AgentsError::DelegationStep {})?;
        let mut answers = p.trust.clone().map(Answers::new);
        let stored = self
            .prepare_targets(
                &p.pairs,
                before.row.as_ref(),
                step,
                Some(Path::new(&task.workdir)),
                answers.as_mut(),
                None,
            )
            .await?;
        let inspected = Inspected {
            folder: task.workdir.clone(),
            step,
            stored,
        };
        let save = Save {
            request: p,
            inspected: Some(inspected),
            answers,
        };
        if before.reopen && !before.busy {
            // Check the live parent's own question and work before attachment
            // can settle a missing host and lose what it last reported.
            let parent = id.clone();
            let current = self
                .db
                .read(move |tx| chats::read(tx, &parent))
                .await
                .internal("read parent")?;
            if let ReadChat::Found(chat) = current
                && save.reopens(&chat)
            {
                save.trust(self, &task, &chat).await?;
                let p = &save.request;
                let confirmed = p.confirmed.as_deref().filter(|_| p.stop_running);
                let stop = self.may_end(&task, confirmed).await?;
                let held = self.hold_chat(&task, stop, confirmed).await?;
                self.at(Fault::DelegationHeld).await;
                held.save_delegation(save).await?;
                return self.delegation(GetAgent { id }).await;
            }
        }
        if let Some(answers) = &save.answers {
            answers.finish()?;
        }
        self.store_delegation(save, false).await?;
        self.delegation(GetAgent { id }).await
    }

    pub(crate) async fn store_delegation(
        self: &Arc<Self>,
        save: Save,
        held: bool,
    ) -> Result<Option<u32>> {
        let p = save.request;
        let id = p.id.clone();
        let svc = self.clone();
        let written = self
            .chat_write(&id, p.generation, move |tx, chat, task| {
                let now = basis(&svc, tx, task, chat, &p)?;
                if now.busy || now.reopen && !held {
                    return Err(AgentsError::TurnRunning {}.into());
                }
                let version = p.version.checked_add(1).ok_or(AgentsError::InvalidInput)?;
                if let Some(Inspected {
                    folder,
                    step,
                    stored,
                }) = save.inspected
                {
                    if now.step != Some(step) || task.workdir != folder {
                        return Err(AgentsError::DelegationChanged { version: p.version }.into());
                    }
                    stored.check_parents(&p.pairs, task, chat)?;
                    if let Some(before) = now.row {
                        seats::reconfirm_models(tx, &before, &p.pairs, &stored)
                            .internal("confirm child model")?;
                    }
                    if p.version == 0 {
                        super::ends::first_grant(tx, &chat.id, &stored)?;
                    } else {
                        let body = serde_json::to_string(&stored).internal("encode delegation")?;
                        tx.execute(
                            "UPDATE agents_delegation SET enabled=1,version=version+1,body=?2
                         WHERE parent=?1",
                            params![chat.id, body],
                        )
                        .internal("change delegation")?;
                    }
                    super::calls::renew(tx, chat, version).internal("renew delegation")?;
                } else {
                    disable(tx, chat).internal("disable delegation")?;
                }
                Ok((now.reopen.then_some(version), chat.record.grant))
            })
            .await?;
        match written {
            ChatWrite::Done((reopen, grant)) => {
                if let Some(super::calls::Grant::Waiting(v)) = grant {
                    self.chats.grant(&id, v);
                }
                Ok(reopen)
            }
            ChatWrite::Unreadable => Err(AgentsError::ChatUnreadable {}.into()),
            ChatWrite::Over => {
                let current = self.get(&id).await?;
                if current.state == AgentState::Closed {
                    return Err(AgentsError::BadState {
                        state: "closed".into(),
                    }
                    .into());
                }
                Err(AgentsError::ChatChanged {
                    generation: current.chat.map_or(0, |c| c.generation),
                }
                .into())
            }
            ChatWrite::Panicked => Err(Fail::Internal("change delegation panicked".into())),
        }
    }
}
