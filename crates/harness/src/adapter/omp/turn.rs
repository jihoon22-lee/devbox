//! Instructions and the runs that answer them: the part of the turns that is omp's own.

use super::{Session, State, form, items, stop};
use crate::adapter::rpc::items::ToolLine;
use crate::adapter::rpc::pipe::{Pipe, Why, number};
use crate::adapter::rpc::talk::Talk;
use crate::adapter::rpc::wire::{Line, odd, said};
use crate::adapter::rpc::{fail, message, text};
use crate::adapter::{ChatContent, Event, Step, TurnBy, TurnEnd};
use crate::model::text::{clean, sha256_hex, short_id, visible};
use crate::model::{ChatItemBody, ChatOutput, ItemStatus, NoticeCode, NoticeLevel};
use serde::{Deserialize, Serialize};
use serde_json::json;
use serde_json::value::RawValue;
use std::collections::BTreeMap;

/// What omp answers when a run it started by itself crossed our instruction.
const BUSY: &str = "Agent is already processing";

/// The name, without "/", of an instruction sent as a command.
fn command(content: &ChatContent) -> Option<String> {
    match content {
        ChatContent::Command { name, .. } => Some(name.clone()),
        ChatContent::Text { .. } => None,
    }
}

/// How an instruction ends that omp answered with an error.
fn turned_down(instruction: String, error: &str) -> Event {
    if error.contains(BUSY) {
        Event::Returned { instruction }
    } else {
        Event::Refused {
            instruction,
            message: message(error),
        }
    }
}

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
    /// Skills that were sent and whose text omp has not said, the oldest first.
    skills: Vec<Skill>,
}

/// At most this many skills are remembered: one that omp never ran stays in the list.
const MAX_SKILLS: usize = 32;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Skill {
    instruction: String,
    /// The SHA-256 of the text as it was sent.
    sent: String,
    /// The number of the command, 0 until omp answers it: one that was never written has none.
    number: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Taken {
    pub number: u64,
    pub instruction: String,
}

impl Runs {
    /// Remembers a skill by its text, which is all that omp says again of it.
    fn sent(&mut self, instruction: &str, content: &ChatContent) {
        if command(content).is_some_and(|name| name.starts_with("skill:")) {
            let excess = self.skills.len().saturating_sub(MAX_SKILLS - 1);
            self.skills.drain(..excess);
            self.skills.push(Skill {
                instruction: instruction.to_owned(),
                sent: sha256_hex(text(content).as_bytes()),
                number: 0,
            });
        }
    }

    fn answered(&mut self, instruction: &str, number: u64) {
        let mut skills = self.skills.iter_mut();
        if let Some(skill) = skills.find(|skill| skill.instruction == instruction) {
            skill.number = number;
        }
    }

    /// Opens the next turn: for the oldest instruction that waits, else for a steer that stands
    /// in omp's queue, else for the tool itself. omp goes on by itself with a steer that a failed
    /// or stopped run left.
    pub fn next(&mut self, step: &mut Step, talk: &mut Talk) {
        if self.waiting.is_empty() {
            self.prompt = None;
            let by = if talk.handed.any() {
                TurnBy::User
            } else {
                TurnBy::Tool
            };
            return talk.start(step, by, false, None);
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

/// The message omp makes of a skill: it has no `user` one.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Skilled {
    #[serde(deserialize_with = "odd")]
    message: SkillMessage,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SkillMessage {
    #[serde(deserialize_with = "odd")]
    custom_type: String,
    #[serde(deserialize_with = "odd")]
    details: Invocation,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Invocation {
    #[serde(deserialize_with = "odd")]
    prompt: String,
}

/// `agent_end`.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Ended {
    #[serde(deserialize_with = "odd")]
    yielded: bool,
}

/// `auto_compaction_end`.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Compacted {
    #[serde(deserialize_with = "odd")]
    result: Option<Box<RawValue>>,
}

/// `command_output`.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Printed {
    #[serde(deserialize_with = "said")]
    text: String,
}

impl Session {
    pub(super) fn instruct(&mut self, step: &mut Step, instruction: String, content: &ChatContent) {
        if self.0.closed {
            step.events.push(Event::Returned { instruction });
            return;
        }
        self.0.runs.sent(&instruction, content);
        let why = Why::Prompt {
            instruction,
            command: command(content),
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
        self.0.runs.answered(&instruction, number);
        let told = self.0.runs.told.contains_key(&instruction);
        if let Some(error) = error {
            if told {
                // It has printed something, so it did arrive.
                self.0.runs.told.remove(&instruction);
                self.warn(step, error);
                step.events.push(Event::Finished { instruction });
            } else {
                step.events.push(turned_down(instruction, error));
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

    /// Sent even when the turn has ended: omp then starts a run with it.
    pub(super) fn steer(&mut self, step: &mut Step, instruction: String, content: &ChatContent) {
        if self.0.closed {
            step.events.push(Event::Returned { instruction });
            return;
        }
        let text = text(content);
        self.0.talk.handed.sent(&instruction, &text);
        self.0.runs.sent(&instruction, content);
        let why = Why::Steer {
            instruction,
            command: command(content),
        };
        let fields = json!({"message": text, "streamingBehavior": "steer"});
        self.0.pipe.ask(step, why, "prompt", fields);
    }

    /// The response of a `prompt` that steers.
    pub(super) fn steered(
        &mut self,
        step: &mut Step,
        number: u64,
        instruction: String,
        line: &Line<'_>,
        error: Option<&str>,
    ) {
        self.0.runs.answered(&instruction, number);
        let told = self.0.runs.told.get(&instruction).copied();
        let handed = &mut self.0.talk.handed;
        if error.is_none() && told.is_none() && handed.stands(&instruction) {
            step.events.push(Event::Waiting { instruction });
            return;
        }
        // Else it is in the conversation already, and nothing more is said of it. One whose
        // command has printed is no longer held, and it did arrive.
        let held = handed.forget(&instruction) || told.is_some();
        if !held {
            return;
        }
        let invoked = line.read::<Accepting>().data.agent_invoked;
        if let Some(error) = error {
            let Some(between) = told else {
                return step.events.push(turned_down(instruction, error));
            };
            self.0.runs.told.remove(&instruction);
            self.warn(step, error);
            if between {
                step.events.push(Event::Finished { instruction });
            }
        } else if invoked == Some(false) {
            let between = match told {
                Some(between) => {
                    self.0.runs.told.remove(&instruction);
                    between
                }
                None => {
                    step.events.push(Event::Accepted {
                        instruction: instruction.clone(),
                    });
                    self.0.talk.turn.is_none()
                }
            };
            if between {
                step.events.push(Event::Finished { instruction });
            }
        } else if told != Some(false) {
            // The turn ended meanwhile: it opens the next one. Not one that was already said to
            // be in a turn, which needs no other.
            self.0.runs.waiting.push(Taken {
                number,
                instruction,
            });
        } else {
            self.0.runs.told.remove(&instruction);
        }
    }

    pub(super) fn compact(&mut self, step: &mut Step) {
        // Only between turns is it certain to stop nothing.
        if self.0.talk.turn.is_some() {
            step.events.push(Event::CompactFailed {
                message: String::new(),
            });
            return;
        }
        self.0.pipe.ask(step, Why::Compact, "compact", json!({}));
    }

    /// The response of `compact`, which ends the turn of a compaction we asked for.
    pub(super) fn compacted(&mut self, step: &mut Step, error: Option<&str>) {
        let State {
            talk, runs, pipe, ..
        } = &mut self.0;
        match &talk.turn {
            // Why it failed is already told by its item and notice.
            Some(turn) if turn.quiet => runs.over(step, pipe, talk, TurnEnd::Completed),
            // The line of its start was lost.
            None if error.is_none() => {
                talk.start(step, TurnBy::User, true, None);
                runs.prompt = None;
                runs.over(step, pipe, talk, TurnEnd::Completed);
            }
            _ => step.events.push(Event::CompactFailed {
                message: message(error.unwrap_or_default()),
            }),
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

    pub(super) fn warn(&mut self, step: &mut Step, text: &str) {
        let (level, code) = (NoticeLevel::Warning, NoticeCode::Tool);
        self.0.talk.notice(step, level, code, text);
    }

    fn resulted(&mut self, step: &mut Step, said: Resulted) {
        let Some(number) = number(&said.id) else {
            return;
        };
        let text = || fail::text(&said.error.message);
        let runs = &mut self.0.runs;
        // Its run is over: a later skill of the same text is another one.
        runs.skills.retain(|skill| skill.number != number);
        if runs.prompt == Some(number) && self.0.talk.turn.is_some() {
            let how = match said.status.as_str() {
                "aborted" => TurnEnd::Interrupted,
                "error" => stop::unless_stopped(
                    &self.0.talk,
                    TurnEnd::Failed {
                        reason: fail::reason(said.error.http_status, &text()),
                        message: text(),
                    },
                ),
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

    /// omp says the text of a skill in a message of its own, which says that it has the
    /// instruction.
    fn skilled(&mut self, step: &mut Step, line: &Line<'_>) {
        let message = line.read::<Skilled>().message;
        if message.custom_type != "skill-prompt" {
            return;
        }
        let prompt = message.details.prompt;
        let State { talk, runs, .. } = &mut self.0;
        let instruction = if let Some(instruction) = talk.handed.said(&prompt) {
            runs.skills.retain(|skill| skill.instruction != instruction);
            instruction
        } else {
            let sent = sha256_hex(prompt.as_bytes());
            let answered = |skill: &Skill| skill.number != 0 && skill.sent == sent;
            let Some(at) = runs.skills.iter().position(answered) else {
                return;
            };
            let instruction = runs.skills.remove(at).instruction;
            let opened = talk.turn.as_mut();
            if let Some(turn) = opened.filter(|turn| turn.first.as_ref() == Some(&instruction)) {
                turn.first = None;
            } else if runs.waiting.iter().any(|t| t.instruction == instruction)
                && !runs.told.contains_key(&instruction)
            {
                // It went into a run of another: its `prompt_result` says only that it is over.
                runs.told.insert(instruction.clone(), false);
            } else {
                return;
            }
            instruction
        };
        step.events.push(Event::Accepted { instruction });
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
                } | Why::EndWork { .. }
            )
        };
        let waiting = match self.0.pipe.oldest(of_a_command) {
            Some((_, Why::EndWork { work })) => {
                let work = work.clone();
                return self.kill_said(step, &work, text);
            }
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
        // Said `Accepted` here, so its message must not say it again.
        self.0.talk.handed.forget(&instruction);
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
        if line.kind == "message_end"
            && let Some(asking) = form::asks(line)
        {
            self.0.asking = asking;
        }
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
                    let how = stop::yielded(talk);
                    runs.over(step, &mut self.0.pipe, talk, how);
                }
            }
            "prompt_result" => self.resulted(step, line.read()),
            "extension_ui_request" => self.asked(step, &line.read()),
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
                if !self.0.jobs.told(step, &call.partial_result) {
                    talk.grow(step, &call.tool_call_id, &call.partial_result.text);
                }
            }
            "tool_execution_end" => {
                let call: ToolLine = line.read();
                self.0.asking.remove(&short_id(&call.tool_call_id));
                self.called(step, &call.tool_call_id, &call.result, call.is_error);
            }
            "manual_compaction_start" => {
                // A compaction we asked for has a turn of its own.
                if talk.turn.is_none() && self.0.pipe.waits(|why| *why == Why::Compact) {
                    runs.prompt = None;
                    talk.start(step, TurnBy::User, true, None);
                }
                talk.compaction(step, line, true);
            }
            "manual_compaction_end" => talk.compaction(step, line, false),
            "auto_compaction_start" => {
                // omp compacts before it gives the model an instruction.
                if talk.turn.is_none() && !runs.waiting.is_empty() {
                    runs.next(step, talk);
                }
            }
            "auto_compaction_end" => {
                // Without a result omp goes on to its next way of compacting.
                if line.read::<Compacted>().result.is_some() {
                    talk.compaction(step, line, false);
                }
            }
            "message_start" | "message_end" if self.ended_by_message(step, line) => {}
            _ => {
                if line.kind == "message_start" {
                    self.skilled(step, line);
                }
                self.0.talk.read(step, line, items::fill);
            }
        }
    }
}
