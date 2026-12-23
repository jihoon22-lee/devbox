//! The adapter of the tool the tests script (`fixtures/synthetic/tool.py`). It carries the common
//! types over the pipes as they are, one JSON line each.

use super::{
    Adapter, ChatFeatures, Command, Event, FolderSettings, Input, Open, OpenFailure, Place,
    ProcessStep, Saved, Step, Stream, Support, SupportItem, Tool, TrustFiles, WriteKind, Writes,
};
use crate::model::text::clean;
use crate::model::{Applies, PermissionChoice, SettingKey};
use serde::{Deserialize, Serialize};
use std::io;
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

pub struct Synthetic;

impl Tool for Synthetic {
    fn support(&self) -> &'static [(SupportItem, Support)] {
        &SUPPORT
    }

    fn features(&self) -> ChatFeatures {
        ChatFeatures {
            steer: true,
            compact: true,
            slash_text: true,
            work: true,
        }
    }

    fn arguments(&self, open: &Open) -> Vec<String> {
        let (flag, id) = match &open.conversation {
            Some(conversation) => ("--resume", &conversation.id),
            None => ("--session-id", &open.fresh),
        };
        vec![flag.into(), id.clone()]
    }

    fn trust_files(&self, place: &Place<'_>) -> io::Result<TrustFiles> {
        let config = place.folder.join(".synthetic/config.json");
        let files = if config.try_exists()? {
            vec![config]
        } else {
            Vec::new()
        };
        Ok(TrustFiles {
            files,
            without: true,
        })
    }

    fn permissions(&self, _trust: FolderSettings) -> Vec<PermissionChoice> {
        [("narrow", "읽기만"), ("wide", "모두 허용")]
            .map(|(value, label)| PermissionChoice {
                value: value.into(),
                label: label.into(),
                note: String::new(),
            })
            .into()
    }

    fn applies(&self, key: SettingKey, _value: Option<&str>) -> Applies {
        match key {
            SettingKey::Model => Applies::WithInstruction,
            SettingKey::Effort => Applies::ByItself,
            SettingKey::Permission => Applies::Reopen,
        }
    }

    fn resume_proven(&self) -> Option<&'static str> {
        None
    }

    fn open(&self, open: Open) -> Box<dyn Adapter> {
        Box::new(SyntheticAdapter(State {
            open,
            writes: Writes::default(),
            answered: false,
            closing: false,
            wake_ms: 0,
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

#[derive(Serialize, Deserialize)]
struct State {
    open: Open,
    writes: Writes,
    /// `Opened` or `OpenFailed` has gone out.
    answered: bool,
    closing: bool,
    wake_ms: u64,
    /// The end of the standard error, kept only until the tool is open.
    stderr: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
enum ToTool<'a> {
    Open(&'a Open),
    Command(&'a Command),
    Close(bool),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum FromTool {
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
        };
        self.send(step, Some(kind), ToTool::Command(&command));
    }

    fn line(&mut self, step: &mut Step, bytes: &[u8]) {
        match serde_json::from_slice(bytes) {
            Ok(FromTool::Event(event)) => {
                if matches!(*event, Event::Opened { .. } | Event::OpenFailed(_)) {
                    self.0.answered = true;
                    self.0.stderr = String::new();
                }
                step.events.push(*event);
            }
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
            // The actor notes lost output; the tool says for itself what a wake is for.
            Input::TooLong { .. } | Input::Lost | Input::Wake => {}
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
