//! `codex app-server`: JSON lines over pipes, one thread per conversation.

mod config;
mod incoming;
mod items;
mod open;
mod past;
mod probe;
mod recover;
mod requests;
mod settings;
mod trust;
mod turn;
mod wire;
mod work;

#[cfg(test)]
mod open_tests;
#[cfg(test)]
mod past_tests;
#[cfg(test)]
mod probe_tests;
#[cfg(test)]
mod recover_tests;
#[cfg(test)]
mod replay;
#[cfg(test)]
mod requests_tests;
#[cfg(test)]
mod trust_tests;
#[cfg(test)]
mod turn_tests;

use super::{
    Adapter, ChatFeatures, Command, Conversation, Event, FolderSettings, IgnoredOption, ImageForm,
    Importing, Input, Open, OpenFailure, PastAsk, PastReader, Place, Probe, ProcessStep, Saved,
    Step, Stream, Support, SupportItem, Tool, TrustFiles, WriteKind, Writes, same_id, same_talk,
};
use crate::delegate::{DelegateWay, ServerParent};
use crate::model::text::{Cleaner, clean, cut_end};
use crate::model::{Applies, PermissionChoice, SettingKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::{io, path::PathBuf, time::Duration};

const VERSION: u32 = 1;
pub const CODEX_MIN_VERSION: &str = "0.180.0";
/// How much of its standard error explains why the tool could not open.
const MAX_STDERR: usize = 4 * 1024;
/// For a message of the tool in an event.
const MAX_MESSAGE: usize = 4 * 1024;
// Verified with Codex 0.180.0 through the daemon, host and agent-tools.
const DELEGATION_VERIFIED: bool = true;
// Lowest version seen to resume a conversation after the tool ended.
const RESUME_PROVEN: Option<&str> = Some("0.180.0");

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
        (Delegation, if DELEGATION_VERIFIED { Yes } else { Unknown }),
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
    fn delegates(&self) -> DelegateWay {
        if DELEGATION_VERIFIED {
            DelegateWay::Server {
                parent: ServerParent::Tool,
                again: false,
            }
        } else {
            DelegateWay::No
        }
    }

    fn support(&self) -> &'static [(SupportItem, Support)] {
        &SUPPORT
    }

    fn probe(&self, client: &str) -> (Vec<String>, Box<dyn Probe>) {
        let probing = probe::Probing::new(client);
        (vec!["app-server".into()], Box::new(probing))
    }

    fn importing(&self) -> Importing {
        Importing::List { alone: false }
    }

    fn read_past(&self, ask: PastAsk) -> Option<(Vec<String>, Box<dyn PastReader>)> {
        let reading = past::Reading::new(ask);
        Some((vec!["app-server".into()], Box::new(reading)))
    }

    fn action_words(&self) -> &'static [&'static str] {
        &[
            "agents",
            "exec",
            "e",
            "review",
            "login",
            "logout",
            "mcp",
            "plugin",
            "app-server",
            "remote-control",
            "completion",
            "update",
            "doctor",
            "sandbox",
            "debug",
            "resume",
            "queue",
            "archive",
            "delete",
            "migrate-rollouts",
            "migrate-nfs-db",
            "unarchive",
            "fork",
            "apply",
            "exec-server",
            "features",
            "help",
        ]
    }

    fn ignored(&self, words: &[String]) -> Vec<IgnoredOption> {
        probe::ignored(words)
    }

    fn features(&self) -> ChatFeatures {
        ChatFeatures {
            stops_subagents: false,
            steer: true,
            compact: true,
            slash_text: false,
            work: true,
            images: true,
        }
    }

    fn images(&self) -> ImageForm {
        ImageForm::Path
    }

    fn arguments(&self, _open: &Open) -> Vec<String> {
        vec!["app-server".into()]
    }

    fn cli_id(&self, conversation: &Conversation) -> Option<String> {
        same_id(conversation)
    }

    fn cli_permission(&self, permission: &str) -> Option<Vec<String>> {
        let choice = open::CHOICES
            .iter()
            .find(|choice| choice.value == permission)?;
        Some(vec![
            "-a".into(),
            choice.approval.into(),
            "-s".into(),
            choice.mode.into(),
        ])
    }

    fn from_cli(&self, session: &str, stored: &Conversation) -> Option<Conversation> {
        same_talk(session, stored)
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
        RESUME_PROVEN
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
        #[serde(default)]
        rights: Option<config::Rights>,
        /// Codex may hold otherwise, so the reply sets nothing.
        #[serde(default)]
        disowned: bool,
    },
    Steer {
        #[serde(default)]
        instruction: String,
    },
    Interrupt {
        #[serde(default)]
        turn: String,
    },
    Compact,
    Terminals(work::Listing),
    Terminate {
        #[serde(default)]
        item: Option<String>,
        #[serde(default)]
        work: work::Background,
    },
    History {
        #[serde(default)]
        page: u8,
        /// The second and last try of a page that did not fit.
        #[serde(default)]
        small: bool,
        #[serde(default)]
        cursor: Option<String>,
    },
    /// The last turn of a reopened thread.
    Newest,
    Read,
    LastTurn(recover::Gap),
    Items(recover::Reading),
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
    /// The terminal of a command, by which the list of work names it.
    process: Option<String>,
    /// Set while a command that outlived its turn runs on.
    background: Option<work::Background>,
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
    /// The rights that hold; `None` when Codex says others than were ever asked for.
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
    /// A turn was already guessed to be the answer of what waits.
    #[serde(default)]
    guessed: bool,
    /// What was known at the first gap whose recovery has not run to its end.
    #[serde(default)]
    gap: Option<recover::Gap>,
    /// The page that was taken to be an over-long line. Its reply shows that it was not.
    #[serde(default)]
    blamed: Option<u64>,
    /// The last turn of a reopened thread was not learned in time.
    #[serde(default)]
    blind: bool,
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
    /// Compactions asked for whose turn has not started.
    #[serde(default)]
    compacts: u32,
    /// The last of them was asked for while an instruction waited for its turn.
    #[serde(default)]
    compact_behind: bool,
    /// The conversation asked for was not there, and a new one was made.
    #[serde(default)]
    replaced: bool,
    /// The Codex of the terminal still has the thread, which is asked for again at the next wake.
    #[serde(default)]
    held: bool,
    /// How often it was asked for again.
    #[serde(default)]
    asked_again: u8,
}

impl State {
    fn new(open: Open) -> Self {
        // Found again in the history of a reopened conversation.
        let unechoed = match &open.conversation {
            Some(_) => open.unsettled.iter().cloned().collect(),
            None => BTreeSet::new(),
        };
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
            guessed: false,
            gap: None,
            blamed: None,
            blind: false,
            unechoed,
            items: BTreeMap::new(),
            requests: BTreeMap::new(),
            warned: BTreeSet::new(),
            skills: BTreeMap::new(),
            compacts: 0,
            compact_behind: false,
            replaced: false,
            held: false,
            asked_again: 0,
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
            Pending::Interrupt { turn } => WriteKind::Interrupt(turn.clone()),
            Pending::Compact => WriteKind::Compact,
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
                images,
            } => self.instruct(step, id, &content, &settings, &images),
            Command::Steer { id, turn, content } => self.steer(step, id, &turn, &content),
            Command::Answer { request, answer } => self.answer(step, request, &answer),
            Command::Interrupt { turn } => self.interrupt(step, turn),
            Command::Compact => self.compact(step),
            Command::EndWork { work } => self.end_work(step, work),
            // Every setting of Codex goes with an instruction.
            Command::Set { .. } | Command::Tell { .. } => {}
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
            // A dropped line of its output may have been the end of a turn.
            Input::Lost => self.lost(&mut step),
            Input::TooLong {
                stream: Stream::Out,
            } => self.too_long(&mut step),
            Input::Wake => self.resume_again(&mut step),
            Input::TooLong { .. } => {}
        }
        step
    }

    fn wake(&self) -> Option<Duration> {
        self.waits_for_thread().then_some(recover::ASK_AGAIN)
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
