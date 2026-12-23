//! `codex app-server`: JSON lines over pipes, one thread per conversation.

mod config;
mod items;
mod open;
mod requests;
mod trust;
mod turn;
mod wire;

#[cfg(test)]
mod open_tests;
#[cfg(test)]
mod replay;
#[cfg(test)]
mod requests_tests;
#[cfg(test)]
mod trust_tests;
#[cfg(test)]
mod turn_tests;

use super::{
    Adapter, ChatFeatures, Command, Event, FolderSettings, Input, Open, OpenFailure, Place,
    ProcessStep, Saved, Step, Stream, Support, SupportItem, Tool, TrustFiles, WriteKind, Writes,
};
use crate::model::text::{Cleaner, clean, cut_end};
use crate::model::{Applies, PermissionChoice, SettingKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::PathBuf;
use std::time::Duration;
use wire::Envelope;

const VERSION: u32 = 1;
pub const CODEX_MIN_VERSION: &str = "0.180.0";
/// How much of its standard error explains why the tool could not open.
const MAX_STDERR: usize = 4 * 1024;
/// For a message of the tool in an event.
const MAX_MESSAGE: usize = 4 * 1024;
/// Each `Yes` was seen in a recorded trace of `CODEX_MIN_VERSION`.
const SUPPORT: [(SupportItem, Support); 11] = {
    use Support::{Unknown, Yes};
    use SupportItem::*;
    [
        (Approval, Yes),
        (Question, Yes),
        (Interrupt, Yes),
        (Steer, Yes),
        (Resume, Yes),
        (History, Yes),
        (Commands, Yes),
        (Context, Yes),
        (Compact, Yes),
        (Work, Yes),
        (Delegation, Unknown),
    ]
};

/// The version inside `userAgent`, which reads `<client name>/<version> (…)`.
pub fn codex_version(user_agent: &str) -> Option<String> {
    let (_, rest) = user_agent.split_once('/')?;
    let version = rest.split_whitespace().next()?;
    version
        .starts_with(|c: char| c.is_ascii_digit())
        .then(|| version.to_owned())
}

pub struct Codex;

impl Tool for Codex {
    fn support(&self) -> &'static [(SupportItem, Support)] {
        &SUPPORT
    }

    fn features(&self) -> ChatFeatures {
        ChatFeatures {
            steer: true,
            compact: true,
            slash_text: false,
            work: true,
        }
    }

    fn arguments(&self, _open: &Open) -> Vec<String> {
        vec!["app-server".into()]
    }

    fn trust_files(&self, place: &Place<'_>) -> io::Result<TrustFiles> {
        trust::files(place)
    }

    fn permissions(
        &self,
        _trust: FolderSettings,
        _shown: &[PathBuf],
        _command: &str,
    ) -> Vec<PermissionChoice> {
        open::CHOICES
            .iter()
            .map(|choice| PermissionChoice {
                value: choice.value.into(),
                label: choice.label.into(),
                note: choice.note.into(),
            })
            .collect()
    }

    fn applies(&self, _key: SettingKey, _value: Option<&str>) -> Applies {
        Applies::WithInstruction
    }

    fn resume_proven(&self) -> Option<&'static str> {
        None
    }

    fn open(&self, open: Open) -> Box<dyn Adapter> {
        Box::new(Session(State::new(open)))
    }

    fn load(&self, saved: &Saved) -> Option<Box<dyn Adapter>> {
        if saved.version != VERSION {
            return None;
        }
        let state = serde_json::from_str(&saved.state).ok()?;
        Some(Box::new(Session(state)))
    }
}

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
    Account,
    Models,
    Config,
    Skills,
    Thread,
    Turn {
        #[serde(default)]
        instruction: String,
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        effort: Option<String>,
    },
    Steer {
        #[serde(default)]
        instruction: String,
    },
}

/// An item that may still get text.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct OpenItem {
    turn: String,
    /// A command may outlive its turn.
    command: bool,
    cleaner: Cleaner,
    /// The part of the reasoning summary that was last added to.
    summary: Option<u64>,
    /// What a file item changes, as a request about it shows it.
    changes: Option<requests::Changes>,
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
    #[serde(default)]
    closing: bool,
    /// The end of the standard error, kept only until the tool is open.
    #[serde(default)]
    stderr: String,
    #[serde(default)]
    version: Option<String>,
    /// The three replies `thread/start` waits for.
    #[serde(default)]
    signed_in: bool,
    #[serde(default)]
    models: Option<Vec<wire::Model>>,
    #[serde(default)]
    config: Option<config::Settings>,
    /// The rights the thread was asked for.
    #[serde(default)]
    rights: Option<config::Rights>,
    #[serde(default)]
    thread: Option<String>,
    /// What holds for the next turn.
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    effort: Option<String>,
    #[serde(default)]
    turn: Option<String>,
    /// The turn id as Codex wrote it, when `turn` is a short form of it.
    #[serde(default)]
    long_turn: Option<String>,
    #[serde(default)]
    ended: Option<String>,
    /// Instructions written as a turn whose turn has not started.
    #[serde(default)]
    awaiting: BTreeSet<String>,
    /// Instructions handed to Codex whose `userMessage` has not come. Only the open ones, since
    /// the state is saved again and again and a generation can last for days.
    #[serde(default)]
    unechoed: BTreeSet<String>,
    #[serde(default)]
    items: BTreeMap<String, OpenItem>,
    #[serde(default)]
    requests: BTreeMap<String, requests::Asked>,
    /// Hashes of the warnings already shown.
    #[serde(default)]
    warned: BTreeSet<String>,
    /// Name and path of the skills that are on.
    #[serde(default)]
    skills: BTreeMap<String, String>,
}

impl State {
    fn new(open: Open) -> Self {
        Self {
            open,
            writes: Writes::default(),
            last_request: 0,
            pending: BTreeMap::new(),
            phase: Phase::Opening,
            closing: false,
            stderr: String::new(),
            version: None,
            signed_in: false,
            models: None,
            config: None,
            rights: None,
            thread: None,
            model: None,
            effort: None,
            turn: None,
            long_turn: None,
            ended: None,
            awaiting: BTreeSet::new(),
            unechoed: BTreeSet::new(),
            items: BTreeMap::new(),
            requests: BTreeMap::new(),
            warned: BTreeSet::new(),
            skills: BTreeMap::new(),
        }
    }
}

/// A tool's text for a message.
fn message(text: &str) -> String {
    let mut text = clean(text);
    cut_end(&mut text, MAX_MESSAGE);
    text
}

pub(super) struct Session(State);

impl Session {
    fn request(&mut self, step: &mut Step, pending: Pending, method: &str, params: Value) {
        self.0.last_request += 1;
        let id = self.0.last_request;
        let line = wire::request(id, method, &params);
        let kind = match &pending {
            Pending::Turn { instruction, .. } | Pending::Steer { instruction } => {
                WriteKind::Instruction(instruction.clone())
            }
            _ => WriteKind::Protocol {
                again: line.clone(),
            },
        };
        self.0.pending.insert(id, pending);
        self.0.writes.push(step, kind, line);
    }

    /// A line of the protocol that gets no reply.
    fn tell(&mut self, step: &mut Step, line: String) {
        let again = line.clone();
        self.0
            .writes
            .push(step, WriteKind::Protocol { again }, line);
    }

    fn line(&mut self, step: &mut Step, bytes: &[u8]) {
        if self.0.phase == Phase::Failed {
            return;
        }
        let Some(line) = Envelope::parse(bytes) else {
            return;
        };
        match (line.method, line.id) {
            (Some(method), Some(id)) => {
                self.server_request(step, &id, &method, line.params.as_deref());
            }
            (Some(method), None) => {
                if let Some(params) = line.params {
                    self.notification(step, &method, &params);
                }
            }
            (None, Some(id)) => {
                let pending = wire::read(&id).and_then(|id| self.0.pending.remove(&id));
                if let Some(pending) = pending {
                    let reply = match (line.error, line.result) {
                        (Some(error), _) => Err(error.message),
                        (None, Some(result)) => Ok(result),
                        // A turn or steer is settled by its `userMessage` instead.
                        (None, None)
                            if matches!(pending, Pending::Turn { .. } | Pending::Steer { .. }) =>
                        {
                            return;
                        }
                        (None, None) => Err(open::UNREADABLE.to_owned()),
                    };
                    self.reply(step, pending, reply);
                }
            }
            (None, None) => {}
        }
    }

    fn reply(
        &mut self,
        step: &mut Step,
        pending: Pending,
        reply: Result<Box<serde_json::value::RawValue>, String>,
    ) {
        match pending {
            Pending::Turn {
                instruction,
                model,
                effort,
            } => match reply {
                Ok(_) => {
                    self.0.model = model.or(self.0.model.take());
                    self.0.effort = effort.or(self.0.effort.take());
                }
                Err(error) => self.refused(step, instruction, &error),
            },
            Pending::Steer { instruction } => {
                if let Err(error) = reply {
                    self.refused(step, instruction, &error);
                }
            }
            Pending::Skills => {
                if let Ok(result) = reply {
                    self.skills(step, &result);
                }
            }
            opening => match reply {
                Ok(result) => self.opening(step, opening, &result),
                Err(error) => self.fail(
                    step,
                    OpenFailure::Tool {
                        message: message(&error),
                    },
                ),
            },
        }
    }

    fn refused(&mut self, step: &mut Step, instruction: String, error: &str) {
        self.0.awaiting.remove(&instruction);
        self.0.unechoed.remove(&instruction);
        step.events.push(Event::Refused {
            instruction,
            message: message(error),
        });
    }

    /// Only the first outcome of the opening counts.
    fn fail(&mut self, step: &mut Step, failure: OpenFailure) {
        if self.0.phase == Phase::Opening {
            self.0.phase = Phase::Failed;
            self.0.stderr = String::new();
            step.events.push(Event::OpenFailed(failure));
        }
    }

    fn command(&mut self, step: &mut Step, command: Command) {
        match command {
            Command::Instruct {
                id,
                content,
                settings,
            } => self.instruct(step, id, &content, &settings),
            Command::Steer { id, turn, content } => self.steer(step, id, &turn, &content),
            Command::Answer { request, answer } => self.answer(step, request, &answer),
            // Task 5.6, second part.
            Command::Interrupt { .. }
            | Command::Set { .. }
            | Command::Compact
            | Command::EndWork { .. } => {}
        }
    }

    fn complaint(&mut self, bytes: &[u8]) {
        let stderr = &mut self.0.stderr;
        stderr.push_str(&String::from_utf8_lossy(bytes));
        stderr.push('\n');
        let over = stderr.len().saturating_sub(MAX_STDERR);
        stderr.drain(..stderr.ceil_char_boundary(over));
    }

    fn not_written(&mut self, step: &mut Step, id: u64) {
        let before = step.events.len();
        self.0.writes.not_written(id, step);
        let failed: Vec<String> = step.events[before..]
            .iter()
            .filter_map(|event| match event {
                Event::AnswerFailed { request } => Some(request.clone()),
                _ => None,
            })
            .collect();
        for event in &step.events[before..] {
            if let Event::Returned { instruction } = event {
                self.0.awaiting.remove(instruction);
                self.0.unechoed.remove(instruction);
                self.0.pending.retain(|_, pending| {
                    !matches!(pending, Pending::Turn { instruction: id, .. }
                        | Pending::Steer { instruction: id } if id == instruction)
                });
            }
        }
        for request in failed {
            self.answer_failed(step, &request);
        }
    }
}

impl Adapter for Session {
    fn step(&mut self, input: Input<'_>) -> Step {
        let mut step = Step::default();
        match input {
            Input::Started => {
                // Such a path does not serialize, and an empty state would be saved.
                let paths = std::iter::once(&self.0.open.folder).chain(&self.0.open.shown);
                if paths.into_iter().all(|path| path.to_str().is_some()) {
                    self.initialize(&mut step);
                } else {
                    self.0.open.folder = PathBuf::new();
                    self.0.open.shown = Vec::new();
                    let message = "폴더 경로를 읽을 수 없습니다.".into();
                    self.fail(&mut step, OpenFailure::Tool { message });
                }
            }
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
            Input::Wrote(id) => {
                self.0.writes.wrote(id);
            }
            Input::NotWritten(id) => self.not_written(&mut step, id),
            Input::Do(command) => self.command(&mut step, command),
            Input::Close => {
                self.0.closing = true;
                step.process = Some(ProcessStep::CloseInput);
            }
            Input::Ended { .. } => {
                let message = message(self.0.stderr.trim_end());
                self.fail(&mut step, OpenFailure::Tool { message });
            }
            // Task 5.6 reads back what was lost.
            Input::TooLong { .. } | Input::Lost | Input::Wake => {}
        }
        step
    }

    fn wake(&self) -> Option<Duration> {
        None
    }

    fn save(&self) -> Saved {
        // Strings, numbers and maps with string or number keys always serialize, and a path that
        // is not UTF-8 is refused at `Started`.
        let state = serde_json::to_string(&self.0).unwrap_or_default();
        Saved {
            version: VERSION,
            state,
        }
    }
}
