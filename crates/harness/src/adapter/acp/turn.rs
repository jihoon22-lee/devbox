//! A turn: the instruction that goes out, what comes in while it runs and how it ends.

use super::items::Held;
use super::part::{NotTaken, Retry};
use super::wire::{self, Content, ErrorReply, Update};
use super::{MAX_MESSAGE, Session, message};
use crate::adapter::{
    ChatCommand, Event, FailReason, ItemUpdate, Step, TokenCount, TurnBy, TurnEnd, WriteKind,
};
use crate::model::text::{Cleaner, clean, cut_end, short_id};
use crate::model::{ChatItemBody, ItemStatus, NoticeCode, NoticeLevel};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

/// Said of a turn whose instruction is told not to have arrived, after the tool took it.
const NOT_SENT: &str = "지시를 도구에 보내지 못했습니다.";
/// The longest command name that is offered.
const MAX_COMMAND: usize = 256;

/// An instruction whose reply has not come. Its text is not kept.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Sent {
    pub request: u64,
    pub write: u64,
    pub instruction: String,
    pub accepted: bool,
    /// Given into a turn that was going on.
    pub steer: bool,
    /// Its turn was closed over missing lines.
    pub orphan: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Voice {
    #[default]
    Answer,
    Thinking,
}

/// The one text that is arriving.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Text {
    voice: Voice,
    message: Option<String>,
    cleaner: Cleaner,
    /// `None` while nothing is left of it, so there is no item.
    key: Option<String>,
    /// An error told as an answer: it is kept here instead of shown.
    trouble: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Turns {
    /// `Close` was given.
    pub closing: bool,
    pub sent: Vec<Sent>,
    /// The key of the open turn.
    pub turn: Option<String>,
    last_turn: u64,
    /// Numbers the items of the open turn.
    pub last_item: u64,
    text: Option<Text>,
    /// The key of the open compaction.
    pub compaction: Option<String>,
    /// The notice of another try is open.
    pub retrying: bool,
    /// The tool calls that are not over. A command may be of an earlier turn.
    pub calls: Vec<Held>,
}

impl Session {
    pub(super) fn wrote(&mut self, step: &mut Step, id: u64) {
        let kind = self.state.writes.wrote(id);
        let mut sent = self.state.turns.sent.iter();
        let waits = sent.any(|sent| sent.write == id && !sent.orphan);
        match kind {
            Some(WriteKind::Instruction(_)) if waits => {
                self.yield_turn(step);
                self.begin(step);
            }
            Some(WriteKind::Answer(_)) => self.answer_wrote(step, id),
            Some(WriteKind::Compact) if self.compacting() => {
                self.yield_turn(step);
                self.begin_compaction(step);
            }
            _ => {}
        }
    }

    /// What did not arrive is given back. What the tool has shown to have taken cannot be: its
    /// turn fails.
    pub(super) fn not_written(&mut self, step: &mut Step, id: u64) {
        if self.steer_lost(step, id) || self.change_lost(step, id) || self.compact_lost(step, id) {
            return;
        }
        self.stop_lost(id);
        self.child_cancel_lost(step, id);
        let sent = &self.state.turns.sent;
        let at = sent.iter().position(|sent| sent.write == id);
        let answered = self.answer_lost(id);
        self.state.writes.not_written(id, step);
        if !answered {
            step.events
                .retain(|event| !matches!(event, Event::AnswerFailed { .. }));
        }
        // Its reply, if one comes all the same, is to a request nobody knows.
        let lost = at.map(|at| self.state.turns.sent.remove(at));
        // A turn of the tool waits for none of ours.
        let waited = !self.waiting() && !self.tool_turn();
        if lost.as_ref().is_some_and(|sent| !sent.accepted) {
            // The turn waited for this one only.
            if waited && self.state.turns.turn.is_some() {
                let earlier = self.state.control.earlier.clone();
                self.end_turn(step, earlier.unwrap_or_else(not_sent));
            }
            return;
        }
        step.events
            .retain(|event| !matches!(event, Event::Returned { .. }));
        if lost.is_some() && waited {
            self.end_turn(step, not_sent());
        }
    }

    /// Opens a turn unless one is open.
    pub(super) fn begin(&mut self, step: &mut Step) {
        self.begin_as(step, TurnBy::User, false);
    }

    /// An instruction of the turns that are not closed waits for its reply.
    pub(super) fn waiting(&self) -> bool {
        self.state.turns.sent.iter().any(|sent| !sent.orphan)
    }

    pub(super) fn begin_as(&mut self, step: &mut Step, by: TurnBy, quiet: bool) {
        if self.state.turns.turn.is_some() {
            return;
        }
        self.state.turns.last_turn += 1;
        let generation = self.state.open.generation;
        let turn = format!("g{generation}-t{}", self.state.turns.last_turn);
        self.state.turns.turn = Some(turn.clone());
        self.state.turns.last_item = 0;
        self.begun(by);
        step.events.push(Event::TurnStarted { turn, by, quiet });
    }

    /// Content of a turn has come. `false`: it belongs to none and is left out.
    pub(super) fn content(&mut self, step: &mut Step) -> bool {
        // What comes while the tool's turn is open is of that turn.
        if self.tool_turn() {
            self.unsigned();
            return true;
        }
        if self.compacting() {
            self.begin_compaction(step);
            return true;
        }
        let mut sent = self.state.turns.sent.iter();
        let Some(at) = sent.position(|sent| !sent.orphan) else {
            return self.unasked(step);
        };
        self.begin(step);
        // Only the oldest: what comes says nothing of one given into the running turn.
        if let Some(first) = self.state.turns.sent.get_mut(at)
            && !first.accepted
        {
            first.accepted = true;
            let steer = first.steer;
            step.events.push(Event::Accepted {
                instruction: first.instruction.clone(),
            });
            if steer {
                self.taken();
            }
        }
        true
    }

    pub(super) fn next_key(&mut self) -> (String, Option<String>) {
        self.state.turns.last_item += 1;
        let turn = self.state.turns.turn.clone();
        let number = self.state.turns.last_item;
        let key = format!("{}/{number}", turn.as_deref().unwrap_or_default());
        (key, turn)
    }

    pub(super) fn item(&mut self, step: &mut Step, open: bool, body: ChatItemBody) -> String {
        let (key, turn) = self.next_key();
        step.events.push(Event::Item(ItemUpdate {
            key: key.clone(),
            turn,
            open,
            body,
        }));
        key
    }

    pub(super) fn warn(&mut self, step: &mut Step, text: &str) {
        let body = ChatItemBody::Notice {
            level: NoticeLevel::Warning,
            code: NoticeCode::Tool,
            text: message(text),
        };
        self.item(step, false, body);
    }

    pub(super) fn close_text(&mut self, step: &mut Step) {
        let Some(text) = self.state.turns.text.take() else {
            return;
        };
        if let Some(trouble) = text.trouble {
            // More came after it, so it was not the end.
            self.warn(step, &trouble);
        } else if let Some(key) = text.key {
            step.events.push(Event::Closed {
                key,
                status: ItemStatus::Done,
            });
        }
    }

    /// What is not content closes a shown text, but does not show that a kept error was not the
    /// end.
    pub(super) fn close_shown_text(&mut self, step: &mut Step) {
        let text = self.state.turns.text.as_ref();
        if text.is_some_and(|text| text.trouble.is_none()) {
            self.close_text(step);
        }
    }

    /// Content beside texts leaves an open text open, but not a kept error.
    pub(super) fn past_trouble(&mut self, step: &mut Step) {
        let text = self.state.turns.text.as_ref();
        if text.is_some_and(|text| text.trouble.is_some()) {
            self.close_text(step);
        }
    }

    pub(super) fn update(&mut self, step: &mut Step, update: Update) {
        match update {
            // Handled on the live connection only. A history import has no child sessions.
            Update::Subagent(_) | Update::SessionMessage(_) => {}
            Update::Chunk {
                voice,
                message,
                content,
            } => self.chunk(step, voice, message.as_deref(), content),
            Update::Call(call) => self.call(step, *call),
            Update::Plan(steps, intact) => self.plan(step, &steps, intact),
            Update::Compaction { status, error } => {
                if self.content(step) {
                    self.past_trouble(step);
                    self.compaction(step, status.as_deref(), error.as_deref());
                }
            }
            Update::Info { meta } => self.info(step, meta.as_deref()),
            // A compaction turn's says the size from before once more.
            Update::Usage { .. } if self.compacting() && !self.tool_turn() => {}
            Update::Usage { used, size, meta } => {
                self.sign(meta.as_deref());
                let used = Some(used);
                step.events.push(Event::Context { used, size });
            }
            Update::Options(options) => self.options_changed(step, options),
            Update::Mode(mode) => self.mode_changed(step, mode),
            Update::Commands(commands) => {
                self.state.compact = Some(commands.iter().any(|c| c.name == "compact"));
                let shown = self.part.offered(&commands).into_iter();
                let shown = shown
                    .filter(|command| {
                        command.name.len() <= MAX_COMMAND && clean(&command.name) == command.name
                    })
                    .map(|command| ChatCommand {
                        name: command.name.clone(),
                        description: message(&command.description),
                    });
                step.events.push(Event::Commands(shown.collect()));
            }
        }
    }

    fn chunk(&mut self, step: &mut Step, voice: Voice, id: Option<&str>, content: Content) {
        if !self.content(step) {
            return;
        }
        let id = id.map(short_id);
        let same = |text: &Text| text.voice == voice && text.message == id;
        let other = !self.state.turns.text.as_ref().is_some_and(same);
        // A blank piece says nothing: it does not show that a kept error was not the end.
        let kept = self.state.turns.text.as_ref();
        if other && kept.is_some_and(|text| text.trouble.is_some()) && blank(&content) {
            return;
        }
        if other {
            self.close_text(step);
        }
        let piece = match content {
            Content::Text(piece) => piece,
            Content::Other(name) => {
                self.close_text(step);
                self.item(step, false, hidden(name));
                return;
            }
        };
        let mut text = self.state.turns.text.take().unwrap_or_else(|| Text {
            voice,
            message: id,
            ..Text::default()
        });
        let mut piece = text.cleaner.push(&piece);
        if let Some(trouble) = &mut text.trouble {
            trouble.push_str(&piece);
            // Read for its reason and shown as a message, so no longer than one.
            cut_end(trouble, MAX_MESSAGE);
        } else if let Some(key) = &text.key {
            if !piece.is_empty() {
                let key = key.clone();
                step.events.push(Event::Append { key, text: piece });
            }
        } else {
            piece = piece.trim_start_matches('\n').to_owned();
            if !piece.is_empty() {
                // Only seen when the first piece has the whole mark, as in every recording. Split
                // over pieces it is shown as an answer, and the turn ends well.
                if voice == Voice::Answer && self.part.trouble(&piece).is_some() {
                    cut_end(&mut piece, MAX_MESSAGE);
                    text.trouble = Some(piece);
                } else {
                    let body = match voice {
                        Voice::Answer => ChatItemBody::Answer {
                            text: piece,
                            questions: Vec::new(),
                        },
                        Voice::Thinking => ChatItemBody::Thinking { text: piece },
                    };
                    text.key = Some(self.item(step, true, body));
                }
            }
        }
        self.state.turns.text = Some(text);
    }

    fn info(&mut self, step: &mut Step, meta: Option<&RawValue>) {
        match self.part.retry(meta) {
            Retry::Same => {}
            Retry::Over => {
                if self.state.turns.retrying {
                    self.end_retry(step);
                }
            }
            Retry::Again(said) => {
                if !self.content(step) {
                    return;
                }
                self.past_trouble(step);
                self.state.turns.retrying = true;
                let turn = self.state.turns.turn.clone();
                step.events.push(Event::Item(ItemUpdate {
                    key: format!("{}/retry", turn.as_deref().unwrap_or_default()),
                    turn,
                    open: true,
                    body: ChatItemBody::Notice {
                        level: NoticeLevel::Info,
                        code: NoticeCode::Retrying,
                        text: message(&said),
                    },
                }));
            }
        }
    }

    fn end_retry(&mut self, step: &mut Step) {
        self.state.turns.retrying = false;
        let turn = self.state.turns.turn.as_deref().unwrap_or_default();
        step.events.push(Event::Closed {
            key: format!("{turn}/retry"),
            status: ItemStatus::Done,
        });
    }

    /// The reply to an instruction. `false` when `request` is not one.
    pub(super) fn answered(
        &mut self,
        step: &mut Step,
        request: u64,
        reply: &Result<Box<RawValue>, ErrorReply>,
    ) -> bool {
        let sent = &self.state.turns.sent;
        let Some(at) = sent.iter().position(|sent| sent.request == request) else {
            return false;
        };
        if sent[at].orphan {
            self.late(step, at, reply);
            return true;
        }
        self.yield_turn(step);
        self.begin(step);
        let Sent {
            instruction,
            accepted,
            steer,
            ..
        } = self.state.turns.sent.remove(at);
        // The instruction is not of this turn, whose end it then does not name.
        let mut untaken = false;
        let end = self.reply_end(step, reply);
        match reply {
            Ok(_) if !accepted => {
                step.events.push(Event::Accepted { instruction });
                if steer {
                    self.taken();
                }
            }
            Err(error) if !accepted => {
                let not_taken = self.part.not_taken(error);
                untaken = not_taken.is_some();
                step.events.push(match not_taken {
                    None => Event::Accepted { instruction },
                    Some(NotTaken::Refused) => Event::Refused {
                        instruction,
                        message: message(&error.message),
                    },
                    Some(NotTaken::Returned) => Event::Returned { instruction },
                });
            }
            _ => {}
        }
        if let Err(error) = reply
            && self.part.dead(error)
        {
            self.end_process(step, end);
        } else if !self.waiting() {
            // The turn goes on while another of its instructions waits.
            let earlier = self.state.control.earlier.clone();
            let end = earlier.filter(|_| untaken).unwrap_or(end);
            let closing = self.state.turns.closing;
            let end = if closing { TurnEnd::Interrupted } else { end };
            self.end_turn(step, end);
        } else if !untaken {
            self.ended_earlier(step, end);
        }
        true
    }

    /// How the reply to an instruction says the turn ended, with what it counted.
    pub(super) fn reply_end(
        &mut self,
        step: &mut Step,
        reply: &Result<Box<RawValue>, ErrorReply>,
    ) -> TurnEnd {
        match reply {
            Ok(result) => {
                let reply = wire::PromptReply::read(result);
                if let Some(usage) = reply.usage {
                    self.count(step, &usage);
                }
                stopped(reply.stop_reason.as_deref())
            }
            Err(error) => TurnEnd::Failed {
                reason: self.part.reason(error),
                message: message(&error.message),
            },
        }
    }

    /// The total of the conversation, with what this reply counted.
    pub(super) fn count(&mut self, step: &mut Step, usage: &wire::Usage) {
        let input = usage
            .input
            .saturating_add(usage.cache_read)
            .saturating_add(usage.cache_write);
        let output = match usage.total {
            Some(total) => total.saturating_sub(input),
            None => usage.output.saturating_add(usage.thought),
        };
        let before = self.state.open.tokens.unwrap_or_default();
        let now = TokenCount {
            input: before.input.saturating_add(input),
            output: before.output.saturating_add(output),
            cache_read: before.cache_read.saturating_add(usage.cache_read),
            cache_write: before.cache_write.saturating_add(usage.cache_write),
        };
        self.state.open.tokens = Some(now);
        step.events.push(Event::Tokens(now));
    }

    /// Closes what the turn left open, then ends it.
    pub(super) fn end_turn(&mut self, step: &mut Step, mut end: TurnEnd) {
        // A refusal ends the turn, and nothing else that the tool does.
        let cancelled = end == TurnEnd::Interrupted || self.stopping();
        // Whatever the tool calls the end of a turn the user refused.
        if cancelled || self.turn_refused() {
            end = TurnEnd::Interrupted;
        }
        // An error told as the last answer is how this turn ended.
        if end == TurnEnd::Completed
            && let Some(text) = self.state.turns.text.take_if(|text| text.trouble.is_some())
        {
            let said = text.trouble.unwrap_or_default();
            end = TurnEnd::Failed {
                reason: self.part.trouble(&said).unwrap_or(FailReason::Other),
                message: message(&said),
            };
        }
        let unread = !self.state.quiet.lost && self.unread(&end);
        self.close_text(step);
        self.tell_earlier(step, &end);
        // Also when the turn is answered: a reply may be among the missing lines.
        self.leave_steering();
        if let Some(key) = self.state.turns.compaction.take() {
            let status = match end {
                TurnEnd::Completed => ItemStatus::Done,
                TurnEnd::Interrupted => ItemStatus::Stopped,
                _ => ItemStatus::Failed,
            };
            step.events.push(Event::Closed { key, status });
            if status == ItemStatus::Done {
                step.events.push(Event::Context {
                    used: None,
                    size: None,
                });
            }
        }
        if self.state.turns.retrying {
            self.end_retry(step);
        }
        self.end_calls(step, cancelled);
        self.end_requests(step);
        if unread {
            self.tell_unread(step);
        }
        self.end_control();
        // A `/compact` of ours that waits is not of a turn of the tool.
        if !self.tool_turn() {
            self.end_compaction();
        }
        if let Some(turn) = self.state.turns.turn.take() {
            step.events.push(Event::TurnEnded { turn, end });
        }
    }
}

/// The end of a turn whose instruction did not arrive after all.
pub(super) fn not_sent() -> TurnEnd {
    TurnEnd::Failed {
        reason: FailReason::Other,
        message: NOT_SENT.into(),
    }
}

/// Nothing is left of it after cleaning.
fn blank(content: &Content) -> bool {
    matches!(content, Content::Text(piece) if clean(piece).trim_start_matches('\n').is_empty())
}

fn hidden(name: String) -> ChatItemBody {
    let mut body = ChatItemBody::Hidden { name };
    body.bound();
    body
}

pub(super) fn stopped(reason: Option<&str>) -> TurnEnd {
    let text = match reason {
        Some("end_turn") => return TurnEnd::Completed,
        Some("cancelled") => return TurnEnd::Interrupted,
        Some("max_tokens") => "답변이 길이 한도에서 끊겼습니다.".into(),
        Some("refusal") => "모델이 답변을 거절했습니다.".into(),
        Some("max_turn_requests") => "모델을 부를 수 있는 횟수를 다 썼습니다.".into(),
        Some(other) => format!("도구가 턴을 {}(으)로 끝냈습니다.", message(other)),
        None => wire::UNREADABLE.into(),
    };
    TurnEnd::Failed {
        reason: FailReason::Other,
        message: text,
    }
}
