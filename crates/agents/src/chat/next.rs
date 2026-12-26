//! `next_step`, the only place that decides that a waiting instruction goes out.

use super::model::*;

/// What the decision rests on.
pub(crate) struct Snapshot<'a> {
    pub process: ChatProcess,
    /// The task failed, the tool is being ended, or an ending of the task holds it.
    pub held: bool,
    pub turn: bool,
    pub requests: usize,
    /// An instruction is being sent, an accepted one waits for its turn, or the tool compacts.
    pub sending: bool,
    pub paused: Option<PauseReason>,
    /// The delivery of an instruction is not confirmed.
    pub unknown: bool,
    pub queue: &'a [QueuedInstruction],
    pub direct: Option<&'a str>,
    pub setting: Option<PendingSetting>,
}

/// A chosen setting that the running tool does not have yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingSetting {
    /// Has to be changed on its own.
    ByItself,
    /// Asked, waiting for the tool.
    Asked,
    /// Needs the tool to be opened again.
    Reopen,
    /// Refused or put off.
    Held,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Next<'a> {
    Wait,
    Open,
    Set,
    Reopen,
    Send(&'a str),
}

/// The first row of the table that applies.
pub(crate) fn next_step<'a>(s: &Snapshot<'a>) -> Next<'a> {
    let starting = matches!(s.process, ChatProcess::Starting | ChatProcess::Unknown);
    if starting || s.held || s.turn || s.requests > 0 || s.sending {
        return Next::Wait;
    }
    if s.process == ChatProcess::Off && s.setting == Some(PendingSetting::Reopen) {
        return Next::Open;
    }
    if s.process == ChatProcess::On {
        match s.setting {
            Some(PendingSetting::Held | PendingSetting::Asked) => return Next::Wait,
            Some(PendingSetting::Reopen) => return Next::Reopen,
            Some(PendingSetting::ByItself) => return Next::Set,
            None => {}
        }
    }
    // What the user typed goes out also while the reservations are stopped.
    let reserved = || {
        let free = s.paused.is_none() && !s.unknown;
        let mut queued = s.queue.iter().filter(|_| free);
        queued
            .find(|row| row.state == InstructionState::Queued)
            .map(|row| row.id.as_str())
    };
    match s.direct.or_else(reserved) {
        None => Next::Wait,
        Some(_) if s.process == ChatProcess::Off => Next::Open,
        Some(id) => Next::Send(id),
    }
}
