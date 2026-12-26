//! Claude Code: JSON lines over pipes, one conversation per process.

mod command;
pub use command::can_exclude;
mod compact;
mod config;
mod delegate;
mod git;
mod guard;
mod items;
mod notices;
mod open;
pub mod past;
mod probe;
mod questions;
mod recover;
mod requests;
mod results;
mod settings;
mod tool;
pub mod trust;
mod turn;
mod wire;
mod work;

#[cfg(test)]
mod compact_tests;
#[cfg(test)]
mod fake_tests;
#[cfg(test)]
mod gap_tests;
#[cfg(test)]
mod guard_tests;
#[cfg(test)]
mod items_tests;
#[cfg(test)]
mod open_tests;
#[cfg(test)]
mod past_tests;
#[cfg(test)]
mod probe_tests;
#[cfg(test)]
mod questions_tests;
#[cfg(test)]
mod recover_tests;
#[cfg(test)]
mod replay;
#[cfg(test)]
mod requests_tests;
#[cfg(test)]
mod settings_tests;
#[cfg(test)]
mod trust_tests;
#[cfg(test)]
mod trust_text_tests;
#[cfg(test)]
mod turn_tests;
#[cfg(test)]
mod work_tests;

use config::config_folder;

use super::{
    Adapter, ChatCommand, Command, Event, Input, Open, OpenFailure, Saved, Step, Stream,
    TokenCount, WriteKind, Writes,
};
use crate::model::text::{clean, cut_end, mend_surrogates};
use crate::model::{ChatItemBody, NoticeCode, NoticeLevel, SettingKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::Duration;

const VERSION: u32 = 1;
pub const CLAUDE_MIN_VERSION: &str = "2.1.357";
/// How much of its standard error explains why the tool could not open.
const MAX_STDERR: usize = 4 * 1024;
/// For a text of the tool in an event.
const MAX_MESSAGE: usize = 4 * 1024;
pub struct Claude;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    #[default]
    Opening,
    Opened,
    Failed,
}

/// What a control message of ours was for; its answer is looked up by `request_id`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
enum Pending {
    /// The first `initialize`.
    Start,
    /// The second one.
    Check,
    Settings,
    /// Makes plan mode ask too.
    Asks,
    Model,
    Mode(String),
    /// From here on each is one line of a `Set`; see [`Pending::sets`].
    LookModel,
    SetModel {
        #[serde(default)]
        asked: Option<String>,
        #[serde(default)]
        sent: String,
    },
    ModelRead {
        #[serde(default)]
        asked: Option<String>,
        #[serde(default)]
        resolved: Option<String>,
    },
    LookEffort {
        #[serde(default)]
        value: Option<String>,
    },
    ApplyEffort {
        #[serde(default)]
        value: Option<String>,
    },
    EffortRead {
        #[serde(default)]
        value: Option<String>,
    },
    LookPermission(String),
    AsksThen(String),
    SetMode(String),
    /// `wire` is the request this stops; cleared when the tool withdraws it. `card` is the key of
    /// the card whose answer this is.
    Interrupt {
        #[serde(default)]
        turn: String,
        #[serde(default)]
        wire: Option<String>,
        #[serde(default)]
        card: Option<String>,
    },
    /// How full the context is, asked after a turn.
    /// With the number of its write, to ask again when that did not arrive.
    Context(u64),
    /// The schedules, asked after a turn. With the number of its write.
    Work(u64),
    /// `stop_task`, with the number of its write.
    EndWork(u64),
    /// `initialize` again, after lines were missing.
    Gap {
        /// The requests closed since this was written.
        #[serde(default)]
        closed: Vec<String>,
        /// A line was too long while the one before waited for its answer.
        #[serde(default)]
        again: bool,
    },
    /// The `interrupt` before closing.
    Stop,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct State {
    open: Open,
    writes: Writes,
    last_request: u64,
    pending: BTreeMap<u64, Pending>,
    phase: Phase,
    /// The end of the standard error, kept only until the tool is open.
    stderr: String,
    /// The number of the last notice.
    last_notice: u64,
    version: Option<String>,
    models: Vec<wire::Model>,
    commands: Vec<ChatCommand>,
    /// The answer to `get_settings`, kept until the tool is open.
    settings: Option<wire::Settings>,
    /// What runs beside the turn, or did until its call closes.
    tasks: Vec<work::Task>,
    /// `None` when the tool did not say.
    crons: Option<Vec<work::Cron>>,
    /// The first look at all answers was taken.
    checked: bool,
    /// The permission mode, in the tool's words.
    mode: Option<String>,
    /// The model in use, as the tool resolves it.
    model: Option<String>,
    /// The name last sent with `set_model` and what it then stood for.
    named: Option<(String, String)>,
    /// Which settings of the folder the tool had read when it opened.
    project_settings: bool,
    local_settings: bool,
    /// Of what those settings held. `None` in a state saved before it was kept.
    folder_digest: Option<String>,
    /// What the tool told of a key while a `Set` of it waited.
    held_model: Option<String>,
    held_mode: Option<String>,
    /// The keys whose waiting `Set` was started again after lines were missing.
    restarted: Vec<SettingKey>,
    /// This process was told to ask in plan mode too.
    asked_plan: bool,
    given: Vec<turn::Given>,
    turn: Option<turn::Turn>,
    /// The number of the last turn.
    last_turn: u64,
    /// The message of the model the turn is at.
    message: items::Message,
    /// The open items, in the order they were told.
    items: Vec<items::OpenItem>,
    /// The requests whose cards are open.
    asked: Vec<requests::Asked>,
    /// Said that a hook changed an input nobody saw.
    hook_told: bool,
    /// Said that the guard kept something of the folder out.
    kept_out_told: bool,
    /// The call and the key of the last plan item of this turn.
    plan_item: Option<(String, String)>,
    /// The user approved a plan in this turn and the tool has not said its mode since.
    plan_approved: bool,
    /// The last mode other than plan the tool was heard in, in the tool's words.
    before_plan: Option<String>,
    /// The keys calls have had and how often each, of the turn and of work without one.
    used: Vec<(String, u32)>,
    /// Accepted commands that have no turn yet.
    held: Vec<String>,
    /// Why a hook blocked the instruction of this turn.
    blocked: Option<String>,
    /// The `error` of the last failed answer of the model in this turn.
    api_error: Option<String>,
    /// The total of the conversation, once something was added to `Open::tokens`.
    tokens: Option<TokenCount>,
    /// Compactions sent.
    compacts: u64,
    /// Compaction items told.
    compactions: u64,
    /// The key of the open compaction item.
    compaction: Option<String>,
    /// Why the compaction of this turn failed or was stopped.
    compact_error: Option<String>,
    /// The messages a compaction of this turn kept and sends again.
    sent_again: Vec<String>,
    /// `Close` was given.
    closing: bool,
    /// The input was asked to be closed.
    asked_to_end: bool,
    /// Lines are missing, and the turn they were of has not ended since.
    gap: bool,
    /// The turn may be over and only background work running: asked again when that changes.
    unsure: bool,
    left: Option<turn::Left>,
}

/// A tool's text for a message.
fn message(text: &str) -> String {
    let mut text = clean(text);
    cut_end(&mut text, MAX_MESSAGE);
    text
}

pub(super) struct Session(State);

impl Session {
    /// Writes a control request and remembers what it was for.
    fn ask(&mut self, step: &mut Step, pending: Pending, kind: WriteKind, request: Value) {
        self.0.last_request += 1;
        let number = self.0.last_request;
        let id = format!("g{}-r{number}", self.0.open.generation);
        let line = wire::request(&id, &request);
        let kind = match kind {
            WriteKind::Protocol { .. } => WriteKind::Protocol {
                again: line.clone(),
            },
            kind => kind,
        };
        self.0.pending.insert(number, pending);
        self.0.writes.push(step, kind, line);
    }

    /// A closed notice. Nothing for an empty text.
    fn notice(&mut self, step: &mut Step, level: NoticeLevel, code: NoticeCode, text: &str) {
        let text = message(text);
        if text.is_empty() {
            return;
        }
        self.0.last_notice += 1;
        let name = format!("n{}", self.0.last_notice);
        step.events
            .push(self.in_turn(&name, ChatItemBody::Notice { level, code, text }));
    }

    /// Ours: the stored conversation, or the id made for a new one.
    fn conversation(&self) -> &str {
        let stored = self.0.open.conversation.as_ref();
        stored.map_or(&self.0.open.fresh, |conversation| &conversation.id)
    }

    fn line(&mut self, step: &mut Step, bytes: &[u8]) {
        if self.0.phase == Phase::Failed || self.0.left.is_some() {
            return;
        }
        let bytes = mend_surrogates(bytes);
        let Some(line) = wire::parse(&bytes) else {
            return;
        };
        if self.0.phase == Phase::Opening {
            // Looked at before the id: it may name the conversation that was not found.
            if line.kind.as_deref() == Some("result") {
                let result: Option<wire::TurnResult> = line.read();
                let reason = result.and_then(|result| result.startup_failure_reason);
                if reason.as_deref() == Some("resume_target_not_found") {
                    return self.fail(step, OpenFailure::Gone);
                }
            }
            if line
                .session_id
                .as_deref()
                .is_some_and(|id| id != self.conversation())
            {
                return self.fail(step, OpenFailure::OtherConversation);
            }
        } else if self.is_open() {
            // The tool says it left before the first line of the other conversation.
            if line.kind.as_deref() != Some("conversation_reset")
                && line
                    .session_id
                    .as_deref()
                    .is_some_and(|id| id != self.conversation())
            {
                return self.leave_conversation(step);
            }
            if self.sent_again(&line) {
                return;
            }
            for id in line.uuids() {
                self.entered(step, id);
            }
        }
        match (line.kind.as_deref(), line.subtype.as_deref()) {
            (Some("control_response"), _) => self.response(step, &line),
            (Some("control_request"), _) => self.control_request(step, &line),
            (Some("control_cancel_request"), _) => self.withdrawn(step, &line),
            (Some("system"), Some("commands_changed")) => self.commands_changed(step, &line),
            (Some("system"), Some("init")) if self.is_open() => self.changed(step, &line),
            (Some("system"), Some("status")) if self.is_open() => {
                if line.status.as_deref() == Some("requesting") && line.parent_tool_use_id.is_none()
                {
                    self.compaction_lost(step, line.uuids());
                    self.working(step, line.uuids());
                }
                self.compact_status(step, &line);
                self.changed(step, &line);
            }
            (Some("system"), Some("compact_boundary")) if self.is_open() => {
                self.compact_boundary(step, &line);
            }
            // Also while opening: what runs is told with `Opened`.
            (Some("system"), Some("background_tasks_changed")) => self.listed(step, &line),
            (Some("system"), Some("task_started")) => self.linked(step, &line),
            (Some("system"), Some("task_notification")) => {
                self.task_over(step, &line);
                self.ask_if_unsure(step);
            }
            (Some("command_lifecycle"), _) if self.is_open() => self.lifecycle(step, &line),
            (Some("stream_event"), _) if self.is_open() => self.streamed(step, &line),
            (Some("assistant"), _) if self.is_open() => self.assistant(step, &line),
            (Some("user"), _) if self.is_open() => self.results(step, &line),
            (Some("result"), _) if self.is_open() => self.result(step, &line),
            (
                Some("system"),
                Some("api_retry" | "model_fallback" | "informational" | "notification"),
            ) if self.is_open() => self.told(step, &line),
            _ => {}
        }
    }

    fn response(&mut self, step: &mut Step, line: &wire::Line<'_>) {
        let answer: Option<wire::ControlResponse> = line.read();
        let Some(answer) = answer.and_then(|answer| answer.response) else {
            return;
        };
        let ours = format!("g{}-r", self.0.open.generation);
        let number = answer
            .request_id
            .as_deref()
            .and_then(|id| id.strip_prefix(&ours)?.parse().ok());
        let reply = match answer.subtype.as_deref() {
            Some("success") => Ok(answer.response.as_deref().map(|body| body.get())),
            Some("error") => Err(answer.error.unwrap_or_default()),
            _ => return,
        };
        let pending = number.and_then(|number: u64| self.0.pending.remove(&number));
        match pending {
            Some(Pending::Context(_)) => self.context(step, reply),
            Some(Pending::Work(_)) => self.schedules_answered(reply),
            Some(Pending::EndWork(_)) => {
                if let Err(error) = reply {
                    self.notice(step, NoticeLevel::Warning, NoticeCode::Tool, &error);
                }
            }
            Some(Pending::Interrupt { turn, wire, card }) => {
                self.interrupted(step, turn, wire, card, reply);
                self.ask_if_unsure(step);
            }
            Some(Pending::Stop) => {
                if reply.is_ok() {
                    self.stop_taken(None);
                }
                self.ask_if_unsure(step);
            }
            Some(Pending::Gap { closed, .. }) => {
                let listed = answer.pending_permission_requests.as_deref();
                self.gap_answered(step, &closed, listed, reply);
            }
            Some(pending) if pending.sets().is_some() => self.setting(step, pending, reply),
            Some(pending) => self.opening(step, pending, reply),
            None => {}
        }
    }

    /// Only the first outcome of the opening counts.
    fn fail(&mut self, step: &mut Step, failure: OpenFailure) {
        if self.0.phase == Phase::Opening {
            self.0.phase = Phase::Failed;
            self.0.stderr = String::new();
            self.0.settings = None;
            self.0.pending.clear();
            step.events.push(Event::OpenFailed(failure));
        }
    }

    fn command(&mut self, step: &mut Step, command: Command) {
        if !self.is_open() {
            return;
        }
        // After `Close` nothing new goes to the tool; of what is open only refusals go out.
        let new = matches!(
            command,
            Command::Instruct { .. }
                | Command::Steer { .. }
                | Command::Set { .. }
                | Command::Compact
        );
        if self.0.left.is_some() || (self.0.closing && new) {
            return self.turned_away(step, command);
        }
        match command {
            // A value that applies by itself is already set.
            Command::Instruct {
                id,
                content,
                images,
                ..
            } => self.instruct(step, id, content, &images, "later"),
            // A turn that has just ended gets it as the next one, so `turn` is not looked at.
            Command::Steer { id, content, .. } => self.instruct(step, id, content, &[], "next"),
            Command::Set { key, value } => self.set(step, key, value),
            Command::Answer { request, answer } => self.answer(step, &request, &answer),
            Command::Interrupt { turn } => self.stop(step, turn),
            Command::Compact => self.compact(step),
            Command::Tell { .. } => {}
            Command::EndWork { work } => self.end_work(step, &work),
        }
    }

    fn is_open(&self) -> bool {
        self.0.phase == Phase::Opened
    }

    /// The rest of a `Set` whose line did not arrive is dropped with it.
    fn not_written(&mut self, step: &mut Step, id: u64) {
        let before = step.events.len();
        self.0.writes.not_written(id, step);
        (self.0.pending).retain(|_, p| {
            !matches!(p, Pending::Context(write) | Pending::Work(write) | Pending::EndWork(write)
                if *write == id)
        });
        self.stop_lost(&step.events[before..]);
        self.answer_lost(step);
        let mut refused = None;
        for event in &step.events[before..] {
            match event {
                Event::SettingRefused { key, .. } => refused = Some(*key),
                Event::Returned { instruction } => self.forget(instruction),
                Event::CompactFailed { .. } => self.forget_write(id),
                _ => {}
            }
        }
        if let Some(key) = refused {
            self.0
                .pending
                .retain(|_, pending| pending.sets() != Some(key));
            self.end_of_set(step, key);
        }
    }

    fn complaint(&mut self, bytes: &[u8]) {
        let stderr = &mut self.0.stderr;
        stderr.push_str(&String::from_utf8_lossy(bytes));
        stderr.push('\n');
        let over = stderr.len().saturating_sub(MAX_STDERR);
        stderr.drain(..stderr.ceil_char_boundary(over));
    }
}

impl Adapter for Session {
    fn step(&mut self, input: Input<'_>) -> Step {
        let mut step = Step::default();
        // What runs is told when a line changed it.
        let line = matches!(
            input,
            Input::Line {
                stream: Stream::Out,
                ..
            }
        );
        let before = (line && self.is_open()).then(|| self.work());
        match input {
            Input::Started => self.start(&mut step),
            Input::Line {
                stream: Stream::Out,
                bytes,
            } => self.line(&mut step, bytes),
            Input::Line {
                stream: Stream::Err,
                bytes,
            } => {
                if self.0.phase == Phase::Opening {
                    self.complaint(bytes);
                }
            }
            Input::Wrote(id) => self.wrote(&mut step, id),
            Input::NotWritten(id) => self.not_written(&mut step, id),
            Input::Do(command) => self.command(&mut step, command),
            Input::Close => self.close(&mut step),
            Input::Ended { .. } => {
                self.0.left = self.0.left.map(|_| turn::Left::Stopped);
                let message = message(self.0.stderr.trim_end());
                self.fail(&mut step, OpenFailure::Tool { message });
            }
            Input::Wake => self.waited(&mut step),
            Input::Lost => self.ask_what_is_so(&mut step, false),
            // The dropped line may have been the end of a turn.
            Input::TooLong {
                stream: Stream::Out,
            } => self.ask_what_is_so(&mut step, true),
            Input::TooLong {
                stream: Stream::Err,
            } => {}
        }
        self.end_input(&mut step);
        self.forget_tasks();
        if let Some(before) = before {
            let now = self.work();
            if now != before {
                step.events.push(Event::Work(now));
            }
        }
        step
    }

    fn wake(&self) -> Option<Duration> {
        self.leaving()
    }

    fn save(&self) -> Saved {
        // Strings, numbers and maps with string or number keys always serialize.
        let state = serde_json::to_string(&self.0).unwrap_or_default();
        Saved {
            version: VERSION,
            state,
        }
    }
}
