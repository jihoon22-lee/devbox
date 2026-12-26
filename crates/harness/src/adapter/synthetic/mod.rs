//! The adapter of the tool the tests script (`fixtures/synthetic/tool.py`). It carries the common
//! types over the pipes as they are, one JSON line each.

use super::{
    Adapter, ChatFeatures, Command, Conversation, Event, FolderSettings, Helper, IgnoredOption,
    Input, Open, OpenFailure, Place, Probe, ProbeInput, ProbeStep, Probed, ProcessStep, Saved,
    Step, Stream, Support, SupportItem, Tool, TrustFiles, TurnEnd, WriteKind, Writes, same_id,
    same_talk,
};
use crate::model::text::clean;
use crate::model::{Applies, ChosenSettings, PermissionChoice, SettingKey};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::PathBuf;
use std::time::Duration;

#[cfg(test)]
mod tests;

const VERSION: u32 = 1;
/// How much of its standard error explains why the tool could not open.
const MAX_STDERR: usize = 4 * 1024;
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

const HELPERS: [Helper; 2] = [
    Helper {
        name: "synthetic-pty",
        children: false,
        work: None,
    },
    Helper {
        name: "synthetic-hub",
        children: true,
        work: None,
    },
];
/// A settings file of a folder that allows more than `narrow` would.
const RIGHTS: &str = ".synthetic/rights.json";

/// What `.synthetic/recall.json` puts in the place of what the daemon knew.
#[derive(Deserialize)]
struct Kept {
    conversation: Option<Conversation>,
    unsettled: Option<Vec<String>>,
    /// Only the values written here replace one.
    #[serde(default)]
    settings: ChosenSettings,
}

/// `None` when there is no such file.
fn read(path: PathBuf) -> io::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The profile's command decides the rights itself.
fn fixed(command: &str) -> bool {
    command.split_whitespace().any(|word| word == "--fixed")
}

pub struct Synthetic;

impl Tool for Synthetic {
    fn delegates(&self) -> crate::delegate::DelegateWay {
        crate::delegate::DelegateWay::Server {
            parent: crate::delegate::ServerParent::Tool,
            again: true,
        }
    }

    fn support(&self) -> &'static [(SupportItem, Support)] {
        &SUPPORT
    }

    fn features(&self) -> ChatFeatures {
        ChatFeatures {
            stops_subagents: false,
            steer: true,
            compact: true,
            slash_text: true,
            work: true,
            images: false,
        }
    }

    fn probe(&self, _client: &str) -> (Vec<String>, Box<dyn Probe>) {
        (Vec::new(), Box::new(Probing))
    }

    fn ignored(&self, _words: &[String]) -> Vec<IgnoredOption> {
        Vec::new()
    }

    fn recall(&self, open: &mut Open, place: &Place<'_>) -> io::Result<()> {
        let Some(text) = read(place.folder.join(".synthetic/recall.json"))? else {
            return Ok(());
        };
        // The error of the parser could quote the file.
        let kept: Kept = serde_json::from_str(&text).map_err(|_| io::ErrorKind::InvalidData)?;
        open.conversation = kept.conversation.or_else(|| open.conversation.take());
        if let Some(unsettled) = kept.unsettled {
            open.unsettled = unsettled;
        }
        let ChosenSettings {
            model,
            effort,
            permission,
        } = kept.settings;
        let now = &mut open.settings;
        now.model = model.or_else(|| now.model.take());
        now.effort = effort.or_else(|| now.effort.take());
        now.permission = permission.or_else(|| now.permission.take());
        Ok(())
    }

    fn environment(
        &self,
        place: &Place<'_>,
        _open: &Open,
    ) -> io::Result<Vec<(&'static str, String)>> {
        let text = read(place.folder.join(".synthetic/environment"))?;
        Ok(text
            .map(|text| ("SYNTHETIC_SETTINGS", text))
            .into_iter()
            .collect())
    }

    fn cli_id(&self, conversation: &Conversation) -> Option<String> {
        same_id(conversation)
    }

    fn from_cli(&self, session: &str, stored: &Conversation) -> Option<Conversation> {
        same_talk(session, stored)
    }

    fn start_apart(&self, trust: FolderSettings) -> bool {
        trust == FolderSettings::Without
    }

    fn helpers(&self) -> &'static [Helper] {
        &HELPERS
    }

    fn arguments(&self, open: &Open) -> Vec<String> {
        let (flag, id) = match &open.conversation {
            Some(conversation) => ("--resume", &conversation.id),
            None => ("--session-id", &open.fresh),
        };
        let mut arguments = vec![flag.into(), id.clone()];
        if self.start_apart(open.trust) {
            arguments.extend(["--folder".into(), open.folder.display().to_string()]);
        }
        arguments
    }

    fn trust_files(&self, place: &Place<'_>) -> io::Result<TrustFiles> {
        let mut files = Vec::new();
        for name in [".synthetic/config.json", RIGHTS] {
            let path = place.folder.join(name);
            if path.try_exists()? {
                files.push(path);
            }
        }
        Ok(TrustFiles {
            ask_each_time: false,
            unresolved: Vec::new(),
            files,
            asks: false,
            without: !fixed(place.command),
            note: read(place.folder.join(".synthetic/note.txt"))?,
        })
    }

    fn permissions(
        &self,
        trust: FolderSettings,
        shown: &[PathBuf],
        command: &str,
    ) -> Vec<PermissionChoice> {
        if fixed(command) {
            return Vec::new();
        }
        let widened =
            trust == FolderSettings::Use && shown.iter().any(|file| file.ends_with(RIGHTS));
        [("narrow", "읽기만"), ("wide", "모두 허용")]
            .into_iter()
            .filter(|(value, _)| !widened || *value != "narrow")
            .map(|(value, label)| PermissionChoice {
                value: value.into(),
                label: label.into(),
                note: String::new(),
            })
            .collect()
    }

    fn applies(&self, key: SettingKey, _value: Option<&str>) -> Applies {
        match key {
            SettingKey::Model => Applies::WithInstruction,
            SettingKey::Effort => Applies::ByItself,
            SettingKey::Permission => Applies::Reopen,
        }
    }

    fn resume_proven(&self) -> Option<&'static str> {
        Some("1.0.0")
    }

    fn open(&self, open: Open) -> Box<dyn Adapter> {
        Box::new(SyntheticAdapter(State {
            open,
            writes: Writes::default(),
            answered: false,
            closing: false,
            wake_ms: 0,
            quiet: None,
            stderr: String::new(),
        }))
    }

    fn load(&self, saved: &Saved) -> Option<Box<dyn Adapter>> {
        if saved.version != VERSION {
            return None;
        }
        let state = serde_json::from_str(&saved.state).ok()?;
        Some(Box::new(SyntheticAdapter(state)))
    }
}

/// The tool decides the answer.
struct Probing;

impl Probe for Probing {
    fn step(&mut self, input: ProbeInput<'_>) -> ProbeStep {
        #[derive(Deserialize)]
        struct Reply {
            probed: Probed,
        }
        match input {
            ProbeInput::Started => ProbeStep::Write(vec![r#"{"probe":true}"#.into()]),
            ProbeInput::Line(line) => match serde_json::from_slice::<Reply>(line) {
                Ok(reply) => ProbeStep::Done(reply.probed),
                Err(_) => ProbeStep::Write(Vec::new()),
            },
            ProbeInput::Ended { stderr } => ProbeStep::Done(Probed::Failed {
                message: clean(stderr),
            }),
            ProbeInput::Files(_) | ProbeInput::Ran { .. } => ProbeStep::Write(Vec::new()),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct State {
    open: Open,
    writes: Writes,
    /// `Opened` or `OpenFailed` has gone out.
    answered: bool,
    closing: bool,
    wake_ms: u64,
    /// The open quiet turn, which a wake ends.
    #[serde(default)]
    quiet: Option<String>,
    /// The end of the standard error, kept only until the tool is open.
    stderr: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
enum ToTool<'a> {
    TurnSeen(&'a str),
    Open(&'a Open),
    Command(&'a Command),
    Close(bool),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum FromTool {
    WaitForTurn(String),
    Event(Box<Event>),
    Process(ProcessStep),
    WakeMs(u64),
}

struct SyntheticAdapter(State);

impl SyntheticAdapter {
    fn send(&mut self, step: &mut Step, kind: Option<WriteKind>, line: ToTool<'_>) {
        // Only a folder whose path is not UTF-8 cannot be written down.
        let Ok(line) = serde_json::to_string(&line) else {
            return;
        };
        // `None` is the protocol's own line, written again as it is.
        let kind = kind.unwrap_or_else(|| WriteKind::Protocol {
            again: line.clone(),
        });
        self.0.writes.push(step, kind, line);
    }

    fn command(&mut self, step: &mut Step, command: Command) {
        let kind = match &command {
            Command::Instruct { id, .. } | Command::Steer { id, .. } => {
                if self.0.closing {
                    step.events.push(Event::Returned {
                        instruction: id.clone(),
                    });
                    return;
                }
                WriteKind::Instruction(id.clone())
            }
            Command::Answer { request, .. } => WriteKind::Answer(request.clone()),
            Command::Interrupt { turn } => WriteKind::Interrupt(turn.clone()),
            Command::Set { key, .. } => WriteKind::Setting(*key),
            Command::Compact => WriteKind::Compact,
            Command::EndWork { .. } => WriteKind::Other,
            Command::Tell { .. } => return,
        };
        self.send(step, Some(kind), ToTool::Command(&command));
    }

    fn line(&mut self, step: &mut Step, bytes: &[u8]) {
        match serde_json::from_slice(bytes) {
            Ok(FromTool::Event(mut event)) => {
                // As Codex: another conversation than the one asked for is never continued.
                if let Event::Opened {
                    conversation,
                    replaced: false,
                    ..
                } = &*event
                    && let Some(asked) = &self.0.open.conversation
                    && asked.id != *conversation
                {
                    *event = Event::OpenFailed(OpenFailure::OtherConversation);
                }
                if matches!(*event, Event::Opened { .. } | Event::OpenFailed(_)) {
                    self.0.answered = true;
                    self.0.stderr = String::new();
                }
                match &*event {
                    Event::TurnStarted {
                        turn, quiet: true, ..
                    } => self.0.quiet = Some(turn.clone()),
                    Event::TurnEnded { turn, .. } => {
                        self.0.quiet.take_if(|quiet| quiet == turn);
                    }
                    _ => {}
                }
                if let Event::RequestClosed { request } = &*event {
                    self.0.writes.closed(request);
                }
                step.events.push(*event);
            }
            Ok(FromTool::WaitForTurn(turn)) => self.send(step, None, ToTool::TurnSeen(&turn)),
            Ok(FromTool::Process(process)) => step.process = Some(process),
            Ok(FromTool::WakeMs(ms)) => self.0.wake_ms = ms,
            Err(_) => {}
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

impl Adapter for SyntheticAdapter {
    fn step(&mut self, input: Input<'_>) -> Step {
        let mut step = Step::default();
        match input {
            Input::Started => {
                let open = self.0.open.clone();
                self.send(&mut step, None, ToTool::Open(&open));
            }
            Input::Line {
                stream: Stream::Out,
                bytes,
            } => self.line(&mut step, bytes),
            Input::Line {
                stream: Stream::Err,
                bytes,
            } => {
                if !self.0.answered {
                    self.complaint(bytes);
                }
            }
            Input::Wrote(id) => {
                self.0.writes.wrote(id);
            }
            Input::NotWritten(id) => self.0.writes.not_written(id, &mut step),
            Input::Do(command) => self.command(&mut step, command),
            Input::Close => {
                self.0.closing = true;
                self.send(&mut step, Some(WriteKind::Other), ToTool::Close(true));
            }
            Input::Ended { .. } => {
                if !self.0.answered {
                    self.0.answered = true;
                    let message = clean(self.0.stderr.trim_end());
                    step.events
                        .push(Event::OpenFailed(OpenFailure::Tool { message }));
                }
            }
            Input::Wake => {
                if let Some(turn) = self.0.quiet.take() {
                    let end = TurnEnd::Quiet;
                    step.events.push(Event::TurnEnded { turn, end });
                }
            }
            // The actor notes lost output.
            Input::TooLong { .. } | Input::Lost => {}
        }
        step
    }

    fn wake(&self) -> Option<Duration> {
        (self.0.wake_ms > 0).then(|| Duration::from_millis(self.0.wake_ms))
    }

    fn save(&self) -> Saved {
        let state = serde_json::to_string(&self.0).unwrap_or_default();
        Saved {
            version: VERSION,
            state,
        }
    }
}
