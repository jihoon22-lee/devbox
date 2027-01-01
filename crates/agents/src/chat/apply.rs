//! What a host and a tool told, taken into the store. No socket, no clock and no log: the actor
//! gives what arrived and calls [`apply`] inside `chat_write`.
//!
//! A record that arrives again is left out by its number ([`Reached::take`]); the actor builds no
//! [`Change`] for it, and stores `applied_seq` and `written` of its `Reached` with the changes.

mod event;
mod interrupt;
mod item;
mod note;

pub(super) use item::{notice, user};
pub(super) use note::alert;

use super::model::*;
use super::queue;
use super::settings;
use super::store::{self as chats, ChatRow};
use crate::{model::AgentTask, service::Result};
use devbox_harness::{
    adapter::{Event, Input, Stream, TurnEnd},
    client::Received,
    model::{ItemStatus, NoticeCode, NoticeLevel, SettingKey},
    wire::Entry,
};
use devbox_protocol::Internal;
use rusqlite::Transaction;

/// How far the records have been taken. The actor carries it between two writes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reached {
    pub seq: u64,
    pub sent: u64,
    pub written: u64,
    /// The tool is running: only now does the adapter get lines.
    pub started: bool,
}

impl Reached {
    /// Where the stored conversation stands.
    pub fn of(chat: &ChatRow) -> Self {
        Self {
            seq: chat.applied_seq,
            sent: chat.record.sent_write,
            written: chat.record.written,
            started: chat.record.started,
        }
    }

    /// The inputs for the adapter. Empty for a number that was taken before.
    pub fn take<'a>(&mut self, entry: &'a Received) -> Vec<Input<'a>> {
        if entry.seq <= self.seq {
            return vec![];
        }
        self.seq = entry.seq;
        let line = |stream| Input::Line {
            stream,
            bytes: &entry.body,
        };
        match entry.entry {
            Entry::Started { .. } => {
                self.started = true;
                vec![Input::Started]
            }
            Entry::Wrote { id } => {
                self.written = self.written.max(id);
                vec![Input::Wrote(id)]
            }
            Entry::WriteFailed { id } => {
                self.written = self.written.max(id);
                vec![Input::NotWritten(id)]
            }
            // The adapter's contract forbids anything before `Started`; an `Err` there is the
            // host's reason, which `apply` reads from the record.
            _ if !self.started => vec![],
            Entry::Out => vec![line(Stream::Out)],
            Entry::Err => vec![line(Stream::Err)],
            Entry::Lost { .. } => vec![Input::Lost],
            Entry::TooLong { stream, .. } => vec![Input::TooLong { stream }],
            Entry::End { code, signal } => {
                // The last entry: a write without a result did not arrive.
                let mut inputs: Vec<_> = (self.written + 1..=self.sent)
                    .map(Input::NotWritten)
                    .collect();
                self.written = self.written.max(self.sent);
                inputs.push(Input::Ended { code, signal });
                inputs
            }
            Entry::Asker { .. }
            | Entry::Asked { .. }
            | Entry::AskOver { .. }
            | Entry::Told { .. } => vec![],
            Entry::Prep | Entry::PrepEnd { .. } => vec![],
        }
    }
}

#[derive(Debug, Clone)]
// Nearly all of them are events; a box would cost more than it saves.
#[allow(clippy::large_enum_variant)]
pub enum Change {
    /// Session-local evidence. This is not a host command or a timeline item.
    Quota {
        at_ms: i64,
        signal: devbox_harness::adapter::QuotaSignal,
    },
    ConnectExpired,
    /// A record `apply` writes down itself: `Prep`, `PrepEnd`, `Lost`, `TooLong`, and an `Err`
    /// that came before `Started`. The first `Prep` line opens the item `g<generation>:prepare`;
    /// the later ones come as `Text`, each a line feed and then the line, which the caller has put
    /// through `clean`: text is stored as given.
    Entry(Received),
    /// The host's `Started`. The actor reads the start time from `/proc`.
    Tool {
        process: Option<(i32, u64)>,
    },
    /// Everything but `Append`.
    Event {
        at_ms: i64,
        event: Event,
    },
    /// Added text. The actor numbers the pieces.
    Text {
        key: String,
        part: u32,
        text: String,
    },
    /// The conversation cannot go on as it is, for a reason the records do not carry. The first
    /// reason stays.
    Failed {
        at_ms: i64,
        failure: ChatFailure,
    },
    /// A `Set` of this setting certainly did not reach the tool.
    NotSet {
        at_ms: i64,
        key: SettingKey,
    },
    /// A refusal can still be owed even though the host never got it.
    UnwrittenAnswer {
        at_ms: i64,
        request: String,
    },
    /// Recovery confirmed that the host never got this interrupt.
    UnwrittenInterrupt {
        at_ms: i64,
        turn: String,
    },
    /// The process has ended. `asked`: we told it to.
    Over {
        at_ms: i64,
        asked: bool,
    },
    /// The files of the folder are not those the open tool was opened with, so an instruction was
    /// held back.
    FolderChanged {
        at_ms: i64,
    },
}

/// What was being done when the process ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Left {
    pub turn: bool,
    pub sending: bool,
    pub answering: bool,
}

impl Left {
    pub fn busy(&self) -> bool {
        self.turn || self.sending || self.answering
    }
}

/// Takes `changes` in their order and settles the state and the notice once, at the end.
pub fn apply(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    task: &mut AgentTask,
    changes: Vec<Change>,
) -> Result<()> {
    apply_then(tx, chat, task, changes, |_, _, _| Ok(Vec::new()))
}

/// [`apply`], with `then` between the changes and the state: what it decides and the changes it
/// answers are settled together with them, so no notice tells of a pause that was not one.
pub(crate) fn apply_then(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    task: &mut AgentTask,
    changes: Vec<Change>,
    then: impl FnOnce(&Transaction<'_>, &mut ChatRow, &mut AgentTask) -> rusqlite::Result<Vec<Change>>,
) -> Result<()> {
    Applying::new(tx, chat, task)
        .run(changes, then)
        .internal("apply conversation")
}

/// A lost ticket cannot leave a direct instruction or forecast running.
pub(super) fn abandoned(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    task: &mut AgentTask,
    reason: PauseReason,
) -> Result<()> {
    if chat.record.process == ChatProcess::Off
        || chat.record.direct.is_some()
        || reason == PauseReason::Restarted
    {
        queue::pause(tx, chat, reason).internal("pause instructions")?;
    }
    apply(tx, chat, task, Vec::new())
}

/// Stops the reservations because the daemon starts. What was not told for one of them is told.
pub(super) fn restarted(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    task: &mut AgentTask,
) -> Result<()> {
    queue::pause(tx, chat, PauseReason::Restarted).internal("pause instructions")?;
    if chat.record.untold.is_some() {
        apply(tx, chat, task, Vec::new())?;
    }
    Ok(())
}

/// Every end passes here: nothing stays open that would wait for the process for ever.
pub fn process_over(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    parent: Option<&str>,
    asked: bool,
    at_ms: i64,
) -> rusqlite::Result<Left> {
    crate::delegation::news::leaving(tx, parent, chat, asked, at_ms)?;
    let mut left = Left {
        turn: chat.record.turn.is_some(),
        sending: chat.record.awaiting_turn.is_some(),
        answering: false,
    };
    // Requests first, then the other items.
    let mut open = chats::open_items(tx, &chat.id)?;
    open.sort_by_key(|row| !item::is_request(&row.stored.item));
    for row in open {
        left.answering |= item::is_answering(&row.stored.item);
        item::close(tx, chat, row, ItemStatus::Stopped, false)?;
    }
    left.sending |= item::unconfirm_sending(tx, chat, at_ms, true)?;
    if chat.record.compacting.take().is_some() {
        let turn = chat.record.turn.as_ref().map(|turn| turn.id.clone());
        let (level, code) = (NoticeLevel::Error, NoticeCode::CompactFailed);
        item::notice(tx, chat, at_ms, turn, level, code, "")?;
    }
    crate::delegation::calls::end_turn(tx, chat, crate::delegation::calls::Why::NoTurn)?;
    super::asker::ended(tx, chat)?;
    chat.record.turn = None;
    chat.record.awaiting_turn = None;
    chat.record.tool_process = None;
    chat.record.work = None;
    chat.record.waits_tool = false;
    chat.record.clear_stop();
    settings::over(&mut chat.record);
    chat.record.process = ChatProcess::Off;
    Ok(left)
}

/// The end of a turn that may be told to the user.
struct TurnOver {
    turn: String,
    end: TurnEnd,
    at_ms: i64,
    /// An earlier write did not tell it.
    held_back: bool,
}

struct Applying<'a, 't> {
    tx: &'a Transaction<'t>,
    chat: &'a mut ChatRow,
    task: &'a mut AgentTask,
    failed_before: bool,
    /// The process ended although nobody told it to.
    broke_off: bool,
    /// When the process ended.
    over_ms: i64,
    /// An instruction did not run: the tool's words, and when.
    not_sent: Option<(Option<String>, i64)>,
    /// When the failure appeared.
    failed_ms: i64,
    /// The keys of the requests that opened here, each with its time.
    asked: Vec<(String, i64)>,
    ended: Option<TurnOver>,
    /// A quiet turn ended here.
    quiet_over: bool,
    /// When an instruction was held back for the files of the folder.
    held_back: Option<i64>,
    /// Added text that is not written yet, by item.
    texts: Vec<(String, Vec<(u32, String)>)>,
}

impl<'a, 't> Applying<'a, 't> {
    fn new(tx: &'a Transaction<'t>, chat: &'a mut ChatRow, task: &'a mut AgentTask) -> Self {
        let failed_before = chat.record.failure.is_some();
        let untold = chat.record.untold.take().map(|(turn, at_ms)| TurnOver {
            turn,
            end: TurnEnd::Completed,
            at_ms,
            held_back: true,
        });
        Self {
            tx,
            chat,
            task,
            failed_before,
            broke_off: false,
            over_ms: 0,
            not_sent: None,
            failed_ms: 0,
            asked: vec![],
            ended: untold,
            quiet_over: false,
            held_back: None,
            texts: vec![],
        }
    }

    fn run(
        mut self,
        changes: Vec<Change>,
        then: impl FnOnce(
            &Transaction<'_>,
            &mut ChatRow,
            &mut AgentTask,
        ) -> rusqlite::Result<Vec<Change>>,
    ) -> rusqlite::Result<()> {
        self.take_in(changes)?;
        let more = then(self.tx, self.chat, self.task)?;
        self.take_in(more)?;
        self.settle()
    }

    fn take_in(&mut self, changes: Vec<Change>) -> rusqlite::Result<()> {
        for change in changes {
            // Pieces are gathered: a text over its limit is copied whole by every append.
            if let Change::Text { key, part, text } = change {
                match self.texts.iter_mut().find(|(of, _)| *of == key) {
                    Some((_, pieces)) => pieces.push((part, text)),
                    None => self.texts.push((key, vec![(part, text)])),
                }
                continue;
            }
            self.write_texts()?;
            match change {
                Change::Quota { at_ms, signal } => {
                    super::workflow::observe(self.tx, self.chat, signal, at_ms)?
                }
                Change::ConnectExpired => super::asker::expired(&mut self.chat.record),
                Change::Entry(entry) => self.entry(entry)?,
                Change::Tool { process } => {
                    self.chat.record.bound_start_pending = false;
                    self.chat.record.started = true;
                    self.chat.record.tool_process = process;
                }
                Change::Event { at_ms, event } => self.event(at_ms, event)?,
                Change::Failed { at_ms, failure } => {
                    if self.chat.record.failure.is_none() {
                        self.fail(at_ms, failure);
                    }
                }
                Change::Over { at_ms, asked } => self.over(at_ms, asked)?,
                Change::UnwrittenAnswer { at_ms, request } => {
                    self.answer_failed(at_ms, &request, true)?;
                }
                Change::UnwrittenInterrupt { at_ms, turn } => {
                    self.interrupt_failed(at_ms, turn, true)?;
                }
                Change::NotSet { at_ms, key } => {
                    settings::not_set(&mut self.chat.record, key, at_ms);
                }
                Change::FolderChanged { at_ms } => {
                    // Nothing went wrong with it, and the question says why it waits.
                    self.not_sent = None;
                    queue::stop(&mut self.chat.record, PauseReason::Trust);
                    self.chat.record.hold_folder();
                    // With an answer already, the tool is opened again after its turn.
                    let answered = self.chat.record.folder_changed;
                    self.held_back = (!answered).then_some(at_ms);
                }
                Change::Text { .. } => {}
            }
        }
        self.write_texts()?;
        // Settle a turnless finish before choosing another instruction, including when
        // the finish itself was the adapter's immediate reply to a command.
        let record = &mut self.chat.record;
        if record.stopping.is_some()
            && record.turn.is_none()
            && record.awaiting_turn.is_none()
            && !chats::sending(self.tx, &self.chat.id)?
        {
            record.clear_stop();
            queue::pause(self.tx, self.chat, PauseReason::Interrupted)?;
        }
        let failed = !self.failed_before && self.chat.record.failure.is_some();
        if self.broke_off && self.chat.record.direct.is_some() {
            self.not_sent = Some((None, self.over_ms));
        }
        if failed || self.broke_off {
            queue::pause(self.tx, self.chat, PauseReason::Ended)?;
        }
        Ok(())
    }

    fn write_texts(&mut self) -> rusqlite::Result<()> {
        for (key, pieces) in std::mem::take(&mut self.texts) {
            item::add_text(self.tx, self.chat, &key, pieces)?;
        }
        Ok(())
    }

    fn fail(&mut self, at_ms: i64, failure: ChatFailure) {
        self.chat.record.failure = Some(failure);
        self.failed_ms = at_ms;
    }

    fn notice(
        &mut self,
        at_ms: i64,
        turn: Option<String>,
        level: NoticeLevel,
        code: NoticeCode,
        text: &str,
    ) -> rusqlite::Result<()> {
        item::notice(self.tx, self.chat, at_ms, turn, level, code, text)
    }

    fn close(&mut self, key: &str, status: ItemStatus, answered: bool) -> rusqlite::Result<()> {
        if let Some(row) = chats::item(self.tx, &self.chat.id, key)?.filter(|row| row.open) {
            item::close(self.tx, self.chat, row, status, answered)?;
        }
        Ok(())
    }

    fn open_turn(&self) -> Option<String> {
        self.chat.record.turn.as_ref().map(|turn| turn.id.clone())
    }

    fn entry(&mut self, received: Received) -> rusqlite::Result<()> {
        let at_ms = received.at_ms;
        match received.entry {
            Entry::Err if !self.chat.record.started && self.chat.record.failure.is_none() => {
                let text = item::bounded(&String::from_utf8_lossy(&received.body));
                self.fail(at_ms, ChatFailure::Start { text });
            }
            Entry::Prep => item::open_preparation(self.tx, self.chat, at_ms, &received.body)?,
            Entry::PrepEnd { code, signal } => {
                // Neither: it could not be started or its end not be read. -1 as for a
                // command-line task.
                let code = code.or(signal.map(|signal| 128 + signal)).unwrap_or(-1);
                item::end_preparation(self.tx, self.chat, at_ms, code)?;
                if code == 0 {
                    self.chat.record.prepare.clear();
                } else {
                    self.fail(at_ms, ChatFailure::Prepare { code });
                }
            }
            Entry::Lost { .. } => {
                super::workflow::clear(self.tx, self.chat)?;
                if self.chat.record.awaiting_turn.is_some() && self.chat.record.turn.is_none() {
                    self.chat.record.lost_turn = true;
                    crate::delegation::calls::end_turn(
                        self.tx,
                        self.chat,
                        crate::delegation::calls::Why::NoTurn,
                    )?;
                }
                let turn = self.open_turn();
                let code = NoticeCode::OutputLost;
                self.notice(at_ms, turn, NoticeLevel::Warning, code, "")?;
            }
            Entry::TooLong { .. } => {
                super::workflow::clear(self.tx, self.chat)?;
                let turn = self.open_turn();
                let code = NoticeCode::LineTooLong;
                self.notice(at_ms, turn, NoticeLevel::Warning, code, "")?;
            }
            Entry::Asker { .. }
            | Entry::Asked { .. }
            | Entry::AskOver { .. }
            | Entry::Told { .. } => super::asker::entry(self.tx, self.chat, received)?,
            Entry::Out
            | Entry::Err
            | Entry::Started { .. }
            | Entry::Wrote { .. }
            | Entry::WriteFailed { .. }
            | Entry::End { .. } => {}
        }
        Ok(())
    }

    fn over(&mut self, at_ms: i64, asked: bool) -> rusqlite::Result<()> {
        if self.chat.record.process == ChatProcess::Off {
            return Ok(());
        }
        let turn = self.open_turn();
        if asked
            && self.task.delegated_by.is_some()
            && crate::delegation::stop::pending(self.tx, &self.chat.id)?
            && let Some(id) = turn.clone()
        {
            // No answer is confirmed by ending the process.
            for row in chats::open_requests(self.tx, &self.chat.id)? {
                item::close(self.tx, self.chat, row, ItemStatus::Stopped, false)?;
            }
            self.turn_ended(at_ms, id, TurnEnd::Interrupted)?;
        }
        let left = process_over(
            self.tx,
            self.chat,
            self.task.delegated_by.as_deref(),
            asked,
            at_ms,
        )?;
        self.broke_off |= !asked;
        self.over_ms = at_ms;
        if asked || self.chat.record.failure.is_some() {
            return Ok(());
        }
        if !self.chat.record.started {
            self.fail(
                at_ms,
                ChatFailure::Start {
                    text: String::new(),
                },
            );
        } else if left.busy() {
            self.fail(at_ms, ChatFailure::Lost);
            let code = NoticeCode::ToolEnded;
            self.notice(at_ms, turn, NoticeLevel::Error, code, "")?;
        }
        Ok(())
    }
}
