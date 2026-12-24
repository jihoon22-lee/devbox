//! Instructions and the runs that answer them: the part of the turns that is omp's own.

use super::skill::Skills;
use super::{Session, State, form, items, stop};
use crate::adapter::rpc::asked::Asked;
use crate::adapter::rpc::items::ToolLine;
use crate::adapter::rpc::pipe::{After, Pipe, Why, number};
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
pub(super) fn turned_down(instruction: String, error: &str) -> Event {
    if error.contains(BUSY) {
        Event::Returned { instruction }
    } else {
        Event::Refused {
            instruction,
            message: message(error),
        }
    }
}

/// How many written instructions are kept to know their messages by.
const KEPT: usize = 32;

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
    /// Lines were lost since the last turn ended.
    pub lossy: bool,
    /// Lines have been lost: the end of a run no longer says what it took, and what omp had may
    /// still come.
    pub doubt: bool,
    /// The instruction that is taken to have started the open turn, its answer still to come.
    pub held: Option<Taken>,
    /// What was written and the hash of its text: after lost lines its message names it.
    pub sent: Vec<(String, String)>,
    /// Instructions said `Accepted` before the response of their command, and whether no turn
    /// was open then.
    pub told: BTreeMap<String, bool>,
    pub skills: Skills,
    /// The error the last turn ended with: it is not told again.
    failed: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Taken {
    pub number: u64,
    pub instruction: String,
}

impl Runs {
    /// Keeps the latest ones only: a message of an older one is not to come.
    fn wrote(&mut self, instruction: &str, hash: String) {
        if self.sent.len() == KEPT {
            self.sent.remove(0);
        }
        self.sent.push((instruction.to_owned(), hash));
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
        // After lost lines only a line that names it says that this run is its own.
        if !told && self.doubt {
            return self.hold(step, talk, taken);
        }
        let first = (!told).then_some(taken.instruction);
        talk.start(step, TurnBy::User, false, first);
    }

    /// Ends the open turn, asks for the numbers, and opens the next turn when omp is running
    /// already: the end of a run can be said after the start of the next.
    pub fn over(&mut self, step: &mut Step, pipe: &mut Pipe, talk: &mut Talk, how: TurnEnd) {
        self.failed = match &how {
            TurnEnd::Failed { message, .. } => Some(message.clone()),
            _ => None,
        };
        self.unheld(step, pipe, talk);
        talk.end(step, how);
        self.after(step, pipe, talk);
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
    #[serde(rename = "agentInvoked", deserialize_with = "odd")]
    agent_invoked: Option<bool>,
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
        self.0.runs.skills.sent(&instruction, &text(content));
        let hash = sha256_hex(text(content).as_bytes());
        self.0.runs.wrote(&instruction, hash);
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
        let invoked = line.read::<Accepting>().data.agent_invoked;
        let runs = error.is_none() && invoked != Some(false);
        self.0.runs.skills.answered(&instruction, number, runs);
        let held = self.held_is(step, number, error, invoked);
        if held {
            return;
        }
        let told = self.0.runs.told.contains_key(&instruction);
        if let Some(error) = error {
            if told {
                // It has printed something, so it did arrive.
                self.0.runs.told.remove(&instruction);
                self.warn(step, error);
                self.handled(step, instruction);
            } else {
                step.events.push(turned_down(instruction, error));
            }
        } else if invoked == Some(false) {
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
        self.0.runs.skills.sent(&instruction, &text);
        let hash = sha256_hex(text.as_bytes());
        self.0.runs.wrote(&instruction, hash);
        let id = instruction.clone();
        let why = Why::Steer {
            instruction,
            command: command(content),
        };
        let fields = json!({"message": text, "streamingBehavior": "steer"});
        let number = self.0.pipe.ask(step, why, "prompt", fields);
        self.0.talk.handed.numbered(&id, number);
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
        let invoked = line.read::<Accepting>().data.agent_invoked;
        let runs = error.is_none() && invoked != Some(false);
        self.0.runs.skills.answered(&instruction, number, runs);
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
        if let Some(error) = error {
            let Some(between) = told else {
                return step.events.push(turned_down(instruction, error));
            };
            self.0.runs.told.remove(&instruction);
            self.warn(step, error);
            if between {
                self.handled(step, instruction);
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
                self.handled(step, instruction);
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
        self.handled(step, instruction);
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
        // It names its instruction, also when the response of that command is lost.
        // Not one that has had its end already.
        let unanswered = match self.0.pipe.named(number) {
            Some(Why::Prompt { instruction, .. }) => {
                Some(instruction).filter(|one| !self.0.runs.told.contains_key(one))
            }
            Some(Why::Steer { instruction, .. }) => {
                Some(instruction).filter(|one| self.0.talk.handed.forget(one))
            }
            _ => None,
        };
        let runs = &mut self.0.runs;
        runs.skills.over(number);
        let mut held = runs.held.take_if(|held| held.number == number);
        if said.status == "error" && said.agent_invoked == Some(false) {
            let held = held.take().map(|held| held.instruction);
            if held.is_some() {
                runs.prompt = None;
            }
            if let Some(instruction) = held.or_else(|| unanswered.clone()) {
                let event = turned_down(instruction, &said.error.message);
                return step.events.push(event);
            }
        }
        if said.status == "completed"
            && let Some(held) = held.take()
        {
            let instruction = held.instruction;
            step.events.push(Event::Accepted { instruction });
        } else if let Some(held) = held {
            runs.held = Some(held);
        } else if let Some(instruction) = unanswered
            && !runs.waiting.iter().any(|taken| taken.number == number)
        {
            runs.waiting.push(Taken {
                number,
                instruction,
            });
        }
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
            // The model took part, and the end of its run may be among the lost lines.
            "aborted" | "error" if !told && runs.doubt && said.agent_invoked == Some(true) => {
                self.0.talk.unsure(step, vec![instruction.clone()]);
                self.handled(step, instruction);
            }
            // Dropped before it reached the model.
            "aborted" if !told => step.events.push(Event::Returned { instruction }),
            "error" if !told => step.events.push(Event::Refused {
                instruction,
                message: text(),
            }),
            status => {
                // The run it went into may have ended with this error.
                if status == "error" && self.0.runs.failed != Some(text()) {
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
        self.0
            .runs
            .held
            .take_if(|held| held.instruction == instruction);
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
                if own && line.read::<Ended>().yielded {
                    if runs.prompt.is_none() {
                        let how = stop::yielded(talk);
                        runs.over(step, &mut self.0.pipe, talk, how);
                    } else if runs.lossy {
                        // It may be the end of a later run, the turn's own having been lost.
                        self.ask_state(step, After::Lost);
                    }
                }
            }
            "prompt_result" => self.resulted(step, line.read()),
            "extension_ui_request" => self.asked(step, &Asked::of(line)),
            "command_output" => self.printed(step, &line.read::<Printed>().text),
            "tool_execution_start" => {
                let call = ToolLine::of(line);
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
            // A message of ours is not drawn again: the actor has drawn it.
            "message_start" if self.own_said(step, line) => {}
            _ => {
                if line.kind == "message_start" {
                    self.skilled(step, line);
                }
                self.0.talk.read(step, line, items::fill);
            }
        }
    }
}
