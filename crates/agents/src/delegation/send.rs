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
        model::{SubmitHow, SubmitInstruction},
        store::{self as chats, ChatRow, ReadChat},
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
use rusqlite::Transaction;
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
        let (task, chat, confirmed, current) = self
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
                Ok(Ok((
                    task,
                    chat,
                    body.confirmed,
                    seats::target(tx, &parent, &body.pair)?,
                )))
            })
            .await
            .map_err(|_| failed())??;
        target.clone_from(&confirmed.pair.id);
        let (_, current) = current?;
        let (profile, family) = self
            .chat_profile(&task, &chat.record.tool)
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
        let folder_id = super::pairs::identity(Path::new(&task.workdir)).await;
        let uses = chat
            .record
            .open
            .as_ref()
            .map_or(confirmed.seen.settings, |o| o.trust);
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
        let check = Arc::new(Check {
            from: from.clone(),
            number: n,
            current,
            confirmed,
            task: request.id.clone(),
            generation: chat.generation,
            folder: task.workdir,
            folder_id,
            uses,
            command: profile.command,
            family,
        });
        let guard = SendChild {
            check: check.clone(),
            refuse,
        };
        self.db
            .read(move |tx| check.allowed(tx))
            .await
            .map_err(|_| failed())??;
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
}

// The same facts are checked before contacting the actor and inside the instruction write.
struct Check {
    from: Caller,
    number: u32,
    task: String,
    current: StoredPair,
    confirmed: StoredPair,
    generation: u32,
    folder: String,
    folder_id: Option<String>,
    uses: FolderSettings,
    command: String,
    family: adapter::Family,
}

pub(crate) struct SendChild {
    check: Arc<Check>,
    refuse: oneshot::Sender<No>,
}

impl SendChild {
    /// Run after the actor has caught up and checked trust, outside the database write.
    pub(crate) async fn inspect(&self, svc: &AgentsService) -> Result<(), No> {
        let check = self.check.clone();
        let reason = svc.recheck(&check.current).await;
        let home = svc.paths.home.clone();
        let unchanged = launch::call_tool(
            tokio::time::Instant::now() + svc.opening_limit(),
            move || {
                let seen = &check.confirmed.seen;
                let work = Path::new(&check.folder);
                let owner = Path::new(&seen.folder);
                if !settings_hash::same_folder(owner, &seen.folder_id)
                    || !check
                        .folder_id
                        .as_ref()
                        .is_some_and(|id| settings_hash::same_folder(work, id))
                {
                    return false;
                }
                let tool = adapter::tool(check.family);
                let Ok(found) = tool.trust_files(&launch::place(work, &home, &check.command))
                else {
                    return false;
                };
                if check.uses == FolderSettings::Without && seen.settings == FolderSettings::Without
                {
                    return found.without;
                }
                let Ok(files) = settings_hash::of_worktree(work, owner, &found.files) else {
                    return false;
                };
                settings_hash::still(&seen.files, &files).is_ok()
                    && (work != owner || seen.files.iter().all(|file| files.contains(file)))
            },
        )
        .await
        .unwrap_or(false);
        if !unchanged {
            return Err(No::ChildSettings);
        }
        reason.map_or(Ok(()), |why| Err(No::Confirm(why)))
    }

    pub(crate) fn check(
        self,
        tx: &Transaction<'_>,
        chat: &mut ChatRow,
        task: &mut AgentTask,
        inspected: Result<(), No>,
    ) -> Result<(), AgentsError> {
        let check = &self.check;
        if chat.id != check.task || chat.generation != check.generation || task.id != check.task {
            return Err(AgentsError::ChatChanged {
                generation: chat.generation,
            });
        }
        let denial = match check.allowed(tx) {
            Ok(Ok(())) => match inspected {
                Ok(()) => return Ok(()),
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

impl Check {
    fn allowed(&self, tx: &Transaction<'_>) -> rusqlite::Result<Result<(), No>> {
        let from = &self.from;
        if let Err(no) = seats::may(tx, from)? {
            return Ok(Err(no));
        }
        if result::child(tx, &from.parent, self.number)?.as_ref() != Some(&self.task) {
            return Ok(Err(No::UnknownChild));
        }
        let Some(task) = store::get(tx, &self.task)? else {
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
        if child.generation != self.generation
            || task.workdir != self.folder
            || child.record.folder != self.folder
            || task.profile != self.current.pair.profile
        {
            return Ok(Err(No::NotResting));
        }
        let (line, current) = match seats::target(tx, &from.parent, &self.current.pair.id)? {
            Ok(pair) => pair,
            Err(no) => return Ok(Err(no)),
        };
        if current != self.current
            || seats::bound(tx, &task.id)?.confirmed != self.confirmed
            || self.confirmed.unknown()
        {
            return Ok(Err(No::Confirm(Recheck::Settings)));
        }
        let ReadChat::Found(parent) = chats::read(tx, &from.parent)? else {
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
        // submit(Send) performs the final room check in this same write.
        Ok(Ok(()))
    }
}
