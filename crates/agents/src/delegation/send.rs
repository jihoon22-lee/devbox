//! Recheck a delegated send at the child's actor before accepting it.
use super::{
    PairPlace, Recheck, calls,
    result::{self, ChildState},
    run::failed,
    seats::{self, Caller, No},
    store::StoredPair,
};
use crate::{
    AgentTask, AgentsError, AgentsService, ChatRecord,
    chat::{
        conversation::features_of,
        fault::Fault,
        launch,
        model::{InstructionState, SubmitHow, SubmitInstruction},
        store::{self as chats, ChatRow, InstructionRow, ReadChat},
    },
    reserve::named_family,
    service::now_ms,
    store,
};
use devbox_harness::{
    adapter::{self, ChatContent, FolderSettings},
    rights::{Rights, reach},
    settings_hash,
};
use devbox_protocol::Fail;
use rusqlite::{OptionalExtension, Transaction, params};
use std::{path::Path, sync::Arc};
use tokio::sync::oneshot;

impl AgentsService {
    pub(super) async fn send_child(
        &self,
        from: &Caller,
        n: u32,
        instruction: String,
        target: &mut String,
    ) -> Result<(), No> {
        let parent = from.parent.clone();
        let (task, chat, seat, current) = self
            .db
            .read(move |tx| {
                let Some(id) = result::child(tx, &parent, n)? else {
                    return Ok(Err(No::UnknownChild));
                };
                let Some(task) = store::get(tx, &id)? else {
                    return Ok(Err(No::UnknownChild));
                };
                if task.delegated_by.as_ref() != Some(&parent) {
                    return Ok(Err(No::UnknownChild));
                }
                let ReadChat::Found(chat) = chats::read(tx, &id)? else {
                    return Ok(Err(No::NotResting));
                };
                let body = seats::bound(tx, &id)?;
                let current = seats::target(tx, &parent, &body.pair)?;
                Ok(Ok((task, chat, body, current)))
            })
            .await
            .map_err(|_| failed())??;
        target.clone_from(&seat.pair);
        let (_, current) = current?;
        let check = self.send_check(&task, &chat, seat, current).await?;
        let request = SubmitInstruction {
            id: task.id,
            generation: chat.generation,
            request_id: calls::request_id(from),
            content: ChatContent::Text {
                text: instruction,
                images: vec![],
            },
            how: SubmitHow::Send,
            trust: None,
            stop_running: false,
            confirmed: None,
        };
        let (refuse, mut refused) = oneshot::channel();
        let guard = SendChild {
            from: from.clone(),
            number: n,
            check,
            refuse,
        };
        let (guard, allowed) = self
            .db
            .read(move |tx| {
                let allowed = guard.admit(tx)?;
                Ok((guard, allowed))
            })
            .await
            .map_err(|_| failed())?;
        allowed?;
        self.at(Fault::ChildChecked).await;
        let sent = self
            .submit_child(request, features_of(&chat.record), guard)
            .await;
        if let Ok(no) = refused.try_recv() {
            return Err(no);
        }
        match sent {
            Ok(_) => Ok(()),
            Err(Fail::Domain(AgentsError::SeatsFull { .. })) => Err(No::Busy),
            Err(Fail::Domain(AgentsError::FolderShared { task })) => Err(No::Shared(task)),
            Err(Fail::Domain(AgentsError::FolderTrust { .. })) => Err(No::ChildSettings),
            Err(_) => Err(No::NotResting),
        }
    }

    async fn send_check(
        &self,
        task: &AgentTask,
        chat: &ChatRow,
        seat: seats::Body,
        current: StoredPair,
    ) -> Result<Arc<Check>, No> {
        let folder_id = seat
            .work_id(&task.workdir)
            .ok_or(No::ChildFolder)?
            .to_owned();
        if super::pairs::identity(Path::new(&task.workdir))
            .await
            .as_ref()
            != Some(&folder_id)
        {
            return Err(No::ChildFolder);
        }
        let confirmed = seat.confirmed;
        let (profile, family) = self
            .chat_profile(task, &chat.record.tool)
            .map_err(|_| No::Confirm(Recheck::Profile))?;
        if task.profile != confirmed.pair.profile
            || named_family(&chat.record.tool) != Some(family)
            || current.pair.profile != task.profile
            || current.seen.profile != confirmed.seen.profile
        {
            return Err(No::Confirm(Recheck::Profile));
        }
        if current.pair.place != confirmed.pair.place
            || current.seen.folder_id != confirmed.seen.folder_id
        {
            return Err(No::Confirm(Recheck::Folder));
        }
        let uses = chat
            .record
            .open
            .as_ref()
            .map_or(confirmed.seen.settings, |o| o.trust);
        Ok(Arc::new(Check {
            parent: task.delegated_by.clone().ok_or(No::UnknownChild)?,
            current,
            confirmed,
            task: task.id.clone(),
            generation: chat.generation,
            folder: task.workdir.clone(),
            folder_id,
            uses,
            command: profile.command,
            family,
        }))
    }

    /// Only a stored parent instruction needs another inspection. The child's
    /// last turn and the parent's original call may both be over by now.
    pub(crate) async fn inspect_queued(&self, id: String) -> Inspection {
        let (task, chat, seat, current) = self
            .db
            .read(move |tx| {
                let queued = tx
                    .prepare_cached(
                        "SELECT 1 FROM agents_instructions WHERE chat=?1 AND state='queued'
                 AND json_valid(body) AND json_extract(body,'$.byParent')=1",
                    )?
                    .exists([&id])?;
                if !queued {
                    return Ok(Err(No::UnknownChild));
                }
                let Some(task) = store::get(tx, &id)? else {
                    return Ok(Err(No::UnknownChild));
                };
                let Some(parent) = &task.delegated_by else {
                    return Ok(Err(No::UnknownChild));
                };
                let ReadChat::Found(chat) = chats::read(tx, &id)? else {
                    return Ok(Err(No::NotResting));
                };
                let seat = seats::bound(tx, &id)?;
                let current = seats::target(tx, parent, &seat.pair)?;
                Ok(Ok((task, chat, seat, current)))
            })
            .await
            .map_err(|_| failed())??;
        let (_, current) = current?;
        self.send_check(&task, &chat, seat, current)
            .await?
            .inspect(self)
            .await
    }
}

pub(crate) type Inspection = Result<Arc<Check>, No>;

pub(crate) struct Check {
    parent: String,
    task: String,
    current: StoredPair,
    confirmed: StoredPair,
    generation: u32,
    folder: String,
    folder_id: String,
    uses: FolderSettings,
    command: String,
    family: adapter::Family,
}

pub(crate) struct SendChild {
    from: Caller,
    number: u32,
    check: Arc<Check>,
    refuse: oneshot::Sender<No>,
}

impl Check {
    /// Run after the actor has caught up and checked trust, outside the database write.
    async fn inspect(self: Arc<Self>, svc: &AgentsService) -> Inspection {
        let check = self.clone();
        let reason = svc.recheck(&check.current).await;
        let home = svc.paths.home.clone();
        let unchanged = launch::call_tool(
            tokio::time::Instant::now() + svc.opening_limit(),
            move || {
                let seen = &check.confirmed.seen;
                let work = Path::new(&check.folder);
                let owner = Path::new(&seen.folder);
                if !settings_hash::same_folder(owner, &seen.folder_id)
                    || !settings_hash::same_folder(work, &check.folder_id)
                {
                    return Err(No::ChildFolder);
                }
                let tool = adapter::tool(check.family);
                let Ok(found) = tool.trust_files(&launch::place(work, &home, &check.command))
                else {
                    return Err(No::ChildSettings);
                };
                if check.uses == FolderSettings::Without && seen.settings == FolderSettings::Without
                {
                    return Ok(found.without);
                }
                let Ok(files) = settings_hash::of_worktree(work, owner, &found.files) else {
                    return Err(No::ChildSettings);
                };
                Ok(settings_hash::still(&seen.files, &files).is_ok()
                    && (work != owner || seen.files.iter().all(|file| files.contains(file))))
            },
        )
        .await
        .map_err(|_| No::ChildSettings)??;
        if !unchanged {
            return Err(No::ChildSettings);
        }
        reason.map_or(Ok(self), |why| Err(No::Confirm(why)))
    }
}

impl SendChild {
    pub(crate) async fn inspect(&self, svc: &AgentsService) -> Inspection {
        self.check.clone().inspect(svc).await
    }

    pub(crate) fn check(
        self,
        tx: &Transaction<'_>,
        chat: &mut ChatRow,
        task: &mut AgentTask,
        inspected: Inspection,
    ) -> Result<(), AgentsError> {
        let check = &self.check;
        if chat.id != check.task || chat.generation != check.generation || task.id != check.task {
            return Err(AgentsError::ChatChanged {
                generation: chat.generation,
            });
        }
        let denial = match self.admit(tx) {
            Ok(Ok(())) => match inspected {
                Ok(_) => return Ok(()),
                Err(no) => no,
            },
            Ok(Err(no)) => no,
            Err(_) => failed(),
        };
        if denial == No::ChildSettings {
            crate::chat::trust::stop_for_trust(chat, task, now_ms());
        }
        let _ = self.refuse.send(denial);
        Err(AgentsError::TurnOver {})
    }
}

fn child_step(record: &ChatRecord) -> Option<Rights> {
    let family = named_family(&record.tool)?;
    let step = |value: &str| reach(family, value).map(|r| r.child);
    let reported = step(record.reported.permission.as_ref()?.value.as_deref()?)?;
    let chosen = step(record.chosen.permission.as_deref()?)?;
    let mut live = reported.max(chosen);
    if let Some(pending) = record
        .pending
        .iter()
        .find(|row| row.shown.key == devbox_harness::model::SettingKey::Permission)
    {
        live = live.max(step(pending.before.as_deref()?)?);
    }
    Some(live)
}

impl SendChild {
    fn admit(&self, tx: &Transaction<'_>) -> rusqlite::Result<Result<(), No>> {
        let from = &self.from;
        if let Err(no) = seats::may(tx, from)? {
            return Ok(Err(no));
        }
        if result::child(tx, &from.parent, self.number)?.as_ref() != Some(&self.check.task) {
            return Ok(Err(No::UnknownChild));
        }
        let Some(task) = store::get(tx, &self.check.task)? else {
            return Ok(Err(No::UnknownChild));
        };
        if task.delegated_by.as_ref() != Some(&from.parent) {
            return Ok(Err(No::UnknownChild));
        }
        match result::state_of(tx, &from.parent, self.number)? {
            Some(ChildState::Finished | ChildState::Stopped) => {}
            Some(ChildState::InTerminal) => return Ok(Err(No::InTerminal)),
            None => return Ok(Err(No::UnknownChild)),
            _ => return Ok(Err(No::NotResting)),
        }
        let ReadChat::Found(child) = chats::read(tx, &task.id)? else {
            return Ok(Err(No::NotResting));
        };
        if crate::chat::settings::setting(&child.record).is_some() {
            return Ok(Err(No::NotResting));
        }
        self.check.allowed(tx, &child, &task)
    }
}

impl Check {
    /// Read permissions from the row being written, including this batch's reports.
    pub(crate) fn allowed(
        &self,
        tx: &Transaction<'_>,
        child: &ChatRow,
        task: &AgentTask,
    ) -> rusqlite::Result<Result<(), No>> {
        if task.id != self.task
            || child.id != self.task
            || task.delegated_by.as_ref() != Some(&self.parent)
            || named_family(&child.record.tool) != Some(self.family)
            || child.generation != self.generation
            || task.workdir != self.folder
            || child.record.folder != self.folder
            || task.profile != self.current.pair.profile
        {
            return Ok(Err(No::NotResting));
        }
        let (line, current) = match seats::target(tx, &self.parent, &self.current.pair.id)? {
            Ok(pair) => pair,
            Err(no) => return Ok(Err(no)),
        };
        let seat = seats::bound(tx, &task.id)?;
        let opened = child.record.folder_identity.as_ref();
        if seat.work_id(&task.workdir) != Some(self.folder_id.as_str())
            || (child.record.process != crate::ChatProcess::Off
                && opened.is_some_and(|id| id != &self.folder_id))
        {
            return Ok(Err(No::ChildFolder));
        }
        if current != self.current
            || current.unknown()
            || seat.pair != current.pair.id
            || seat.confirmed != self.confirmed
            || self.confirmed.unknown()
        {
            return Ok(Err(No::Confirm(Recheck::Settings)));
        }
        let chosen = &child.record.chosen;
        if [&seat.confirmed.pair.settings, &current.pair.settings]
            .iter()
            .any(|s| chosen.model != s.model || chosen.effort != s.effort)
        {
            return Ok(Err(No::ChildModel));
        }
        let ReadChat::Found(parent) = chats::read(tx, &self.parent)? else {
            return Ok(Err(No::NoTurn));
        };
        let (Some(parent), Some(child)) = (
            seats::parent_step(&parent.record),
            child_step(&child.record),
        ) else {
            return Ok(Err(No::Permission));
        };
        let pair = current.pair;
        // The confirmed step also includes any authority of the profile command.
        if child > pair.step || pair.step > parent.min(pair.cap).min(self.confirmed.pair.cap) {
            return Ok(Err(No::Permission));
        }
        if matches!(pair.place, PairPlace::Folder { .. })
            && !pair.shared
            && pair.step > Rights::Reads
            && let Some(worker) =
                super::workers::workers(tx, Path::new(&task.workdir), Some(&line), Some(&task.id))?
                    .into_iter()
                    .find(|w| w.runs)
        {
            return Ok(Err(No::Shared(worker.task)));
        }
        Ok(Ok(()))
    }
}

/// The instruction was admitted but withheld before the handoff.
/// Only fixed reasons go to the parent, never a tool message or a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum NotSent {
    Stopped,
    Removed,
    Off,
    Target,
    Settings,
    Model,
    Folder,
    Permission,
    Shared,
}

impl NotSent {
    pub(super) fn reason(self) -> &'static str {
        match self {
            Self::Folder => {
                "The child's work folder changed. The user must restore the original folder or start a new task."
            }
            Self::Model => {
                "The instruction was not sent because the child's model or effort changed. The user must restore the settings or confirm the target again in Devbox."
            }
            Self::Stopped => "The instruction was not sent because work was stopped.",
            Self::Removed => "The user removed the instruction before it was sent.",
            Self::Off => "The instruction was not sent because delegation is switched off.",
            Self::Target => {
                "The instruction was not sent because the target is no longer available. Call list_targets."
            }
            Self::Settings => {
                "The instruction was not sent because the folder settings changed. Only the user can instruct this child now."
            }
            Self::Permission => {
                "The instruction was not sent because the child's permission exceeds what is allowed."
            }
            Self::Shared => {
                "The instruction was not sent because another task is working in the folder."
            }
        }
    }
}

pub(crate) fn not_sent(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    task: &mut AgentTask,
    mut row: InstructionRow,
    no: No,
) -> rusqlite::Result<()> {
    let at_ms = now_ms();
    let (reason, message) = match no {
        No::ChildFolder => (
            NotSent::Folder,
            "작업 폴더가 바뀌어 지시를 보내지 않았습니다. 원래 폴더를 복원하거나 새 작업을 시작하세요.",
        ),
        No::ChildModel => (
            NotSent::Model,
            "모델이나 추론 설정이 바뀌어 지시를 보내지 않았습니다. 원래 설정으로 되돌리거나 맡길 대상을 다시 확인하세요.",
        ),
        No::Stopping => (NotSent::Stopped, "작업을 멈춰 지시를 보내지 않았습니다."),
        No::Off => (NotSent::Off, "작업 위임이 꺼져 지시를 보내지 않았습니다."),
        No::ChildSettings => {
            crate::chat::trust::stop_for_trust(chat, task, at_ms);
            (
                NotSent::Settings,
                "폴더의 설정이 바뀌어 지시를 보내지 않았습니다.",
            )
        }
        No::Permission | No::Confirm(Recheck::Permission) => (
            NotSent::Permission,
            "허용한 권한을 확인할 수 없어 지시를 보내지 않았습니다.",
        ),
        No::Shared(_) => (
            NotSent::Shared,
            "다른 작업이 이 폴더를 사용 중이라 지시를 보내지 않았습니다.",
        ),
        _ => (
            NotSent::Target,
            "맡길 대상을 확인할 수 없어 지시를 보내지 않았습니다.",
        ),
    };
    row.state = InstructionState::Refused;
    if let Some(stored) = &mut row.stored {
        stored.reason = Some(message.into());
        stored.at_ms = at_ms;
    }
    let direct = chat.record.direct.take_if(|id| *id == row.id);
    if direct.is_some() || chat.record.child_instruction.as_ref() == Some(&row.id) {
        chat.record.last_child_turn = None;
        chat.record.child_not_sent = Some(reason);
        chat.record.new_child_news = true;
    }
    chats::put_instruction(tx, chat, &row)
}

// A direct send can overtake older paused reservations. Keep every ID
// until the next withdrawal, including Sending rows that might come back
// as Queued when a new host greeting proves non-delivery.
pub(super) fn withhold(
    tx: &Transaction<'_>,
    parent: Option<&str>,
    child: Option<&str>,
) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE agents_children AS c
         SET body=json_set(c.body,'$.withheld',json((
             SELECT json_group_array(i.id) FROM agents_instructions i
             WHERE i.chat=c.task AND i.state IN ('queued','sending')
             AND json_valid(i.body) AND json_extract(i.body,'$.byParent')=1
         )),'$.stopped',?3)
         WHERE c.state='bound' AND json_valid(c.body) AND (c.parent=?1 OR c.task=?2)",
        params![parent, child, child.is_some()],
    )?;
    Ok(())
}

fn withdrawn(stopped: bool) -> No {
    if stopped { No::Stopping } else { No::Off }
}

impl Check {
    // The same grant and binding must still allow this instruction both
    // when marking it Sending and when handing it to the host.
    pub(crate) fn delivery(
        &self,
        tx: &Transaction<'_>,
        chat: &ChatRow,
        task: &AgentTask,
        id: &str,
    ) -> rusqlite::Result<Result<(), No>> {
        if super::stop::pending(tx, &chat.id)? {
            return Ok(Err(No::Stopping));
        }
        // json_each also reads a single ID written by an earlier daemon.
        let stopped = tx
            .query_row(
                "SELECT json_extract(c.body,'$.stopped') FROM agents_children c,
             json_each(c.body,'$.withheld') w
             WHERE c.task=?1 AND c.state='bound' AND w.value=?2",
                params![chat.id, id],
                |r| r.get::<_, bool>(0),
            )
            .optional()?;
        if let Some(stopped) = stopped {
            return Ok(Err(withdrawn(stopped)));
        }
        self.allowed(tx, chat, task)
    }
}

pub(crate) fn settle_withheld(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    task: &mut AgentTask,
) -> rusqlite::Result<()> {
    if task.delegated_by.is_none() {
        return Ok(());
    }
    let sql = "SELECT i.id,json_extract(c.body,'$.stopped') FROM agents_children c,
        json_each(c.body,'$.withheld') w JOIN agents_instructions i ON i.id=w.value
        WHERE c.task=?1 AND c.state='bound' AND json_valid(c.body)
        AND i.chat=c.task AND i.state='queued'";
    let rows = tx
        .prepare_cached(sql)?
        .query_map([&chat.id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, stopped) in rows {
        if let Some((_, row)) = chats::instruction(tx, &id)?
            && row.stored.as_ref().is_some_and(|s| s.by_parent)
        {
            not_sent(tx, chat, task, row, withdrawn(stopped))?;
        }
    }
    Ok(())
}
