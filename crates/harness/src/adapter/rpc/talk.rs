//! The turns of a conversation and what is in them. It writes no command.

use super::handed::Handed;
use super::items::{Call, Draw, Fill, ToolLine, ToolResult};
use super::wire::{Line, odd, said};
use super::{fail, message};
use crate::adapter::{Event, ItemUpdate, Open, Step, TurnBy, TurnEnd};
use crate::model::text::{Cleaner, clean, short_id};
use crate::model::{ChatItemBody, ItemStatus, NoticeCode, NoticeLevel};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::collections::BTreeMap;
use std::path::PathBuf;

mod recover;

/// How a text ends that the tool cut to fit a line.
const ELIDED: &str = " chars elided for RPC frame]";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Turn {
    /// `g<generation>-t<number>`
    pub id: String,
    pub quiet: bool,
    /// The user pressed interrupt.
    pub stopping: bool,
    /// The stop has reached the tool: only then are dialogs cancelled.
    pub abort_written: bool,
    /// The tool said it started the run and has not been seen to run yet.
    pub unstarted: bool,
    /// The instruction that opened it. Taken when the tool says its text.
    pub first: Option<String>,
    /// The number of its latest item.
    items: u64,
}

/// An answer or a thinking that is still streaming. Its text is not kept.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Streaming {
    /// `None` until there is something to show.
    key: Option<String>,
    cleaner: Cleaner,
    /// Not a thinking.
    answer: bool,
}

/// Why the last answer failed.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Failure {
    status: Option<u16>,
    text: String,
    /// A retry, or a notice of ours, has said it.
    told: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Talk {
    pub turn: Option<Turn>,
    /// By `short_id(toolCallId)`.
    pub calls: BTreeMap<String, Call>,
    /// The steers and the tool's own queue.
    pub handed: Handed,
    #[serde(skip)]
    generation: u32,
    #[serde(skip)]
    folder: PathBuf,
    /// The numbers of the latest turn and the latest item without one.
    turns: u64,
    items: u64,
    /// By `contentIndex`.
    texts: BTreeMap<u64, Streaming>,
    failed: Option<Failure>,
    /// The key of the open notice of the retries.
    retry: Option<String>,
    /// The key and the turn of the open compaction.
    compacting: Option<(String, Option<String>)>,
    /// The SHA-256 of the last answer that was shown whole.
    answered: Option<String>,
    /// The message that streams has shown an answer.
    showing: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Messaged {
    #[serde(deserialize_with = "odd")]
    message: Message,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Message {
    #[serde(deserialize_with = "odd")]
    role: String,
    #[serde(deserialize_with = "said")]
    content: String,
    #[serde(deserialize_with = "odd")]
    stop_reason: String,
    #[serde(deserialize_with = "odd")]
    error_message: String,
    #[serde(deserialize_with = "odd")]
    error_status: Option<u16>,
    #[serde(deserialize_with = "odd")]
    display: bool,
    #[serde(deserialize_with = "odd")]
    tool_call_id: String,
    #[serde(deserialize_with = "odd")]
    is_error: bool,
    #[serde(deserialize_with = "odd")]
    details: Option<Box<RawValue>>,
}

/// `queue_update`. Its `followUp` is never ours.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Queued {
    #[serde(deserialize_with = "odd")]
    steering: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Updated {
    #[serde(deserialize_with = "odd")]
    assistant_message_event: Piece,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Piece {
    #[serde(rename = "type", deserialize_with = "odd")]
    kind: String,
    #[serde(deserialize_with = "odd")]
    content_index: u64,
    #[serde(deserialize_with = "odd")]
    delta: String,
    #[serde(deserialize_with = "odd")]
    content: Option<String>,
}

/// `auto_retry_start`, `extension_error` and `compaction_end`.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Trouble {
    #[serde(deserialize_with = "odd")]
    error_message: Option<String>,
    #[serde(deserialize_with = "odd")]
    error: String,
    #[serde(deserialize_with = "odd")]
    aborted: bool,
}

fn elided(text: &str) -> bool {
    let count = text
        .strip_suffix(ELIDED)
        .and_then(|rest| rest.rsplit_once("\n…["));
    count.is_some_and(|(_, count)| count.parse::<u64>().is_ok())
}

fn tell(step: &mut Step, key: String, turn: Option<String>, open: bool, mut body: ChatItemBody) {
    body.bound();
    step.events.push(Event::Item(ItemUpdate {
        key,
        turn,
        open,
        body,
    }));
}

impl Talk {
    /// The generation and the folder, which are not saved: called for a new one and after every
    /// load.
    pub fn place(&mut self, open: &Open) {
        self.generation = open.generation;
        self.folder = open.folder.clone();
    }

    /// Opens a turn. One whose end never came is ended first (`Interrupted`).
    pub fn start(&mut self, step: &mut Step, by: TurnBy, quiet: bool, first: Option<String>) {
        self.end(step, TurnEnd::Interrupted);
        self.failed = None;
        self.turns += 1;
        let id = format!("g{}-t{}", self.generation, self.turns);
        step.events.push(Event::TurnStarted {
            turn: id.clone(),
            by,
            quiet,
        });
        self.turn = Some(Turn {
            id,
            quiet,
            first,
            ..Turn::default()
        });
    }

    /// Closes what the turn left open and ends it. Nothing when no turn is open.
    pub fn end(&mut self, step: &mut Step, how: TurnEnd) {
        let Some(turn) = self.turn.take() else {
            return;
        };
        self.close_texts(step, ItemStatus::Stopped);
        let calls = std::mem::take(&mut self.calls);
        let compaction = self.compacting.take().map(|(key, _)| key);
        for key in calls.into_values().map(|call| call.key).chain(compaction) {
            step.events.push(Event::Closed {
                key,
                status: ItemStatus::Stopped,
            });
        }
        self.close_retry(step);
        // One that was stopped or failed may not have arrived, which the actor is left to say.
        if how == TurnEnd::Completed
            && let Some(instruction) = turn.first
        {
            step.events.push(Event::Accepted { instruction });
        }
        // A steer that left the queue of a run that went to its end is in the conversation,
        // though the line of its message was lost.
        if matches!(how, TurnEnd::Completed | TurnEnd::Failed { .. }) && !turn.stopping {
            for instruction in self.handed.gone() {
                step.events.push(Event::Accepted { instruction });
            }
        }
        step.events.push(Event::TurnEnded {
            turn: turn.id,
            end: how,
        });
    }

    /// `Failed` when the last answer failed, else `Completed`.
    pub fn outcome(&self) -> TurnEnd {
        match &self.failed {
            Some(failed) => TurnEnd::Failed {
                reason: fail::reason(failed.status, &failed.text),
                message: failed.text.clone(),
            },
            None => TurnEnd::Completed,
        }
    }

    /// The lines both tools write in one shape: `message_*`, `auto_retry_*`, `extension_error`,
    /// `queue_update`. False for any other.
    pub fn read(&mut self, step: &mut Step, line: &Line<'_>, fill: Fill) -> bool {
        match line.kind.as_str() {
            "message_start" => self.message_started(step, line.read::<Messaged>().message),
            "message_update" => self.piece(step, line.read::<Updated>().assistant_message_event),
            "message_end" => self.message_ended(step, line.read::<Messaged>().message, fill),
            "auto_retry_start" => self.retrying(step, line.read()),
            "auto_retry_end" => self.close_retry(step),
            "queue_update" => self.handed.queue(&line.read::<Queued>().steering),
            "extension_error" => {
                let said = line.read::<Trouble>().error;
                self.notice(step, NoticeLevel::Warning, NoticeCode::Tool, &said);
            }
            _ => return false,
        }
        true
    }

    /// The tool goes on within the turn. A failed answer that no retry told of would be in no
    /// place once the next one is fine.
    pub fn went_on(&mut self, step: &mut Step) {
        let Some(failed) = self.failed.as_mut().filter(|failed| !failed.told) else {
            return;
        };
        failed.told = true;
        let text = failed.text.clone();
        self.notice(step, NoticeLevel::Warning, NoticeCode::Tool, &text);
    }

    /// `tool_execution_start`.
    pub fn begin(&mut self, step: &mut Step, line: &ToolLine, draw: Draw) {
        self.accept_first(step);
        let id = short_id(&line.tool_call_id);
        if let Some(earlier) = self.calls.remove(&id) {
            step.events.push(Event::Closed {
                key: earlier.key,
                status: ItemStatus::Stopped,
            });
        }
        let (key, turn) = self.next_key();
        let call = Call::started(step, line, &self.folder, draw, key, turn);
        self.calls.insert(id, call);
    }

    /// `tool_execution_update`.
    pub fn grow(&mut self, step: &mut Step, call: &str, text: &str) {
        if let Some(call) = self.calls.get_mut(&short_id(call)) {
            call.grow(step, text);
        }
    }

    /// `tool_execution_end`.
    pub fn done(
        &mut self,
        step: &mut Step,
        call: &str,
        result: &ToolResult,
        failed: bool,
        fill: Fill,
    ) {
        let Some(call) = self.calls.remove(&short_id(call)) else {
            return;
        };
        let stopping = self
            .turn
            .as_ref()
            .is_some_and(|turn| turn.stopping && call.turn.as_ref() == Some(&turn.id));
        let status = match (failed, stopping) {
            (false, _) => ItemStatus::Done,
            (true, true) => ItemStatus::Stopped,
            (true, false) => ItemStatus::Failed,
        };
        call.finish(step, result, status, fill);
    }

    /// `compaction_start` and `_end`.
    pub fn compaction(&mut self, step: &mut Step, line: &Line<'_>, started: bool) {
        let (key, turn) = self.compacting.take().unwrap_or_else(|| self.next_key());
        if started {
            self.compacting = Some((key.clone(), turn.clone()));
            let status = ItemStatus::Running;
            tell(step, key, turn, true, ChatItemBody::Compaction { status });
            return;
        }
        let ended: Trouble = line.read();
        let error = ended.error_message.filter(|_| !ended.aborted);
        let status = match (&error, ended.aborted) {
            (_, true) => ItemStatus::Stopped,
            (Some(_), false) => ItemStatus::Failed,
            (None, false) => ItemStatus::Done,
        };
        tell(step, key, turn, false, ChatItemBody::Compaction { status });
        if let Some(error) = error {
            self.notice(step, NoticeLevel::Warning, NoticeCode::Tool, &error);
        }
    }

    pub fn notice(&mut self, step: &mut Step, level: NoticeLevel, code: NoticeCode, text: &str) {
        let (key, turn) = self.next_key();
        let text = message(text);
        tell(
            step,
            key,
            turn,
            false,
            ChatItemBody::Notice { level, code, text },
        );
    }

    /// A closed item that belongs to no turn, also while one is open.
    pub fn aside(&mut self, step: &mut Step, body: ChatItemBody) {
        let key = self.own_key();
        tell(step, key, None, false, body);
    }

    /// Our id of a request the tool asked with `id`.
    pub fn request_id(&self, id: &str) -> String {
        format!("g{}-{}", self.generation, short_id(id))
    }

    fn turn_id(&self) -> Option<String> {
        self.turn.as_ref().map(|turn| turn.id.clone())
    }

    /// The key of a new item and its turn.
    fn next_key(&mut self) -> (String, Option<String>) {
        match &mut self.turn {
            Some(turn) => {
                turn.items += 1;
                (format!("{}/{}", turn.id, turn.items), Some(turn.id.clone()))
            }
            None => (self.own_key(), None),
        }
    }

    fn own_key(&mut self) -> String {
        self.items += 1;
        format!("g{}/{}", self.generation, self.items)
    }

    /// The tool has the instruction that opened the turn: it said its text, or it answers it and
    /// the line of the text was lost.
    fn accept_first(&mut self, step: &mut Step) {
        if let Some(instruction) = self.turn.as_mut().and_then(|turn| turn.first.take()) {
            step.events.push(Event::Accepted { instruction });
        }
    }

    fn message_started(&mut self, step: &mut Step, message: Message) {
        match message.role.as_str() {
            // The text is not compared: an extension may have changed it.
            "user" if self.turn.as_ref().is_some_and(|turn| turn.first.is_some()) => {
                self.accept_first(step);
            }
            // A steer of ours, or what somebody else said.
            "user" => {
                if let Some(instruction) = self.handed.said(&message.content) {
                    step.events.push(Event::Accepted { instruction });
                    return;
                }
                let (key, turn) = self.next_key();
                let body = ChatItemBody::User {
                    text: clean(&message.content),
                    instruction: None,
                };
                tell(step, key, turn, false, body);
            }
            "assistant" => self.accept_first(step),
            "custom" if message.display => {
                let (level, code) = (NoticeLevel::Info, NoticeCode::Tool);
                self.notice(step, level, code, &message.content);
            }
            "custom" | "system" | "developer" | "fileMention" | "toolResult" | "" => {}
            role => {
                let (key, turn) = self.next_key();
                let name = role.to_owned();
                tell(step, key, turn, false, ChatItemBody::Hidden { name });
            }
        }
    }

    fn message_ended(&mut self, step: &mut Step, message: Message, fill: Fill) {
        match message.role.as_str() {
            "assistant" => {
                if std::mem::take(&mut self.showing) {
                    self.showed(&message.content);
                }
                let how = message.stop_reason.as_str();
                let status = match how {
                    "error" | "aborted" => ItemStatus::Stopped,
                    _ => ItemStatus::Done,
                };
                self.close_texts(step, status);
                self.failed = (how == "error").then(|| Failure {
                    status: message.error_status,
                    text: fail::text(&message.error_message),
                    told: false,
                });
            }
            // Only for a call whose end line was lost.
            "toolResult" => {
                let result = ToolResult {
                    text: message.content,
                    details: message.details,
                    structured_content: None,
                };
                let id = &message.tool_call_id;
                self.done(step, id, &result, message.is_error, fill);
            }
            _ => {}
        }
    }

    /// A `text_*` or `thinking_*` of the answer that streams.
    fn piece(&mut self, step: &mut Step, piece: Piece) {
        let index = piece.content_index;
        let body: fn(String) -> ChatItemBody = match piece.kind.as_str() {
            "text_delta" | "text_end" => |text| ChatItemBody::Answer {
                text,
                questions: Vec::new(),
            },
            "thinking_delta" | "thinking_end" => |text| ChatItemBody::Thinking { text },
            _ => return,
        };
        if piece.kind.ends_with("_delta") {
            let answer = piece.kind == "text_delta";
            let streaming = self.texts.entry(index).or_default();
            streaming.answer = answer;
            let text = streaming.cleaner.push(&piece.delta);
            if text.is_empty() {
                return;
            }
            if let Some(key) = streaming.key.clone() {
                step.events.push(Event::Append { key, text });
                return;
            }
            self.accept_first(step);
            self.showing |= answer;
            let (key, turn) = self.next_key();
            self.texts.entry(index).or_default().key = Some(key.clone());
            tell(step, key, turn, true, body(text));
            return;
        }
        let shown = self
            .texts
            .remove(&index)
            .and_then(|streaming| streaming.key);
        // What was shown is more than a text that was cut to fit the line.
        let fits = |content: &String| shown.is_none() || !elided(content);
        let Some(whole) = piece.content.filter(fits) else {
            if let Some(key) = shown {
                step.events.push(Event::Closed {
                    key,
                    status: ItemStatus::Done,
                });
            }
            return;
        };
        let text = clean(&whole);
        if shown.is_none() && text.is_empty() {
            return;
        }
        self.accept_first(step);
        let (key, turn) = match shown {
            Some(key) => (key, self.turn_id()),
            None => self.next_key(),
        };
        if piece.kind == "text_end" {
            self.showing = true;
            self.showed(&text);
        }
        tell(step, key, turn, false, body(text));
    }

    fn close_texts(&mut self, step: &mut Step, status: ItemStatus) {
        for key in std::mem::take(&mut self.texts)
            .into_values()
            .filter_map(|streaming| streaming.key)
        {
            step.events.push(Event::Closed { key, status });
        }
    }

    /// One notice for all the tries of a turn, rewritten by each.
    fn retrying(&mut self, step: &mut Step, said: Trouble) {
        if let Some(failed) = &mut self.failed {
            failed.told = true;
        }
        let turn = self.turn_id();
        let key = self.retry.get_or_insert_with(|| {
            let of = turn.clone();
            let of = of.unwrap_or_else(|| format!("g{}", self.generation));
            format!("{of}/retry")
        });
        let body = ChatItemBody::Notice {
            level: NoticeLevel::Info,
            code: NoticeCode::Retrying,
            text: fail::text(&said.error_message.unwrap_or_default()),
        };
        tell(step, key.clone(), turn, true, body);
    }

    fn close_retry(&mut self, step: &mut Step) {
        if let Some(key) = self.retry.take() {
            step.events.push(Event::Closed {
                key,
                status: ItemStatus::Done,
            });
        }
    }
}
