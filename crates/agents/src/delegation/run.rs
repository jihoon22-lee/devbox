//! The actor records a call, then a worker runs it without holding up that actor.
use super::{
    PairPlace, Recheck, RefusedStart, RefusedWhy,
    calls::{self, Claim, Reply},
    result::{self, ChildState},
    seats::{self, Caller, No},
    start::framed,
    stop,
    store::{StoredPair, delegation},
    text::{self, Args},
};
use crate::{
    AgentTask, AgentsError, AgentsService, ChatRecord,
    chat::{
        ChatWrite,
        conversation::features_of,
        fault::Fault,
        launch,
        model::{SubmitHow, SubmitInstruction},
        store::{self as chats, ChatRow, ReadChat},
    },
    reserve::named_family,
    service::now_ms,
    state::AgentState,
    store,
};
use devbox_harness::{
    adapter::{self, ChatContent, FolderSettings},
    delegate::Asked,
    rights::{Rights, reach},
    settings_hash,
};
use devbox_protocol::{Fail, Internal};
use rusqlite::{Transaction, params};
use std::{path::Path, sync::Arc};
use tokio::sync::oneshot;

fn failed() -> No {
    No::Failed("The task could not be started: Devbox could not complete the request. Nothing was started.".into())
}

fn ok(text: String) -> Reply {
    Reply {
        text,
        error: false,
        gave: None,
    }
}

impl AgentsService {
    pub(crate) async fn run_call(self: Arc<Self>, mut from: Caller) {
        let Some(asked) = self.take_call(&mut from).await else {
            return;
        };
        let mut args = Args::default();
        let result = match text::parse(&asked.name, &asked.arguments) {
            Ok(parsed) => {
                args = parsed;
                self.perform(&from, &asked.name, &mut args).await
            }
            Err(reason) => Err(No::Failed(reason)),
        };
        let parent = from.parent.clone();
        let call = from.call.clone();
        let saved = self
            .chat_write(&parent, from.generation, move |tx, chat, _| {
                finish(tx, chat, &from, &asked.name, &args, result)
                    .internal("store delegated reply")
            })
            .await;
        if matches!(saved, Ok(ChatWrite::Done(true))) {
            self.chats.tell(&parent, vec![call]);
        }
    }

    async fn take_call(&self, from: &mut Caller) -> Option<Asked> {
        let signal = self.chats.call_signal(&from.parent);
        loop {
            let notified = signal.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let mut read = from.clone();
            let ((claim, turn), _) = self
                .db
                .write(move |tx| Ok((calls::claim(tx, &mut read)?, read.turn)))
                .await
                .ok()?;
            match claim {
                Claim::Done => return None,
                Claim::Ready(asked) => {
                    from.turn = turn;
                    return Some(asked);
                }
                Claim::Wait => tokio::select! {_=notified=>{},_=self.stop.cancelled()=>return None},
            }
        }
    }

    async fn perform(
        self: &Arc<Self>,
        from: &Caller,
        name: &str,
        args: &mut Args,
    ) -> Result<(Reply, Option<ChildState>), No> {
        if name == "list_targets" {
            let list = text::list(self, from.parent.clone())
                .await
                .ok_or_else(failed)?;
            return Ok((ok(list), None));
        }
        let number = || text::number(&args.child).ok_or(No::UnknownChild);
        if name == "child_status" {
            let (reply, state) = result::status(self, from, number()?).await?;
            return Ok((reply, Some(state)));
        }
        let caller = from.clone();
        self.db
            .read(move |tx| seats::may(tx, &caller))
            .await
            .map_err(|_| failed())??;
        let reply = match name {
            "start_child" => {
                let started = self
                    .start_child(from, &args.target, &args.instruction)
                    .await
                    .map_err(|_| failed())??;
                let id = started.task;
                self.db
                    .read(move |tx| {
                        let body = seats::bound(tx, &id)?;
                        let ReadChat::Found(chat) = chats::read(tx, &id)? else {
                            return Err(rusqlite::Error::QueryReturnedNoRows);
                        };
                        Ok(text::started(
                            started.number,
                            &body.confirmed.pair.name,
                            text::agent(named_family(&chat.record.tool)),
                        ))
                    })
                    .await
                    .map_err(|_| failed())?
            }
            "send_child" => {
                let instruction = framed(&args.instruction)?;
                self.send_child(from, number()?, instruction, &mut args.target)
                    .await?;
                "Sent.".to_owned()
            }
            "stop_child" => self.stop_child(from, number()?).await?,
            _ => return Err(No::Failed(text::UNREADABLE.into())),
        };
        Ok((ok(reply), None))
    }

    async fn stop_child(self: &Arc<Self>, from: &Caller, n: u32) -> Result<String, No> {
        let caller = from.clone();
        let result = self
            .chat_write(&from.parent, from.generation, move |tx, _, _| {
                stop::halt_from(tx, &caller, n).internal("halt delegated task")
            })
            .await
            .map_err(|_| failed())?;
        let ChatWrite::Done(marked) = result else {
            return Err(No::NoTurn);
        };
        if let Some(child) = marked? {
            self.chats.send_halts(self, vec![child]);
            self.chats.tell(&from.parent, vec![from.call.clone()]);
            Ok("Stopping.".into())
        } else {
            Ok(format!("child-{n} is not doing anything."))
        }
    }

    async fn send_child(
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
                if super::ends::in_terminal(&task) {
                    return Ok(Err(No::InTerminal));
                }
                if task.state == AgentState::Closed {
                    return Ok(Err(No::NotResting));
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
        let reason = self.recheck(&current).await;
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
        let work = task.workdir.clone();
        let home = self.paths.home.clone();
        let seen = confirmed.seen.clone();
        let uses = chat.record.open.as_ref().map_or(seen.settings, |o| o.trust);
        let unchanged = launch::call_tool(
            tokio::time::Instant::now() + self.opening_limit(),
            move || {
                let work = Path::new(&work);
                let owner = Path::new(&seen.folder);
                if !settings_hash::same_folder(owner, &seen.folder_id)
                    || std::fs::canonicalize(work).ok().as_deref() != Some(work)
                {
                    return false;
                }
                let tool = adapter::tool(family);
                let Ok(found) = tool.trust_files(&launch::place(work, &home, &profile.command))
                else {
                    return false;
                };
                if uses == FolderSettings::Without && seen.settings == FolderSettings::Without {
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
        if let Some(why) = reason {
            return Err(No::Confirm(why));
        }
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

type Outcome = Result<(Reply, Option<ChildState>), No>;

fn finish(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    from: &Caller,
    name: &str,
    args: &Args,
    result: Outcome,
) -> rusqlite::Result<bool> {
    if !calls::waiting(tx, from)? {
        return Ok(false);
    }
    let mut row = delegation(tx, &chat.id)?;
    let target = row
        .as_ref()
        .and_then(|r| r.stored.pairs.iter().find(|p| p.pair.id == args.target));
    let label = target.map_or(args.target.as_str(), |p| &p.pair.name);
    let (reply, refused) = match result {
        Ok((reply, state)) => {
            if let Some(state) = state
                && let Some(n) = text::number(&args.child)
            {
                tx.execute("UPDATE agents_children SET body=json_set(body,'$.told',?3) WHERE parent=?1 AND number=?2 AND state<>'returned'",
                    params![chat.id,n,state.label()])?;
            }
            (reply, None)
        }
        Err(no) => {
            let text = text::refused(tx, &chat.id, &no, args, label)?;
            let why = match no {
                No::Confirm(recheck) => Some(RefusedWhy::Confirm { recheck }),
                No::Permission => Some(RefusedWhy::Permission {}),
                No::Shared(task) => Some(RefusedWhy::Shared { task }),
                _ => None,
            };
            (
                Reply {
                    text,
                    error: true,
                    gave: None,
                },
                why.map(|why| RefusedStart {
                    name: label.into(),
                    why,
                    at_ms: now_ms(),
                }),
            )
        }
    };
    if (refused.is_some() || (name == "start_child" && !reply.error))
        && let Some(row) = row.as_mut()
        && row.enabled
        && row.stored.refused != refused
    {
        let body = serde_json::to_string(&refused)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        tx.execute(
            "UPDATE agents_delegation SET body=json_set(body,'$.refused',json(?2)) WHERE parent=?1",
            [&chat.id, &body],
        )?;
        chat.record.announce = true;
    }
    calls::answered(tx, from, reply)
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
}

pub(crate) struct SendChild {
    check: Arc<Check>,
    refuse: oneshot::Sender<No>,
}

impl SendChild {
    pub(crate) fn check(
        self,
        tx: &Transaction<'_>,
        chat: &ChatRow,
        task: &AgentTask,
    ) -> Result<(), AgentsError> {
        let check = &self.check;
        if chat.id != check.task || chat.generation != check.generation || task.id != check.task {
            return Err(AgentsError::ChatChanged {
                generation: chat.generation,
            });
        }
        let denial = match check.allowed(tx) {
            Ok(Ok(())) => return Ok(()),
            Ok(Err(no)) => no,
            Err(_) => failed(),
        };
        let _ = self.refuse.send(denial);
        Err(AgentsError::TurnOver {})
    }
}

fn child_step(record: &ChatRecord) -> Option<Rights> {
    let family = named_family(&record.tool)?;
    let step = |value: &str| reach(family, value).map(|r| r.child);
    let reported = step(record.reported.permission.as_ref()?.value.as_deref()?)?;
    let chosen = step(record.chosen.permission.as_deref()?)?;
    Some(reported.max(chosen))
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
        if super::ends::in_terminal(&task) {
            return Ok(Err(No::InTerminal));
        }
        let ReadChat::Found(child) = chats::read(tx, &task.id)? else {
            return Ok(Err(No::NotResting));
        };
        if child.generation != self.generation
            || task.workdir != self.folder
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
        if !matches!(task.state, AgentState::Idle | AgentState::Review)
            || seats::busy(tx, &task.id)?
            || stop::pending(tx, &task.id)?
            || task.chat.as_ref().is_some_and(|s| s.unknown)
        {
            return Ok(Err(No::NotResting));
        }
        let (Some(parent), Some(child)) = (
            seats::parent_step(&parent.record),
            child_step(&child.record),
        ) else {
            return Ok(Err(No::Permission));
        };
        let pair = current.pair;
        let child = child.max(pair.step).max(self.confirmed.pair.step);
        if child > parent.min(pair.cap).min(self.confirmed.pair.cap) {
            return Ok(Err(No::Permission));
        }
        if matches!(pair.place, PairPlace::Folder { .. })
            && !pair.shared
            && child > Rights::Reads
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
