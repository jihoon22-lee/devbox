//! The task's state and its notice, settled once at the end of an `apply`.

use super::{Applying, chats, item, queue, settings};
use crate::chat::{
    model::*,
    next::PendingSetting,
    state::{ChatFacts, task_state},
    trust::tell_question,
};
use crate::{
    limits::attention_message,
    model::{AgentTask, Attention},
    state::AgentState,
};
use devbox_harness::{
    adapter::{FailReason, TurnEnd},
    model::{ChatAsk, ChatItemBody, ChatRequest, PermissionAction},
};

struct Note {
    kind: &'static str,
    message: String,
    at_ms: i64,
    request: Option<u64>,
}

impl Note {
    fn new(kind: &'static str, message: impl Into<String>, at_ms: i64) -> Self {
        Self {
            kind,
            message: message.into(),
            at_ms,
            request: None,
        }
    }
}

/// A new alert of the task, told after the write.
fn tell(task: &mut AgentTask, note: Note) {
    task.activity_seq = task.activity_seq.wrapping_add(1);
    task.attention = Some(Attention {
        kind: note.kind.into(),
        message: attention_message(&note.message),
        at_ms: note.at_ms,
        seq: Some(task.activity_seq),
        previous_idle: None,
        request: note.request,
    });
}

/// An alert that no record of the host gives rise to.
pub(in crate::chat) fn alert(task: &mut AgentTask, kind: &'static str, message: &str, at_ms: i64) {
    tell(task, Note::new(kind, message, at_ms));
}

impl Applying<'_, '_> {
    pub(super) fn settle(&mut self) -> rusqlite::Result<()> {
        let requests = chats::open_requests(self.tx, &self.chat.id)?;
        let asking: Vec<_> = requests
            .iter()
            .filter(|row| item::is_asking(&row.stored.item))
            .collect();
        let goes_on = self.goes_on()?;
        let record = &self.chat.record;
        // A turn that ran meanwhile took the question's alert away, or there was none yet, and
        // nobody else brings it back: it is not tried again while it is asked.
        let stopped = record.paused == Some(PauseReason::Trust) && !record.folder_changed;
        let waits = record.child_trust || settings::asks_trust(record) || stopped;
        let ended = self.ended.as_ref();
        let question = ended
            .filter(|over| !over.held_back && waits)
            .map(|over| over.at_ms)
            .or(self.held_back);
        let sending = goes_on
            || record.awaiting_turn.is_some()
            || chats::unfinished(self.tx, &self.chat.id)?
                .iter()
                .any(|row| row.state == InstructionState::Sending);
        let (state, reason) = task_state(
            (self.task.state, self.task.reason.as_deref()),
            &ChatFacts {
                process: record.process,
                turn: record.turn.as_ref(),
                open_requests: asking.len(),
                sending,
                failure: record.failure.as_ref(),
            },
        );
        let asked = self.asked.iter().rev().find_map(|(key, at_ms)| {
            let row = asking.iter().find(|row| row.key == *key)?;
            let ChatItemBody::Request(request) = &row.stored.item else {
                return None;
            };
            Some(Note {
                request: Some(row.position),
                ..Note::new("input", asks(request), *at_ms)
            })
        });
        let failed = match &record.failure {
            Some(failure) if !self.failed_before => {
                let message = match failure {
                    ChatFailure::Lost => "답변 중에 도구가 종료되었습니다",
                    _ => "대화를 시작하지 못했습니다",
                };
                Some(Note::new("failed", message, self.failed_ms))
            }
            _ => None,
        };
        let note = match failed.or(asked) {
            Some(note) => Some(note),
            None => {
                let turn = self.turn_note(state)?;
                match self.not_sent_note(state) {
                    // A failed turn says more; the end of an answered one does not.
                    Some(note) if turn.as_ref().is_none_or(|turn| turn.kind != "failed") => {
                        Some(note)
                    }
                    _ => turn,
                }
            }
        };
        let before = std::mem::replace(&mut self.task.state, state);
        self.task.reason = reason;
        let ended = self.ended.take().filter(|_| goes_on && note.is_none());
        let untold = ended.filter(|over| matches!(over.end, TurnEnd::Completed | TurnEnd::Quiet));
        self.chat.record.untold = untold.map(|over| (over.turn, over.at_ms));
        // A tool that was opened again and does nothing leaves the notice it was opened with.
        let opened = (before, state) == (AgentState::Preparing, AgentState::Idle);
        let changed = state != before && !opened;
        if let Some(note) = note {
            tell(self.task, note);
        } else if changed && !self.kept_over_a_quiet_turn() {
            // An old notice must not stay beside another state.
            self.task.attention = None;
        } else if let Some(alert) = &mut self.task.attention
            && let Some(position) = alert.request
            && !asking.iter().any(|row| row.position == position)
            && let Some(row) = asking.last()
            && let ChatItemBody::Request(request) = &row.stored.item
        {
            // Its request is answered and another still waits: the same alert, not a new one.
            alert.message = attention_message(&asks(request));
            alert.request = Some(row.position);
        }
        if let Some(at_ms) = question
            && state == AgentState::Idle
        {
            tell_question(self.chat, self.task, at_ms);
        }
        Ok(())
    }

    /// An instruction goes out once a changed setting has reached the tool. Until then the end of
    /// a turn is not told, and the task is not idle.
    fn goes_on(&self) -> rusqlite::Result<bool> {
        let record = &self.chat.record;
        let untold = self.ended.as_ref().is_some_and(|over| over.held_back);
        if record.process == ChatProcess::Starting {
            return Ok(untold);
        }
        let on_its_way = match settings::setting(record) {
            Some(PendingSetting::Held) => false,
            Some(_) => true,
            // The tool has it, and the instruction goes with one of the next writes.
            None => untold,
        };
        Ok(on_its_way && queue::follows(self.tx, self.chat, self.task)?)
    }

    /// An instruction did not run and nothing goes on by itself. Not when the user stopped.
    fn not_sent_note(&self, state: AgentState) -> Option<Note> {
        let (reason, at_ms) = self.not_sent.as_ref()?;
        // Only the turn stopped now: `paused` stays long after what is typed next.
        let stopped = matches!(&self.ended, Some(over) if over.end == TurnEnd::Interrupted);
        if state != AgentState::Idle || stopped {
            return None;
        }
        let message = if self.chat.record.process == ChatProcess::Off {
            "도구가 종료되어 지시를 보내지 못했습니다".to_owned()
        } else {
            let why = reason.as_deref().unwrap_or_default();
            sentence("지시를 보내지 못했습니다", why)
        };
        Some(Note::new("failed", message, *at_ms))
    }

    fn runs_quietly(&self) -> bool {
        self.chat
            .record
            .turn
            .as_ref()
            .is_some_and(|turn| turn.quiet)
    }

    /// The alert of a turn stays while a quiet turn runs and after it. One that asks does not.
    fn kept_over_a_quiet_turn(&self) -> bool {
        (self.quiet_over || self.runs_quietly())
            && self
                .task
                .attention
                .as_ref()
                .is_some_and(|alert| alert.kind != "input")
    }

    fn turn_note(&self, state: AgentState) -> rusqlite::Result<Option<Note>> {
        let Some(over) = &self.ended else {
            return Ok(None);
        };
        Ok(match &over.end {
            // A quiet turn that already runs does not hide how the one before it ended.
            TurnEnd::Completed
                if state == AgentState::Idle
                    || (state == AgentState::Running && self.runs_quietly()) =>
            {
                let answer = chats::last_answer_in(
                    self.tx,
                    &self.chat.id,
                    &over.turn,
                    Some(self.chat.generation),
                )?;
                let line = answer.as_deref().and_then(first_line);
                line.map(|message| Note::new("idle", message, over.at_ms))
            }
            TurnEnd::Failed { reason, message } => {
                let why = match reason {
                    FailReason::ContextFull => "대화가 너무 길어졌습니다",
                    FailReason::UsageLimit => "사용 한도에 도달했습니다",
                    FailReason::SignIn => "로그인이 필요합니다",
                    FailReason::Network => "네트워크에 연결하지 못했습니다",
                    FailReason::Server => "서비스에 문제가 있습니다",
                    FailReason::Other => message,
                };
                let message = sentence("답변을 끝내지 못했습니다", why);
                Some(Note::new("failed", message, over.at_ms))
            }
            TurnEnd::Completed | TurnEnd::Quiet | TurnEnd::Interrupted => None,
        })
    }
}

/// `head: target`, or the head alone.
fn sentence(head: &str, target: &str) -> String {
    if target.trim().is_empty() {
        head.to_owned()
    } else {
        format!("{head}: {target}")
    }
}

fn first_line(text: &str) -> Option<&str> {
    text.lines().map(str::trim).find(|line| !line.is_empty())
}

/// What a request asks for, in one line.
fn asks(request: &ChatRequest) -> String {
    match &request.ask {
        ChatAsk::Question { text, .. } => text.clone(),
        ChatAsk::Permission {
            action,
            subject,
            files,
            ..
        } => {
            let subject = || first_line(subject).unwrap_or_default().to_owned();
            let (what, target) = match action {
                PermissionAction::Command => ("명령 실행을", subject()),
                PermissionAction::Files => {
                    let target = match files.as_slice() {
                        [] => subject(),
                        [file] => file.path.clone(),
                        [first, rest @ ..] => format!("{} 외 {}개", first.path, rest.len()),
                    };
                    ("파일 변경을", target)
                }
                PermissionAction::Access => ("권한을", subject()),
                PermissionAction::Tool => ("도구 사용을", subject()),
            };
            sentence(&format!("{what} 승인해 주세요"), &target)
        }
    }
}
