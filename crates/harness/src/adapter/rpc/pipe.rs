//! The commands written to the tool and which of them still wait for a response.

use crate::adapter::{Step, WriteKind, Writes};
use crate::model::SettingKey;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Why a command was written, so that its response is understood. One list for both tools.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Why {
    State {
        #[serde(default)]
        after: After,
    },
    Models,
    Commands,
    Stats,
    LastText,
    Filter,
    HostTools,
    Prompt {
        #[serde(default)]
        instruction: String,
        /// The name, without "/", of an instruction sent as a command.
        #[serde(default)]
        command: Option<String>,
    },
    Steer {
        #[serde(default)]
        instruction: String,
        #[serde(default)]
        command: Option<String>,
    },
    /// `back`: we put the earlier value back.
    Model {
        #[serde(default)]
        back: bool,
    },
    Effort {
        #[serde(default)]
        back: bool,
    },
    /// Pi's `clear_queue`.
    Queue,
    /// Pi's `abort`, Oh My Pi's `abort_and_restore_queue`.
    Stop {
        #[serde(default)]
        turn: String,
    },
    Compact,
    /// Oh My Pi's `/jobs kill`.
    EndWork {
        #[serde(default)]
        work: String,
    },
    #[default]
    Other,
}

/// What made us ask for `get_state`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum After {
    Open,
    Set,
    Lost,
    #[default]
    Change,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Asked {
    why: Why,
    /// The write that carries the command.
    write: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Pipe {
    pub checks: super::check::Checks,
    writes: Writes,
    last: u64,
    /// The number of the command answered last.
    heard: u64,
    asked: BTreeMap<u64, Asked>,
}

/// One object, as every line to the tool has to be: Pi dies of a bare `null`.
fn line(fields: Value, name: &str, id: &str) -> String {
    let mut line = match fields {
        Value::Object(fields) => fields,
        _ => Map::new(),
    };
    line.insert("type".into(), name.into());
    line.insert("id".into(), id.into());
    Value::Object(line).to_string()
}

/// The number of an id of ours: exactly "d<n>".
pub fn number(id: &str) -> Option<u64> {
    let number: u64 = id.strip_prefix('d')?.parse().ok()?;
    // `parse` also reads "+2" and "02".
    (id == format!("d{number}")).then_some(number)
}

impl Pipe {
    /// Writes `{"id":"d<n>","type":<name>,…fields}`, n from 1. Gives n.
    pub fn ask(&mut self, step: &mut Step, why: Why, name: &str, fields: Value) -> u64 {
        self.last += 1;
        let line = line(fields, name, &format!("d{}", self.last));
        let kind = match &why {
            Why::Prompt { instruction, .. } | Why::Steer { instruction, .. } => {
                WriteKind::Instruction(instruction.clone())
            }
            Why::Model { back: false } => WriteKind::Setting(SettingKey::Model),
            Why::Effort { back: false } => WriteKind::Setting(SettingKey::Effort),
            Why::Stop { turn } => WriteKind::Interrupt(turn.clone()),
            Why::Compact => WriteKind::Compact,
            Why::EndWork { .. } => WriteKind::Other,
            _ => WriteKind::Protocol {
                again: line.clone(),
            },
        };
        self.writes.push(step, kind, line);
        let write = step.writes.last().map_or(0, |write| write.id);
        self.asked.insert(self.last, Asked { why, write });
        self.last
    }

    /// Writes `{"type":"extension_ui_response","id":<to>,…fields}`, which gets no response.
    /// `request` is our id of it when the user answered, `None` when the adapter did.
    pub fn reply(&mut self, step: &mut Step, request: Option<&str>, to: &str, fields: Value) {
        let line = line(fields, "extension_ui_response", to);
        let kind = match request {
            Some(request) => WriteKind::Answer(request.to_owned()),
            None => WriteKind::Protocol {
                again: line.clone(),
            },
        };
        self.writes.push(step, kind, line);
    }

    /// The number and the reason of the command with this id. Once.
    pub fn answered(&mut self, id: &str) -> Option<(u64, Why)> {
        let number = number(id)?;
        let Asked { why, write } = self.asked.remove(&number)?;
        self.heard = number;
        // These are answered in the order they reach the tool: one written before this state and
        // still awaited was lost, and would keep another one from being asked. The number does
        // not tell the order, as a line that is written again keeps it.
        if matches!(why, Why::State { .. }) {
            self.asked.retain(|number, asked| {
                let in_order = matches!(asked.why, Why::State { .. } | Why::LastText | Why::Queue);
                asked.write > write || !in_order || self.checks.waits(*number)
            });
        }
        Some((number, why))
    }

    /// A line that names command `number` came and its response did not: it is not to come.
    pub fn named(&mut self, number: u64) -> Option<Why> {
        self.asked.remove(&number).map(|asked| asked.why)
    }

    /// The oldest command of this kind that waits for its response.
    pub fn oldest(&self, what: impl Fn(&Why) -> bool) -> Option<(u64, &Why)> {
        let mut asked = self.asked.iter();
        asked
            .find(|(_, asked)| what(&asked.why))
            .map(|(number, asked)| (*number, &asked.why))
    }

    /// Stops waiting for the oldest command of this kind. Its response will say nothing.
    pub fn give_up(&mut self, what: impl Fn(&Why) -> bool) -> Option<Why> {
        self.give_up_before(u64::MAX, what)
    }

    /// [`Pipe::give_up`] among the commands with a number below `number`.
    pub fn give_up_before(&mut self, number: u64, what: impl Fn(&Why) -> bool) -> Option<Why> {
        let mut earlier = self.asked.range(..number);
        let number = *earlier.find(|(_, asked)| what(&asked.why))?.0;
        self.asked.remove(&number).map(|asked| asked.why)
    }

    /// The number of the latest state asked because lines were lost, while it is unanswered.
    pub fn lost_state(&self) -> Option<u64> {
        let lost = Why::State { after: After::Lost };
        let mut asked = self.asked.iter().rev();
        asked
            .find(|(_, asked)| asked.why == lost)
            .map(|(number, _)| *number)
    }

    /// Whether one more question because of a lost line would be needless: one is on its way and
    /// one behind it, whose answer comes after whatever was lost by now.
    pub fn asks_enough(&self) -> bool {
        let lost = Why::State { after: After::Lost };
        self.asked
            .values()
            .filter(|asked| asked.why == lost)
            .count()
            > 1
    }

    /// A line that nobody can read came. Where it holds the answer to a question about lost lines,
    /// that answer is lost too, and one more question may be asked.
    pub fn broken(&mut self, line: &[u8]) {
        let lost = Why::State { after: After::Lost };
        self.asked.retain(|number, asked| {
            let id = format!("\"id\":\"d{number}\"");
            asked.why != lost || !line.windows(id.len()).any(|part| part == id.as_bytes())
        });
    }

    /// Whether a command with a number below `number` waits.
    pub fn waits_before(&self, number: u64, what: impl Fn(&Why) -> bool) -> bool {
        self.asked
            .range(..number)
            .any(|(_, asked)| what(&asked.why))
    }

    /// The number of the command answered last, so that of the response being read.
    pub fn heard(&self) -> u64 {
        self.heard
    }

    pub fn latest(&self) -> u64 {
        self.last
    }

    pub fn waits(&self, what: impl Fn(&Why) -> bool) -> bool {
        self.asked.values().any(|asked| what(&asked.why))
    }

    /// Whether this write is still on its way.
    pub fn writing(&self, id: u64) -> bool {
        self.writes.pending(id)
    }

    /// Unlike a protocol retry the answer text must not go into Saved.
    pub fn host_result(&mut self, step: &mut Step, id: &str, result: Value) -> u64 {
        let line = line(result, "host_tool_result", id);
        self.writes.push(step, WriteKind::Other, line);
        step.writes.last().expect("just written").id
    }

    pub fn wrote(&mut self, id: u64) -> Option<WriteKind> {
        self.writes.wrote(id)
    }

    pub fn not_written(&mut self, id: u64, step: &mut Step) {
        let before = step.writes.len();
        self.writes.not_written(id, step);
        let again = step.writes.get(before).map(|write| write.id);
        // A command that is not written again gets no response.
        self.asked.retain(|_, asked| {
            if asked.write != id {
                return true;
            }
            asked.write = again.unwrap_or(id);
            again.is_some()
        });
    }
}
