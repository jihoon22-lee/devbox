//! From the records of the host to the store, and from the store to the tool.

use super::{
    Actor, BATCH, BATCH_BYTES, OPEN, Panicked, SAVE,
    end_host::tell,
    link::{Link, add_unsent, process_of},
    wake::Wake,
};
use crate::{
    chat::{
        apply::{Change, apply_then},
        fault::Fault,
        idle::unrested,
        model::ChatProcess,
        procs::since_tool,
        queue::{Decided, decide},
        settings,
        store::{self as chats, ChatRow, ReadChat},
        submit::Refusal,
        wire::TrustAnswer,
        write::ChatWrite,
    },
    model::{AgentTask, AgentsError},
    service::{AgentsService, Result, now_ms},
};
use devbox_core::log::place_only;
use devbox_harness::{
    adapter::{Command, ProcessStep},
    client::Received,
    model::text::clean,
    wire::{Entry, ToHost},
};
use devbox_protocol::{Fail, Internal};
use futures::FutureExt;
use rusqlite::Transaction;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
};
use tokio::time::{Duration, Instant, timeout};

/// Decides an ask within the write: it checks, stores, and may name a command to write at once.
type Act = dyn FnOnce(
        &Transaction<'_>,
        &mut ChatRow,
        &mut AgentTask,
        bool,
    ) -> std::result::Result<Option<Command>, Refusal>
    + Send;
pub(super) type Answered<T> =
    dyn Fn(&Transaction<'_>, &ChatRow) -> rusqlite::Result<T> + Send + Sync;

/// Something the app asks of a conversation.
pub(crate) struct Ask<T> {
    pub(in crate::chat) delegated: Option<crate::delegation::send::SendChild>,
    pub(in crate::chat) act: Box<Act>,
    /// Read again where something else is stored before it is sent.
    pub answer: Arc<Answered<T>>,
    pub sends: Sends,
    /// The one the window saw.
    pub generation: u32,
    /// The answer about the folder's settings files that came along.
    pub trust: Option<TrustAnswer>,
    /// The `state` of what runs whose end the user confirmed, for what this very write opens.
    pub ends: Option<String>,
}

impl<T> Ask<T> {
    /// Stores `then` too, unless the ask is refused.
    pub(super) fn and(
        mut self,
        then: impl FnOnce(&Transaction<'_>, &mut ChatRow, &mut AgentTask) -> rusqlite::Result<()>
        + Send
        + 'static,
    ) -> Self {
        let act = self.act;
        self.act = Box::new(move |tx, chat, task, linked| {
            let command = act(tx, chat, task, linked)?;
            then(tx, chat, task)?;
            Ok(command)
        });
        self
    }
}

/// How what is asked is meant to make an instruction go out.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sends {
    /// It is not.
    Nothing,
    /// At once, ahead of the reservations.
    Now,
    /// As a new reservation.
    Reserved,
    /// What waits.
    Waiting,
    /// What waits behind an instruction the user decides about. Nobody asks for it to be sent.
    Settled,
}

/// What a write decided besides what it stored.
#[derive(Default)]
struct Went {
    halts: Option<Vec<String>>,
    dispatch: Vec<crate::chat::asker::Action>,
    /// An instruction, the answer to a request, a setting or a compaction is on its way.
    sent: bool,
    answered: bool,
    set: bool,
    compact: bool,
    /// The tool is off, and an instruction needs it.
    open: bool,
    wake: Option<Wake>,
    /// A setting needs the tool opened again.
    reopen: bool,
    /// The tool could not go on after a rest.
    unrested: bool,
}

/// What may go out with a write.
struct Out {
    inspected: crate::delegation::send::Inspection,
    steer: Option<Command>,
    held: bool,
    baseline: Option<Vec<(i32, u64)>>,
}

impl AgentsService {
    fn send_next(
        &self,
        id: &str,
        link: &mut Link,
        tx: &Transaction<'_>,
        chat: &mut ChatRow,
        task: &mut AgentTask,
        out: Out,
    ) -> rusqlite::Result<Went> {
        let mut went = Went::default();
        let stops = link.stops(tx, chat, task)?;
        if !stops.is_empty() {
            for command in stops {
                self.give_stop(id, link, command);
            }
            return Ok(went);
        }
        if self.chat_profile(task, &chat.record.tool).is_err() {
            return Ok(went);
        }
        let command = match out.steer {
            Some(command) => command,
            None => match decide(tx, chat, task, out.held)? {
                Decided::Send(row) => {
                    match self.instruct(link, tx, chat, task, *row, out.inspected)? {
                        Some(command) => command,
                        None => return Ok(went),
                    }
                }
                Decided::Set => {
                    if let Some(command) = settings::ask(&mut chat.record, now_ms()) {
                        self.give(id, link, command);
                        went.set = true;
                    }
                    return Ok(went);
                }
                Decided::Reopen => {
                    went.reopen = true;
                    return Ok(went);
                }
                Decided::Open | Decided::Nothing => return Ok(went),
            },
        };
        // One that nobody read is empty: then all that runs is asked about.
        if chat.record.baseline.is_none() {
            let runs = out.baseline.unwrap_or_default();
            chat.record.baseline = Some(since_tool(&chat.record, &runs).to_vec());
        }
        link.instructed = true;
        let before = link.writes.len();
        self.give(id, link, command);
        let sent: Vec<u64> = link.writes[before..].iter().map(|write| write.id).collect();
        link.instructions.extend(sent);
        went.sent = true;
        Ok(went)
    }
}

impl Actor {
    /// Takes in what has arrived and stores it, at once unless it is added text alone.
    pub(super) async fn records(&mut self, first: Option<Received>) {
        if let Some(first) = first {
            self.batch(first, BATCH).await;
        } else if self.link.is_some() {
            // The host and the tool stay.
            self.release().await;
            self.again();
        }
    }

    pub(super) async fn batch(&mut self, first: Received, limit: usize) -> usize {
        self.rest.used = Instant::now();
        let (mut bytes, mut count, mut next) = (0, 0, Some(first));
        while let Some(entry) = next {
            bytes += entry.body.len();
            count += 1;
            if self.take(entry).is_err() {
                self.panicked().await;
                return count;
            }
            next = match &mut self.link {
                Some(link) if count < limit.min(BATCH) && bytes < BATCH_BYTES => {
                    link.client.next().now_or_never().flatten()
                }
                _ => None,
            };
        }
        if let Some(link) = &mut self.link {
            if link.urgent {
                self.commit(true).await;
            } else if link.save_at.is_none() {
                link.save_at = Some(Instant::now() + SAVE);
            }
            self.caught_up().await;
        }
        count
    }

    /// One record of the host, into the adapter and into the next write.
    fn take(&mut self, entry: Received) -> std::result::Result<(), Panicked> {
        let Some(link) = &mut self.link else {
            return Ok(());
        };
        if entry.seq <= link.reached.seq {
            return Ok(());
        }
        let was_started = link.reached.started;
        let inputs = link.reached.take(&entry);
        let at_ms = entry.at_ms;
        let prepare = format!("g{}:prepare", link.generation);
        match entry.entry {
            Entry::Started { pid } => {
                link.changes.push(Change::Tool {
                    process: process_of(pid),
                });
                link.urgent = true;
                link.open_until = Some(Instant::now() + OPEN);
                let (tool, open) = (link.tool, link.open.clone());
                let opened = {
                    let _place = place_only();
                    catch_unwind(AssertUnwindSafe(|| tool.open(open)))
                };
                link.adapter = Some(opened.map_err(|_| Panicked)?);
            }
            Entry::Prep if link.preparing => {
                let line = "\n".to_owned() + &clean(&String::from_utf8_lossy(&entry.body));
                add_unsent(link, prepare, line);
            }
            // A preparation that Devbox ends itself did not fail.
            Entry::PrepEnd {
                signal: Some(_), ..
            } if link.ending => {}
            Entry::Out => {}
            Entry::Err if was_started => {}
            Entry::Wrote { id } => {
                link.instruction_written |= link.instructions.remove(&id);
                link.urgent = true;
            }
            Entry::WriteFailed { .. } | Entry::End { .. } => link.urgent = true,
            _ => {
                link.preparing |= matches!(entry.entry, Entry::Prep);
                self.svc.seal(&self.id, link, false);
                link.changes.push(Change::Entry(entry.clone()));
                link.urgent = true;
            }
        }
        for input in inputs {
            self.svc.step(&self.id, link, input, at_ms)?;
        }
        if matches!(entry.entry, Entry::End { .. }) {
            self.svc.seal(&self.id, link, false);
            link.changes.push(Change::Over {
                at_ms,
                asked: link.ending,
            });
            link.over = true;
            link.open_until = None;
            link.wake_at = None;
        }
        Ok(())
    }

    /// Stores everything up to the last record taken, then sends, confirms and ends what that
    /// write decided. `send`: the host is still to be told something.
    pub(super) async fn commit(&mut self, send: bool) {
        loop {
            // Without an ask only a failed write comes back, and it has let go of the connection.
            if let Err(error) = self.transact::<()>(send, None).await {
                self.log_failure(&error);
            }
            if !self.holds_back() {
                return;
            }
        }
    }

    /// An ask of the app, decided and stored after what the host told so far.
    pub(super) async fn asked<T: Send + 'static>(&mut self, ask: Ask<T>) -> Result<T> {
        if self.link.is_some() {
            self.commit(true).await;
        }
        let (read, generation) = (ask.answer.clone(), ask.generation);
        let answer = self.transact(true, Some(ask)).await?;
        let answer = answer.ok_or_else(|| Fail::Internal("an ask without an answer".into()))?;
        Ok(self.read_again(read, generation, answer).await)
    }

    /// Store host records, the app request and the next instruction together, then send.
    pub(super) async fn transact<T: Send + 'static>(
        &mut self,
        send: bool,
        ask: Option<Ask<T>>,
    ) -> Result<Option<T>> {
        let generation = match &self.link {
            Some(link) => link.generation,
            None if ask.is_some() => self.row().await?.0.generation,
            None => return Ok(None),
        };
        // The connection goes into the write to give the adapter the instruction there. An ask
        // may be turned down, so then it goes only when it can take one.
        let asking = ask.is_some();
        let sends = ask.as_ref().map_or(Sends::Nothing, |ask| ask.sends);
        let ends = ask.as_ref().is_some_and(Ask::ends_what_runs);
        let mut link = self
            .link
            .take_if(|link| !asking || link.takes_instructions());
        let linked = link.is_some();
        let held = self.inbox.held();
        let mut baseline = None;
        if let Some(link) = &mut link {
            if send && !held && self.may_instruct(link, sends != Sends::Nothing).await {
                let read = self.svc.processes(&self.id, generation).await;
                baseline = read.ok().map(|processes| processes.now);
            }
            self.svc.seal(&self.id, link, false);
            if std::mem::take(&mut link.instruction_written) {
                self.svc.reached(Fault::SendWritten);
            }
        }
        let svc = self.svc.clone();
        let id = self.id.clone();
        let runtime = tokio::runtime::Handle::current();
        let inspected = match ask.as_ref().and_then(|ask| ask.delegated.as_ref()) {
            Some(guard) => guard.inspect(&svc).await,
            None if send
                && !held
                && link
                    .as_ref()
                    .is_some_and(|l| l.child && l.takes_instructions()) =>
            {
                svc.inspect_queued(id.clone()).await
            }
            None => Err(crate::delegation::seats::No::UnknownChild),
        };
        let stored = self
            .svc
            .chat_write(&self.id, generation, move |tx, chat, task| {
                svc.reached(Fault::StorePanic);
                let mut command = None;
                let mut answer = None;
                let mut went = Went::default();
                if let Some(ask) = ask {
                    if let Some(guard) = ask.delegated
                        && let Err(error) = guard.check(tx, chat, task, inspected.clone())
                    {
                        return Ok((link, Err(Fail::Domain(error)), None));
                    }
                    match (ask.act)(tx, chat, task, linked) {
                        Ok(steer) => command = steer,
                        Err(Refusal::Domain(error)) => {
                            let refused = Err(Fail::Domain(error));
                            return Ok((link, refused, None));
                        }
                        Err(Refusal::Sql(error)) => return Err(error).internal("store an ask"),
                    }
                    answer = Some(ask.answer);
                }
                let changes = link
                    .as_mut()
                    .map(|link| std::mem::take(&mut link.changes))
                    .unwrap_or_default();
                apply_then(tx, chat, task, changes, |tx, chat, task| {
                    let Some(link) = &mut link else {
                        return Ok(Vec::new());
                    };
                    if send && link.takes_instructions() {
                        svc.refuse_on_pipe(&id, link, chat);
                        // An answer, a stop or a compaction is no instruction: nothing follows
                        // its write.
                        let other = command.take_if(|c| !matches!(c, Command::Steer { .. }));
                        if let Some(other) = other {
                            went.answered = matches!(other, Command::Answer { .. });
                            went.compact = matches!(other, Command::Compact);
                            svc.give(&id, link, other);
                        }
                        let out = Out {
                            inspected,
                            steer: command.take(),
                            held,
                            baseline: baseline.take(),
                        };
                        went = Went {
                            answered: went.answered,
                            compact: went.compact,
                            ..svc.send_next(&id, link, tx, chat, task, out)?
                        };
                    }
                    // An opening that Devbox ends itself says nothing about the tool.
                    if !link.ending {
                        went.unrested = unrested(tx, chat, now_ms())?;
                    }
                    Ok(std::mem::take(&mut link.changes))
                })?;
                if let Some(link) = &mut link {
                    link.urgent = false;
                    link.save_at = None;
                    if let Some(last) = link.writes.iter().map(|write| write.id).max() {
                        link.reached.sent = link.reached.sent.max(last);
                    }
                    chat.applied_seq = link.reached.seq;
                    chat.record.setup_host = link.host.filter(|_| !chat.record.started);
                    chat.record.written = link.reached.written;
                    chat.record.sent_write = link.reached.sent;
                    // With the write that says it is off: a daemon that ends here knows why.
                    let off = chat.record.process == ChatProcess::Off;
                    chat.record.idle_stopped |= link.rests && off;
                    if let Some(adapter) = &link.adapter {
                        chat.adapter = Some(adapter.save());
                    }
                } else if sends != Sends::Nothing {
                    // Nothing could write it: what would have to go out now is not taken,
                    // unless the tool is off and opened again for it.
                    match decide(tx, chat, task, held).internal("read instructions")? {
                        Decided::Send(_) => return Err(AgentsError::ChatOff {}.into()),
                        Decided::Open => went.open = true,
                        // It waits for the change that comes before it.
                        Decided::Nothing | Decided::Set | Decided::Reopen => {}
                    }
                }
                if !held && let Some(wake) = Wake::retry(tx, &svc, chat, task, sends, &runtime)? {
                    went.open = chat.record.process == ChatProcess::Off;
                    went.reopen = !went.open;
                    went.wake = Some(wake);
                } else if (went.open || went.reopen) && task.delegated_by.is_some() {
                    went.wake =
                        Some(Wake::mark(tx, &svc, chat, runtime).internal("claim reopening")?);
                }
                went.dispatch = std::mem::take(&mut chat.record.dispatch);
                went.halts = chat.record.halts.take();
                let answer = answer
                    .map(|answer| answer(tx, chat))
                    .transpose()
                    .internal("read the answer")?;
                Ok((link, Ok(answer), Some(went)))
            })
            .await;
        let (link, answer, went) = match stored {
            Ok(ChatWrite::Done(done)) => done,
            Ok(ChatWrite::Panicked) => {
                self.link = None;
                self.broke(generation).await;
                return Err(Fail::Internal("a conversation panicked".into()));
            }
            // Closed, or another generation: nothing of this one is wanted.
            Ok(end @ (ChatWrite::Over | ChatWrite::Unreadable)) => {
                self.link = None;
                // Nobody asked for anything: a task closed under its connection is no failure.
                if !asking {
                    return Ok(None);
                }
                if matches!(end, ChatWrite::Unreadable) {
                    return Err(AgentsError::ChatUnreadable {}.into());
                }
                let state = "closed".into();
                return Err(AgentsError::BadState { state }.into());
            }
            // Not stored, so nothing is sent or confirmed: the stored state is where to go on.
            // A refusal of an ask wrote nothing, and the connection stayed out of it.
            Err(error) => {
                if linked {
                    self.link = None;
                    self.again();
                }
                return Err(error);
            }
        };
        if linked {
            self.link = link;
        }
        let answer = answer?;
        let went = went.unwrap_or_default();
        if let Some(link) = self.link.as_ref().filter(|_| went.unrested) {
            self.svc.chats.never_rest(&link.named);
        }
        if let Some(children) = went.halts {
            self.svc.at(Fault::StopStored).await;
            self.svc.chats.send_halts(&self.svc, children);
        }
        if self.dispatch(went.dispatch) {
            self.svc.at(Fault::CallsStored).await;
        }
        self.wake = went.wake;
        self.open_wanted |= went.open;
        self.reopen_wanted = went.reopen.then_some(ends);
        self.stored().await;
        if went.sent {
            self.svc.reached(Fault::SendStored);
        }
        if went.answered {
            self.svc.reached(Fault::AnswerStored);
        }
        if went.set {
            self.svc.reached(Fault::SetStored);
        }
        if went.compact {
            self.svc.reached(Fault::CompactStored);
        }
        self.tell_host(send).await;
        Ok(answer)
    }

    /// What the stored write said to send, confirm and end.
    async fn tell_host(&mut self, send: bool) {
        let Some(link) = &mut self.link else {
            return;
        };
        let writes = std::mem::take(&mut link.writes);
        let steps = std::mem::take(&mut link.steps);
        if send {
            match &mut link.replay {
                Some(replay) => replay.held.extend(writes),
                None => self.send_writes(writes).await,
            }
            let Some(link) = &self.link else {
                return;
            };
            let seq = link.reached.seq;
            if seq > 0 {
                let _ = link.client.send(ToHost::Ack { seq }, Vec::new());
            }
            for step in steps {
                match step {
                    ProcessStep::CloseInput => {
                        let _ = link.client.send(ToHost::CloseInput, Vec::new());
                    }
                    ProcessStep::Terminate => {
                        let _ = link.client.send(ToHost::Terminate, Vec::new());
                    }
                    ProcessStep::Kill => tell(link.host),
                }
            }
        }
        let Some(link) = &mut self.link else {
            return;
        };
        if link.over {
            // The host leaves once it has the confirmation, which must be written first.
            let closed = async { while link.client.next().await.is_some() {} };
            let _ = timeout(Duration::from_secs(2), closed).await;
            self.svc.remove_asker(&self.id, link.generation);
            self.link = None;
        }
    }

    /// After a write: the numbers for later notices, and the held pieces it now holds.
    pub(super) async fn stored(&mut self) {
        let id = self.id.clone();
        let read = self
            .svc
            .db
            .read(move |tx| Ok((chats::read(tx, &id)?, chats::open_items(tx, &id)?)))
            .await;
        let Some(link) = &mut self.link else {
            return;
        };
        for (position, part) in link.held.drain(..) {
            self.svc.live.saved(&self.id, position, part);
        }
        let Ok((chat, items)) = read else {
            return;
        };
        if let ReadChat::Found(chat) = chat {
            link.delegate_until = self.svc.connect_until(&chat.record);
            (link.change, link.head) = (chat.change, chat.record.head);
        }
        for item in items {
            let text = link.texts.entry(item.key).or_default();
            text.position = Some(item.position);
            text.part = text.part.max(item.stored.part);
        }
    }
}
