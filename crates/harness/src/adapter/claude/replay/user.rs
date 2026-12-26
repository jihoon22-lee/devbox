//! The `out` lines of a trace, as what the user did.

use super::{Run, answers, directs};
use crate::adapter::{ChatContent, Command, Input};
use crate::model::text::short_id;
use crate::model::{ChosenSettings, SettingKey};
use serde_json::Value;

impl Run {
    /// An `out` line of the trace: what the user did.
    pub(super) fn done(&mut self, at: usize, msg: &Value) {
        if self.failed {
            return;
        }
        if msg["type"] == "control_response" {
            if let Some(command) = answers::command(&msg["response"], &self.turnless) {
                self.step(Input::Do(command), at);
            }
            return;
        }
        if msg["type"] == "user" {
            let content = &msg["message"]["content"];
            let text = content.as_str().map(str::to_owned).unwrap_or_else(|| {
                let parts = content.as_array().expect("content");
                let texts = parts.iter().filter_map(|part| part["text"].as_str());
                texts.collect::<Vec<_>>().join("\n")
            });
            if text.starts_with("/compact") {
                return self.compact(at, msg["uuid"].as_str());
            }
            let content = match text.strip_prefix('/') {
                Some(command) => {
                    let (name, args) = command.split_once(' ').unwrap_or((command, ""));
                    ChatContent::Command {
                        name: name.into(),
                        args: args.into(),
                    }
                }
                None => ChatContent::Text {
                    text,
                    images: vec![],
                },
            };
            let id = msg["uuid"].as_str().map(str::to_owned);
            let id = id.unwrap_or_else(|| format!("line-{at}"));
            let steer = self.turn.is_some() || !self.unfinished.is_empty();
            self.unfinished.push((id.clone(), false));
            let command = if steer {
                Command::Steer {
                    id,
                    turn: "t".into(),
                    content,
                }
            } else {
                Command::Instruct {
                    id,
                    content,
                    settings: ChosenSettings::default(),
                    images: vec![],
                }
            };
            self.step(Input::Do(command), at);
            return;
        }
        let request = &msg["request"];
        // A stop while idle names no turn and is left out.
        if request["subtype"] == "interrupt" {
            if let Some(turn) = self.turn.clone() {
                self.step(Input::Do(Command::Interrupt { turn }), at);
            }
            return;
        }
        if request["subtype"] == "stop_task" {
            let work = self.work_of(request["task_id"].as_str().expect("a task"));
            return self.step(Input::Do(Command::EndWork { work }), at);
        }
        if !directs(request) || self.set.is_some() {
            return;
        }
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let (key, value) = match request["subtype"].as_str() {
            Some("set_model") => match text(&request["model"]) {
                Some(model) if model != "default" => (SettingKey::Model, Some(model)),
                _ => return,
            },
            Some("set_permission_mode") => (SettingKey::Permission, text(&request["mode"])),
            Some("apply_flag_settings") => (
                SettingKey::Effort,
                text(&request["settings"]["effortLevel"]),
            ),
            _ => return,
        };
        self.set = Some((key, value.clone()));
        self.step(Input::Do(Command::Set { key, value }), at);
    }

    /// The work the trace's `stop_task` is of: a schedule when the trace lists it as one.
    fn work_of(&self, id: &str) -> String {
        let cron = self.lines.iter().any(|(_, line)| {
            let work = &line["msg"]["response"]["response"]["work_in_flight"];
            let crons = work["session_cron_list"].as_array();
            crons.is_some_and(|crons| crons.iter().any(|cron| cron["id"] == id))
        });
        let id = short_id(id);
        if cron { format!("cron:{id}") } else { id }
    }

    /// Our compaction has another id than the trace's; its later lines say ours.
    fn compact(&mut self, at: usize, theirs: Option<&str>) {
        let before = self.replay.writes.len();
        self.step(Input::Do(Command::Compact), at);
        let ours = self.replay.writes.get(before);
        let ours = ours.and_then(|(_, sent)| sent["uuid"].as_str());
        if let (Some(theirs), Some(ours)) = (theirs, ours) {
            self.renamed.push((theirs.into(), ours.into()));
        }
    }
}
