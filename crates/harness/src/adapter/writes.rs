//! Numbers an adapter's writes and settles one that did not reach the tool, the same way for
//! every adapter.

use super::{Event, Step, Write};
use crate::model::SettingKey;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
pub enum WriteKind {
    /// The tool's own protocol: `again` is written once more if the line does not arrive.
    Protocol {
        #[serde(default)]
        again: String,
    },
    Instruction(String),
    Answer(String),
    Interrupt(String),
    Setting(SettingKey),
    Compact,
    #[default]
    Other,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Sent {
    id: u64,
    kind: WriteKind,
    /// Already the second try of a protocol line.
    repeated: bool,
}

/// The writes that are neither confirmed nor failed yet.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Writes {
    last: u64,
    sent: Vec<Sent>,
}

impl Writes {
    /// Adds `line` with its line feed to the step's writes.
    pub fn push(&mut self, step: &mut Step, kind: WriteKind, line: String) {
        self.send(step, kind, line, false);
    }

    fn send(&mut self, step: &mut Step, kind: WriteKind, line: String, repeated: bool) {
        self.last += 1;
        let mut bytes = line.into_bytes();
        bytes.push(b'\n');
        step.writes.push(Write {
            id: self.last,
            bytes,
        });
        self.sent.push(Sent {
            id: self.last,
            kind,
            repeated,
        });
    }

    fn take(&mut self, id: u64) -> Option<Sent> {
        let at = self.sent.iter().position(|sent| sent.id == id)?;
        Some(self.sent.remove(at))
    }

    /// Neither confirmed nor failed yet.
    pub fn pending(&self, id: u64) -> bool {
        self.sent.iter().any(|sent| sent.id == id)
    }

    /// The kind of a write that reached the tool.
    pub fn wrote(&mut self, id: u64) -> Option<WriteKind> {
        self.take(id).map(|sent| sent.kind)
    }

    /// The request is over: an answer still on its way is no longer owed.
    pub fn closed(&mut self, request: &str) {
        let over = |kind: &WriteKind| matches!(kind, WriteKind::Answer(id) if id == request);
        self.sent.retain(|sent| !over(&sent.kind));
    }

    pub fn not_written(&mut self, id: u64, step: &mut Step) {
        let Some(sent) = self.take(id) else {
            return;
        };
        let event = match sent.kind {
            WriteKind::Protocol { again } => {
                if !sent.repeated {
                    let kind = WriteKind::Protocol {
                        again: again.clone(),
                    };
                    self.send(step, kind, again, true);
                }
                return;
            }
            WriteKind::Instruction(instruction) => Event::Returned { instruction },
            WriteKind::Answer(request) => Event::AnswerFailed { request },
            WriteKind::Interrupt(turn) => Event::InterruptFailed { turn },
            WriteKind::Setting(key) => Event::SettingRefused {
                key,
                message: String::new(),
            },
            WriteKind::Compact => Event::CompactFailed {
                message: String::new(),
            },
            WriteKind::Other => return,
        };
        step.events.push(event);
    }
}
