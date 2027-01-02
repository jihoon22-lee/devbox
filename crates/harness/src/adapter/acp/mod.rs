//! The Agent Client Protocol: JSON-RPC lines over pipes, one process per conversation. What a
//! tool does differently is its [`Part`].

mod card;
mod compact;
mod control;
mod form;
mod items;
mod json;
mod open;
mod options;
mod part;
mod past;
mod probe;
mod quiet;
mod requests;
mod retold;
mod settings;
mod subagents;
mod turn;
mod wire;
mod work;

#[cfg(test)]
mod compact_tests;
#[cfg(test)]
mod control_tests;
#[cfg(test)]
mod delegation_tests;
#[cfg(test)]
mod fake_tests;
#[cfg(test)]
mod form_tests;
#[cfg(test)]
mod items_tests;
#[cfg(test)]
mod open_tests;
#[cfg(test)]
mod past_tests;
#[cfg(test)]
mod plain;
#[cfg(test)]
mod probe_tests;
#[cfg(test)]
mod quiet_tests;
#[cfg(test)]
mod replay;
#[cfg(test)]
mod requests_tests;
#[cfg(test)]
mod settings_tests;
#[cfg(test)]
mod subagent_tests;
#[cfg(test)]
mod traces_tests;
#[cfg(test)]
mod turn_tests;
#[cfg(test)]
mod work_tests;

pub(in crate::adapter) use open::recall;
pub(in crate::adapter) use part::{
    Asked, Call, Change, Child, Holds, News, NotTaken, Part, Remark, Reopening, Retry, Steering,
    StepState,
};
pub(in crate::adapter) use past::{Lists, Reading};
pub(in crate::adapter) use probe::{Probing, listed_model};
pub(in crate::adapter) use wire::{
    AvailableCommand, ErrorReply, Initialized, SIGN_IN, SessionReply,
};

use super::{
    Adapter, ChatFeatures, Command, Event, Input, ItemUpdate, Open, OpenFailure, ProcessStep,
    Saved, Step, Stream, WriteKind, Writes,
};
use crate::model::text::{clean, cut_end, mend_surrogates};
use crate::model::{ChatItemBody, NoticeCode, NoticeLevel, SettingKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::value::RawValue;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::time::Duration;
use wire::Message;

const VERSION: u32 = 1;
/// How much of its standard error explains why the tool could not open.
const MAX_STDERR: usize = 4 * 1024;
/// For a text of the tool in an event.
const MAX_MESSAGE: usize = 4 * 1024;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    #[default]
    Opening,
    Opened,
    Failed,
}

/// A request of ours that has no reply yet.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Pending {
    Initialize,
    List,
    Resume,
    Load,
    New,
    Set {
        #[serde(default = "model_key")]
        key: SettingKey,
        #[serde(default)]
        value: String,
    },
    /// A value set in the open conversation. What it was for is in `settings::Kept`.
    Change,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
    open: Open,
    #[serde(default)]
    writes: Writes,
    #[serde(default)]
    last_request: u64,
    #[serde(default)]
    pending: BTreeMap<u64, Pending>,
    #[serde(default)]
    phase: Phase,
    /// The end of the standard error, kept only until the tool is open.
    #[serde(default)]
    stderr: String,
    #[serde(default)]
    version: Option<String>,
    /// What `initialize` said of the tool.
    #[serde(default)]
    steers: bool,
    #[serde(default)]
    works: bool,
    #[serde(default)]
    images: bool,
    /// The whole list of conversations did not have the one to resume.
    #[serde(default)]
    unlisted: bool,
    #[serde(default)]
    cursors: Vec<String>,
    /// The conversation to resume was not there and, never used, is made anew.
    #[serde(default)]
    replaced: bool,
    /// The id of the conversation that is being opened.
    #[serde(default)]
    conversation: String,
    #[serde(default)]
    kept: settings::Kept,
    /// The last negotiated features sent to the daemon.
    #[serde(default)]
    features: Option<ChatFeatures>,
    /// Numbers the items that belong to no turn.
    #[serde(default)]
    last_item: u64,
    #[serde(default)]
    turns: turn::Turns,
    #[serde(default)]
    requests: requests::Requests,
    #[serde(default)]
    control: control::Control,
    #[serde(default)]
    compaction: compact::Compaction,
    #[serde(default)]
    quiet: quiet::Quiet,
    #[serde(default)]
    work: work::Work,
    /// Whether the last list of commands had `compact`. `None`: no list came.
    #[serde(default)]
    compact: Option<bool>,
}

/// For a saved `Set` without its key.
fn model_key() -> SettingKey {
    SettingKey::Model
}

/// A tool's text for a message.
fn message(text: &str) -> String {
    let mut text = clean(text).trim_matches('\n').to_owned();
    cut_end(&mut text, MAX_MESSAGE);
    text
}

pub(in crate::adapter) struct Session {
    part: &'static dyn Part,
    state: State,
    /// Overrides relative path display for the current child event only.
    child_folder: Option<std::path::PathBuf>,
}

impl Session {
    pub fn new(part: &'static dyn Part, open: Open) -> Self {
        let state = State {
            open,
            writes: Writes::default(),
            last_request: 0,
            pending: BTreeMap::new(),
            phase: Phase::Opening,
            stderr: String::new(),
            version: None,
            steers: false,
            works: false,
            images: false,
            unlisted: false,
            cursors: Vec::new(),
            replaced: false,
            conversation: String::new(),
            kept: settings::Kept::default(),
            features: None,
            last_item: 0,
            turns: turn::Turns::default(),
            requests: requests::Requests::default(),
            control: control::Control::default(),
            compaction: compact::Compaction::default(),
            quiet: quiet::Quiet::default(),
            work: work::Work::default(),
            compact: None,
        };
        Self {
            part,
            state,
            child_folder: None,
        }
    }

    /// `None` for another version or a state that cannot be read.
    pub fn load(part: &'static dyn Part, saved: &Saved) -> Option<Self> {
        if saved.version != VERSION {
            return None;
        }
        let state = serde_json::from_str(&saved.state).ok()?;
        Some(Self {
            part,
            state,
            child_folder: None,
        })
    }

    fn request(&mut self, step: &mut Step, pending: Pending, method: &str, params: Value) {
        self.state.last_request += 1;
        let id = self.state.last_request;
        self.state.pending.insert(id, pending);
        self.tell(step, wire::request(id, method, &params));
    }

    /// A line of the protocol, written once more if it does not arrive.
    fn tell(&mut self, step: &mut Step, line: String) {
        let again = line.clone();
        self.state
            .writes
            .push(step, WriteKind::Protocol { again }, line);
    }

    fn line(&mut self, step: &mut Step, bytes: &[u8]) {
        if self.state.phase == Phase::Failed {
            return;
        }
        let line = mend_surrogates(bytes);
        let mended = matches!(line, Cow::Owned(_));
        let Some(message) = wire::parse(&line) else {
            if bytes.contains(&b'{') {
                self.missed(step);
            } else if bytes.iter().any(|byte| !byte.is_ascii_whitespace()) {
                self.distrust();
            }
            return;
        };
        match message {
            // Its own id is lost, so no answer would reach it.
            Message::Request { id, .. } if mended && id.get().contains("\\ufffd") => {
                self.missed(step);
            }
            // The tool's ids are its own and may equal ours.
            Message::Request {
                id,
                method,
                params,
                long,
            } => {
                self.number_used(step, &id);
                let session = wire::session_of(params.as_deref());
                let asks = method == wire::PERMISSION || method == wire::ELICITATION;
                if asks
                    && !long
                    && let Some(session) = session.as_deref()
                    // Replayed history cannot contain a request. An announced child's
                    // request is live, even while the parent load or resume is pending.
                    && (self.state.phase == Phase::Opened && session == self.state.conversation
                        || self.state.work.child(session).is_some())
                {
                    let child = (session != self.state.conversation).then_some(session);
                    self.child_folder = child.and_then(|id| self.state.work.child_folder(id));
                    self.user_request(step, &id, &method, params.as_deref(), mended, child);
                    self.child_folder = None;
                } else {
                    self.refuse(step, &id, &method);
                }
            }
            Message::Cancel { id } => self.withdrawn(step, &id),
            Message::Reply { id, result } => self.reply(step, id, result),
            Message::Update {
                session: Some(session),
                update,
            } => {
                self.session_update(step, session, update);
            }
            Message::Notification { method, params } => {
                self.child_news(step, &method, &params);
            }
            // Of another conversation, or a line nothing is done about.
            Message::Update { .. } | Message::Other => {}
        }
    }

    fn reply(&mut self, step: &mut Step, id: u64, result: Result<Box<RawValue>, ErrorReply>) {
        if !self.answered(step, id, &result)
            && !self.steered(step, id, &result)
            && !self.compacted(step, id, &result)
            && !self.reopened(step, id, &result)
            && !self.work_answered(step, id, &result)
            && let Some(pending) = self.state.pending.remove(&id)
        {
            match pending {
                Pending::Change => self.changed(step, result),
                pending => self.opening(step, pending, result),
            }
        }
    }

    fn refuse(&mut self, step: &mut Step, id: &RawValue, method: &str) {
        self.tell(step, wire::not_supported(id));
        self.notice(step, NoticeCode::UnknownRequest, message(method));
    }

    /// An item of its own that belongs to no turn.
    fn notice(&mut self, step: &mut Step, code: NoticeCode, text: String) {
        self.notice_at(step, NoticeLevel::Info, code, text);
    }

    fn notice_at(&mut self, step: &mut Step, level: NoticeLevel, code: NoticeCode, text: String) {
        self.state.last_item += 1;
        let key = format!("g{}-x{}", self.state.open.generation, self.state.last_item);
        step.events.push(Event::Item(ItemUpdate {
            key,
            turn: None,
            open: false,
            body: ChatItemBody::Notice { level, code, text },
        }));
    }

    /// Only the first outcome of the opening counts.
    fn fail(&mut self, step: &mut Step, failure: OpenFailure) {
        if self.state.phase == Phase::Opening {
            self.closed_subagents(step);
            self.state.phase = Phase::Failed;
            self.state.stderr = String::new();
            step.events.push(Event::OpenFailed(failure));
        }
    }

    fn complaint(&mut self, bytes: &[u8]) {
        let stderr = &mut self.state.stderr;
        stderr.push_str(&String::from_utf8_lossy(bytes));
        stderr.push('\n');
        let over = stderr.len().saturating_sub(MAX_STDERR);
        stderr.drain(..stderr.ceil_char_boundary(over));
    }

    /// Tells what the open tool can do when that is no longer what was last told.
    fn tell_features(&mut self, step: &mut Step) {
        if self.state.phase != Phase::Opened {
            return;
        }
        let known = self.part.features();
        let now = ChatFeatures {
            // A second prompt is turned down while the tool waits for an answer.
            // Nor does anything go into a compaction.
            steer: self.state.steers
                && !(self.part.steering() == Steering::Prompt
                    && (self.asking() || self.tool_turn()))
                && !(self.compacting() && self.state.turns.turn.is_some()),
            compact: known.compact && self.state.compact.unwrap_or(true),
            work: self.state.works || !self.state.work.sessions.is_empty(),
            images: self.state.images,
            ..known
        };
        if self.state.features != Some(now) {
            self.state.features = Some(now);
            step.events.push(Event::Features(now));
        }
    }
}

impl Adapter for Session {
    fn step(&mut self, input: Input<'_>) -> Step {
        let mut step = Step::default();
        if self.ended_itself() {
            self.after_end(&mut step, &input);
            return step;
        }
        match input {
            Input::Started => self.initialize(&mut step),
            Input::Line {
                stream: Stream::Out,
                bytes,
            } => self.line(&mut step, bytes),
            Input::Line {
                stream: Stream::Err,
                bytes,
            } => {
                if self.state.phase == Phase::Opening {
                    self.complaint(bytes);
                }
            }
            Input::Wrote(id) => self.wrote(&mut step, id),
            Input::NotWritten(id) => self.not_written(&mut step, id),
            Input::Do(Command::Instruct {
                id,
                content,
                images,
                ..
            }) => {
                self.instruct(&mut step, id, &content, &images);
            }
            Input::Do(Command::Answer { request, answer }) => {
                self.answer(&mut step, request, &answer);
            }
            Input::Do(Command::Steer { id, turn, content }) => {
                self.steer(&mut step, id, &turn, &content);
            }
            Input::Do(Command::Interrupt { turn }) => self.interrupt(&mut step, turn),
            Input::Do(Command::Set { key, value }) => self.set(&mut step, key, value),
            Input::Do(Command::Compact) => self.compact(&mut step),
            Input::Do(Command::Tell { .. }) => {}
            Input::Do(Command::EndWork { work }) => self.end_work(&mut step, work),
            Input::Close => {
                self.state.turns.closing = true;
                step.process = Some(ProcessStep::CloseInput);
            }
            Input::Ended { .. } => {
                let message = message(&self.state.stderr);
                self.state.quiet.over = true;
                self.fail(&mut step, OpenFailure::Tool { message });
            }
            Input::Lost
            | Input::TooLong {
                stream: Stream::Out,
            } => self.missed(&mut step),
            Input::TooLong { .. } => {}
            Input::Wake => self.woke(&mut step),
        }
        let accepted = |event: &Event| matches!(event, Event::Accepted { .. });
        self.state.compaction.accepted |= step.events.iter().any(accepted);
        self.tell_features(&mut step);
        step
    }

    fn wake(&self) -> Option<Duration> {
        self.wake_after()
    }

    fn save(&self) -> Saved {
        // Strings, numbers and maps with number keys always serialize: the paths were found to
        // be text before anything was done.
        let state = serde_json::to_string(&self.state).unwrap_or_default();
        Saved {
            version: VERSION,
            state,
        }
    }
}
