//! What the replayer makes of what happened around the tool: the user's actions behind the lines
//! we wrote while recording, and the time that passed.

use super::{Run, text};
use crate::adapter::rpc::dialogs::{Dialogs, Reply};
use crate::adapter::rpc::pipe::Pipe;
use crate::adapter::rpc::talk::Talk;
use crate::adapter::rpc::wire::Line;
use crate::adapter::*;
use crate::model::{ChatItemBody, ChosenSettings, SettingKey};
use serde_json::Value;
use std::time::Duration;

impl Run<'_> {
    /// Keeps what a later action of the user is about.
    pub(super) fn see(&mut self, event: &Event) {
        match event {
            Event::Opened { .. } => self.opened = true,
            Event::TurnStarted { turn, .. } => self.turn = Some(turn.clone()),
            Event::TurnEnded { .. } => self.turn = None,
            Event::Item(update) => {
                if let ChatItemBody::Request(request) = &update.body {
                    self.requests.insert(request.id.clone());
                }
            }
            Event::RequestClosed { request } => {
                self.requests.remove(request);
            }
            _ => {}
        }
    }

    /// Whether the adapter takes this line to be of a turn whose start never came, asked before it
    /// gets the line.
    pub(super) fn headless(&self, bytes: &[u8]) -> bool {
        let state: Value = serde_json::from_str(&self.adapter.save().state).expect("a state");
        let talk: Talk = serde_json::from_value(state["talk"].clone()).expect("the talk");
        Line::parse(bytes).is_some_and(|line| talk.headless(&line))
    }

    /// Whether a state asked because lines were lost waits for its answer.
    pub(super) fn asked_how(&self) -> bool {
        let state: Value = serde_json::from_str(&self.adapter.save().state).expect("a state");
        let pipe: Pipe = serde_json::from_value(state["pipe"].clone()).expect("the pipe");
        pipe.lost_state().is_some()
    }

    /// Gives `Wake` when the gap before this line is as long as the adapter asked for. Gives the
    /// time of this line.
    pub(super) fn waited(&mut self, before: u64, line: &Value, at: usize) -> u64 {
        let now = line["ms"].as_u64().unwrap_or(before);
        let gap = Duration::from_millis(now.saturating_sub(before));
        if self.adapter.wake().is_some_and(|wait| gap >= wait) {
            self.step(Input::Wake, at);
        }
        now
    }

    /// The user's action behind a line we wrote while recording, as far as one is read yet.
    pub(super) fn command(&mut self, msg: &Value) -> Option<Command> {
        let steer = || Command::Steer {
            id: format!("s{}", self.at),
            turn: String::new(),
            content: content(&text(&msg["message"])),
        };
        let omp = self.family == Family::Omp;
        let (key, value) = match msg["type"].as_str()? {
            "prompt" if msg["streamingBehavior"].is_null() => {
                return Some(Command::Instruct {
                    id: format!("i{}", self.at),
                    content: content(&text(&msg["message"])),
                    settings: ChosenSettings::default(),
                    images: vec![],
                });
            }
            "prompt" if msg["streamingBehavior"] == "steer" => return Some(steer()),
            "steer" => return Some(steer()),
            "compact" => return Some(Command::Compact),
            // Somebody else's stop: we write no `abort` to omp.
            "abort" if omp => return None,
            // Emptying the queue and then stopping is one press of the user.
            "abort" if self.wrote_last == "clear_queue" => return None,
            "abort" | "abort_and_restore_queue" | "clear_queue" => {
                let turn = self.turn.clone()?;
                return Some(Command::Interrupt { turn });
            }
            "extension_ui_response" => return self.answer(msg),
            "set_model" => (
                SettingKey::Model,
                format!("{}/{}", text(&msg["provider"]), text(&msg["modelId"])),
            ),
            "set_thinking_level" => {
                self.held.level = Some(msg["level"].clone());
                (SettingKey::Effort, text(&msg["level"]))
            }
            _ => return None,
        };
        Some(Command::Set {
            key,
            value: Some(value),
        })
    }

    /// A `prompt_result` of omp, with the id of the command of ours that the recorded line of its
    /// prompt was turned into, else one that is none of ours.
    pub(super) fn resulted(&self, msg: &Value) -> Value {
        let asked = self.asked_at(self.at, &msg["id"]);
        let mut msg = msg.clone();
        msg["id"] = asked.map_or("?", String::as_str).into();
        msg
    }

    /// The id of what the adapter wrote for the latest recorded line before `at` with this id.
    pub(super) fn asked_at(&self, at: usize, id: &Value) -> Option<&String> {
        self.lines
            .iter()
            .rfind(|(line, out)| *line < at && out["dir"] == "out" && out["msg"]["id"] == *id)
            .and_then(|(line, _)| self.converted.get(line))
    }

    /// How the adapter writes the answer of this open request.
    fn reply(&self, request: &str) -> Option<Reply> {
        let state: Value = serde_json::from_str(&self.adapter.save().state).expect("a state");
        let dialogs: Dialogs = serde_json::from_value(state["dialogs"].clone()).expect("dialogs");
        dialogs.reply(request).cloned()
    }

    /// The answer of a dialog that is still open for the adapter.
    fn answer(&self, msg: &Value) -> Option<Command> {
        let request = format!("g{}-{}", self.generation, text(&msg["id"]));
        if !self.requests.contains(&request) {
            return None;
        }
        let answer = if let Some(Reply::Approval { .. }) = self.reply(&request) {
            let value = text(&msg["value"]);
            let choice = match value.as_str() {
                "Approve" | "Approve Once" => ChatChoice::AllowOnce,
                _ if value.ends_with(" for this session") => ChatChoice::AllowChat,
                _ => ChatChoice::Refuse,
            };
            ChatAnswer::Choice { choice }
        } else if let Some(Reply::Form { fields }) = self.reply(&request)
            && let Some(data) = msg["data"].as_object()
        {
            let plain = |value: &Value| match value.as_str() {
                Some(text) => text.to_owned(),
                None => value.to_string(),
            };
            let values = |value: &Value| match value.as_array() {
                Some(list) => list.iter().map(plain).collect(),
                None => vec![plain(value)],
            };
            let fields = data
                .iter()
                .filter(|(name, _)| fields.iter().any(|(field, _)| field == *name))
                .map(|(name, value)| FieldAnswer {
                    name: name.clone(),
                    values: values(value),
                })
                .collect();
            ChatAnswer::Fields { fields }
        } else if let Some(value) = msg["value"].as_str() {
            ChatAnswer::Fields {
                fields: vec![FieldAnswer {
                    name: "value".into(),
                    values: vec![value.into()],
                }],
            }
        } else if msg["confirmed"] == true {
            ChatAnswer::Choice {
                choice: ChatChoice::Accept,
            }
        } else {
            ChatAnswer::Choice {
                choice: ChatChoice::Refuse,
            }
        };
        Some(Command::Answer { request, answer })
    }
}

/// What the user wrote, as the app sends it.
fn content(text: &str) -> ChatContent {
    match text.strip_prefix('/') {
        Some(command) => {
            let (name, args) = command.split_once(' ').unwrap_or((command, ""));
            ChatContent::Command {
                name: name.into(),
                args: args.into(),
            }
        }
        None => ChatContent::Text {
            text: text.into(),
            images: vec![],
        },
    }
}
