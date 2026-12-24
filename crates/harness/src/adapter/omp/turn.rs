//! Instructions and the runs that answer them: the part of the turns that is omp's own.

use super::{Session, items};
use crate::adapter::rpc::items::ToolLine;
use crate::adapter::rpc::pipe::{Pipe, Why, number};
use crate::adapter::rpc::talk::Talk;
use crate::adapter::rpc::wire::{Line, odd, said};
use crate::adapter::rpc::{fail, message, text};
use crate::adapter::{ChatContent, Event, Step, TurnBy, TurnEnd};
use crate::model::text::{clean, visible};
use crate::model::{ChatItemBody, ChatOutput, ItemStatus, NoticeCode, NoticeLevel};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

/// What omp answers when a run it started by itself crossed our instruction.
const BUSY: &str = "Agent is already processing";

/// Which run answers which instruction.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Runs {
    /// Instructions omp has taken and not started, in the order they came.
    pub waiting: Vec<Taken>,
    /// The number of the command that opened the turn. A turn without one has no `prompt_result`
    /// of its own.
    pub prompt: Option<u64>,
    /// Between `agent_start` and `agent_end`.
    pub running: bool,
    /// Instructions said `Accepted` before the response of their command, and whether no turn
    /// was open then.
    pub told: BTreeMap<String, bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Taken {
    pub number: u64,
    pub instruction: String,
}

impl Runs {
    /// Opens the next turn: for the oldest instruction that waits, else for the tool itself.
    pub fn next(&mut self, step: &mut Step, talk: &mut Talk) {
        if self.waiting.is_empty() {
            self.prompt = None;
            return talk.start(step, TurnBy::Tool, false, None);
        }
        let taken = self.waiting.remove(0);
        self.prompt = Some(taken.number);
        let told = self.told.remove(&taken.instruction).is_some();
        let first = (!told).then_some(taken.instruction);
        talk.start(step, TurnBy::User, false, first);
    }

    /// Ends the open turn, asks for the numbers, and opens the next turn when omp is running
    /// already: the end of a run can be said after the start of the next.
    pub fn over(&mut self, step: &mut Step, pipe: &mut Pipe, talk: &mut Talk, how: TurnEnd) {
        talk.end(step, how);
        self.prompt = None;
        pipe.ask(step, Why::Stats, "get_session_stats", json!({}));
        if self.running {
            self.next(step, talk);
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Accepting {
    #[serde(deserialize_with = "odd")]
    data: Invoked,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Invoked {
    #[serde(deserialize_with = "odd")]
    agent_invoked: Option<bool>,
}

/// `prompt_result`: the run of one instruction is over.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Resulted {
    #[serde(deserialize_with = "odd")]
    id: String,
    #[serde(deserialize_with = "odd")]
    status: String,
    #[serde(deserialize_with = "odd")]
    error: Problem,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Problem {
    #[serde(deserialize_with = "odd")]
    message: String,
    #[serde(deserialize_with = "odd")]
    http_status: Option<u16>,
}

/// `agent_end`.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Ended {
    #[serde(deserialize_with = "odd")]
    yielded: bool,
}

/// `command_output`.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Printed {
    #[serde(deserialize_with = "said")]
    text: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Messaged {
    #[serde(deserialize_with = "odd")]
    message: Kind,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Kind {
    #[serde(deserialize_with = "odd")]
    role: String,
    #[serde(deserialize_with = "odd")]
    custom_type: String,
}

impl Session {
    pub(super) fn instruct(&mut self, step: &mut Step, instruction: String, content: &ChatContent) {
        if self.0.closed {
            step.events.push(Event::Returned { instruction });
            return;
        }
        let command = match content {
            ChatContent::Command { name, .. } => Some(name.clone()),
            ChatContent::Text { .. } => None,
        };
        let why = Why::Prompt {
            instruction,
            command,
        };
        let fields = json!({"message": text(content)});
        self.0.pipe.ask(step, why, "prompt", fields);
    }

    /// The response of a `prompt`. A success says only that omp has the text: it comes also for
    /// one it turned down a line before.
    pub(super) fn prompted(
        &mut self,
        step: &mut Step,
        number: u64,
        instruction: String,
        line: &Line<'_>,
        error: Option<&str>,
    ) {
        let told = self.0.runs.told.contains_key(&instruction);
        if let Some(error) = error {
            if told {
                // It has printed something, so it did arrive.
                self.0.runs.told.remove(&instruction);
                self.warn(step, error);
                step.events.push(Event::Finished { instruction });
            } else if error.contains(BUSY) {
                step.events.push(Event::Returned { instruction });
            } else {
                let message = message(error);
                step.events.push(Event::Refused {
                    instruction,
                    message,
                });
            }
        } else if line.read::<Accepting>().data.agent_invoked == Some(false) {
            self.without_turn(step, instruction);
        } else {
            self.0.runs.waiting.push(Taken {
                number,
                instruction,
            });
        }
    }

    /// An instruction that omp has done without a run.
    fn without_turn(&mut self, step: &mut Step, instruction: String) {
        if self.0.runs.told.remove(&instruction).is_none() {
            step.events.push(Event::Accepted {
                instruction: instruction.clone(),
            });
        }
        step.events.push(Event::Finished { instruction });
    }

    fn warn(&mut self, step: &mut Step, text: &str) {
        let (level, code) = (NoticeLevel::Warning, NoticeCode::Tool);
        self.0.talk.notice(step, level, code, text);
    }

    fn resulted(&mut self, step: &mut Step, said: Resulted) {
        let Some(number) = number(&said.id) else {
            return;
        };
        let text = || fail::text(&said.error.message);
        let runs = &mut self.0.runs;
        if runs.prompt == Some(number) && self.0.talk.turn.is_some() {
            let how = match said.status.as_str() {
                "aborted" => TurnEnd::Interrupted,
                "error" => TurnEnd::Failed {
                    reason: fail::reason(said.error.http_status, &text()),
                    message: text(),
                },
                _ => TurnEnd::Completed,
            };
            runs.over(step, &mut self.0.pipe, &mut self.0.talk, how);
            return;
        }
        // Else of an instruction that never started, or of nothing that waits.
        let Some(at) = runs.waiting.iter().position(|taken| taken.number == number) else {
            return;
        };
        let instruction = runs.waiting.remove(at).instruction;
        let told = runs.told.contains_key(&instruction);
        match said.status.as_str() {
            // Dropped before it reached the model.
            "aborted" if !told => step.events.push(Event::Returned { instruction }),
            "error" if !told => step.events.push(Event::Refused {
                instruction,
                message: text(),
            }),
            status => {
                if status == "error" {
                    self.warn(step, &text());
                }
                self.without_turn(step, instruction);
            }
        }
    }

    /// What a command prints is said of the oldest one that waits: it comes before the response.
    fn printed(&mut self, step: &mut Step, text: &str) {
        let of_a_command = |why: &Why| {
            matches!(
                why,
                Why::Prompt {
                    command: Some(_),
                    ..
                } | Why::Steer {
                    command: Some(_),
                    ..
                }
            )
        };
        let waiting = match self.0.pipe.oldest(of_a_command) {
            Some((
                _,
                Why::Prompt {
                    instruction,
                    command: Some(command),
                }
                | Why::Steer {
                    instruction,
                    command: Some(command),
                },
            )) => Some((instruction.clone(), command.clone())),
            _ => None,
        };
        let Some((instruction, command)) = waiting else {
            let (level, code) = (NoticeLevel::Info, NoticeCode::Tool);
            return self.0.talk.notice(step, level, code, text);
        };
        let between = self.0.talk.turn.is_none();
        if !self.0.runs.told.contains_key(&instruction) {
            self.0.runs.told.insert(instruction.clone(), between);
            step.events.push(Event::Accepted { instruction });
        }
        let body = ChatItemBody::Tool {
            name: visible(&format!("/{command}")),
            server: None,
            input: String::new(),
            output: ChatOutput {
                text: clean(text),
                left_out: 0,
            },
            status: ItemStatus::Done,
        };
        self.0.talk.aside(step, body);
    }

    /// A line of an open conversation that is about turns and what is in them.
    pub(super) fn talked(&mut self, step: &mut Step, line: &Line<'_>) {
        let talk = &mut self.0.talk;
        let runs = &mut self.0.runs;
        match line.kind.as_str() {
            "agent_start" => {
                runs.running = true;
                // It also comes again within a turn, after a retry or a compaction.
                if talk.turn.is_none() {
                    runs.next(step, talk);
                }
            }
            "agent_end" => {
                runs.running = false;
                // A turn of an instruction ends with its `prompt_result`.
                let own = talk.turn.as_ref().is_some_and(|turn| !turn.quiet);
                if own && runs.prompt.is_none() && line.read::<Ended>().yielded {
                    let how = talk.outcome();
                    runs.over(step, &mut self.0.pipe, talk, how);
                }
            }
            "prompt_result" => self.resulted(step, line.read()),
            "command_output" => self.printed(step, &line.read::<Printed>().text),
            "tool_execution_start" => {
                let call: ToolLine = line.read();
                // The form of the question stands for `ask`.
                if call.tool_name != "ask" {
                    talk.begin(step, &call, items::draw);
                }
            }
            "tool_execution_update" => {
                let call: ToolLine = line.read();
                talk.grow(step, &call.tool_call_id, &call.partial_result.text);
            }
            "tool_execution_end" => {
                let call: ToolLine = line.read();
                let (id, failed) = (&call.tool_call_id, call.is_error);
                talk.done(step, id, &call.result, failed, items::fill);
            }
            // The report of finished background work is said to the model, not to the user.
            "message_start" | "message_end" if async_result(line) => {}
            _ => {
                talk.read(step, line, items::fill);
            }
        }
    }
}

fn async_result(line: &Line<'_>) -> bool {
    let message = line.read::<Messaged>().message;
    message.role == "custom" && message.custom_type == "async-result"
}
