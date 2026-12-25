//! `check_contract`, which every adapter's tests run their traces through. Its own tests and
//! those of `Writes` are beside it.

mod answers;
mod guide;
mod told;
mod traces;
mod writes;

use crate::adapter::*;
use crate::model::text::visible;
use crate::model::*;
use std::collections::HashMap;

/// Where a trace broke a promise, and which one.
#[derive(Debug, PartialEq)]
pub(crate) struct Broken {
    pub step: usize,
    pub rule: &'static str,
}

/// Holds one generation of an adapter to its promises. The trace is every input it got with the
/// step it answered, from `Started` on.
pub(crate) fn check_contract(trace: &[(Input<'_>, Step)]) -> Result<(), Broken> {
    let mut contract = Contract::default();
    for (input, step) in trace {
        contract.see(input, step)?;
    }
    contract.finish()
}

#[derive(Default)]
struct Instruction {
    id: String,
    steer: bool,
    waiting: bool,
    ended: bool,
    /// Accepted and still without its `TurnStarted` or `Finished`.
    owes_turn: bool,
    has_turn: bool,
    finished: bool,
    /// Refused or returned.
    dropped: bool,
    /// An item of an answer came while it was neither accepted nor waiting.
    answered: bool,
    /// Not ended when lines went missing: the order of its `Accepted` is not promised, and a
    /// turn taken for its answer may not have been it.
    lost: bool,
    /// The one extra turn that allows has been used.
    turned_again: bool,
}

struct Seen {
    open: bool,
    turn: Option<String>,
    command: bool,
    request: bool,
}

fn all_written_out<'a>(texts: impl IntoIterator<Item = &'a str>) -> Rule {
    let kept = texts.into_iter().all(|text| visible(text) == text);
    hold(kept, "what a tool did is written out")
}

/// The texts of an item that have to have been through [`visible`].
fn written_out(body: &ChatItemBody) -> Vec<&str> {
    let mut texts = Vec::new();
    match body {
        ChatItemBody::Command {
            command, folder, ..
        } => {
            texts.push(command.as_str());
            texts.extend(folder.as_deref());
        }
        ChatItemBody::Files { files, .. } => paths(files, &mut texts),
        ChatItemBody::Tool {
            name,
            server,
            input,
            ..
        } => {
            texts.extend([name.as_str(), input.as_str()]);
            texts.extend(server.as_deref());
        }
        ChatItemBody::Answer { questions, .. } => labels(questions, &mut texts),
        ChatItemBody::Request(request) => match &request.ask {
            ChatAsk::Permission {
                subject,
                folder,
                files,
                reason,
                ..
            } => {
                texts.push(subject.as_str());
                texts.extend(folder.as_deref());
                texts.extend(reason.as_deref());
                paths(files, &mut texts);
                texts.extend(files.iter().map(|file| file.diff.as_str()));
            }
            ChatAsk::Question {
                asker,
                text,
                fields,
            } => {
                texts.extend(asker.as_deref());
                texts.push(text.as_str());
                labels(fields, &mut texts);
                let options = fields.iter().flat_map(|field| &field.options);
                texts.extend(options.filter_map(|option| option.description.as_deref()));
            }
        },
        _ => {}
    }
    if let ChatItemBody::Request(request) = body {
        texts.extend(request.options.iter().map(|own| own.label.as_str()));
    }
    texts
}

fn paths<'a>(files: &'a [ChatFile], texts: &mut Vec<&'a str>) {
    for file in files {
        texts.push(&file.path);
        if let ChatFileChange::Move { to } = &file.change {
            texts.push(to);
        }
    }
}

/// The labels of fields and of what can be picked. An option's value goes back to the tool.
fn labels<'a>(fields: &'a [ChatField], texts: &mut Vec<&'a str>) {
    for field in fields {
        texts.push(&field.label);
        texts.extend(field.options.iter().map(|option| option.label.as_str()));
    }
}

/// [`check_contract`] for a test that sees its steps one at a time.
#[derive(Default)]
pub(crate) struct Contract {
    steps: usize,
    ended: bool,
    closed: bool,
    /// `Some(true)` after `Opened`, `Some(false)` after `OpenFailed`.
    opened: Option<bool>,
    waited: bool,
    turn: Option<String>,
    tool_turn: bool,
    ended_turns: Vec<String>,
    instructions: Vec<Instruction>,
    /// Given while a turn was open: what follows from them is not checked, and each explains
    /// at most one user turn.
    uncounted: Vec<(String, bool)>,
    items: HashMap<String, Seen>,
    answers: Vec<String>,
    /// The user has answered a request in this generation.
    user_answered: bool,
    /// The `Set` that has not finished: its key and the value asked for.
    set: Option<(SettingKey, Option<String>)>,
    compacts: u32,
    last_write: u64,
}

type Rule = Result<(), &'static str>;

fn hold(kept: bool, rule: &'static str) -> Rule {
    if kept { Ok(()) } else { Err(rule) }
}

impl Contract {
    pub fn see(&mut self, input: &Input<'_>, step: &Step) -> Result<(), Broken> {
        let at = self.steps;
        self.steps += 1;
        self.check(at, input, step)
            .map_err(|rule| Broken { step: at, rule })
    }

    fn check(&mut self, at: usize, input: &Input<'_>, step: &Step) -> Rule {
        hold(
            matches!(input, Input::Started) == (at == 0),
            "Started is the first input and only that",
        )?;
        match input {
            Input::Do(Command::Instruct { id, .. } | Command::Steer { id, .. }) => {
                hold(
                    !self.closed || step.writes.is_empty(),
                    "no instruction is written after Close",
                )?;
                let steer = matches!(input, Input::Do(Command::Steer { .. }));
                // An actor only instructs between turns, so anything else is not counted.
                if steer || self.turn.is_none() {
                    self.instructions.push(Instruction {
                        id: id.clone(),
                        steer,
                        ..Default::default()
                    });
                } else {
                    self.uncounted.push((id.clone(), false));
                }
            }
            Input::Do(Command::Answer { request, .. }) => {
                // Dropped: an answer to a closed request, and a second one while one waits.
                let open = self.items.get(request).is_none_or(|item| item.open);
                if open && !self.answers.contains(request) {
                    self.answers.push(request.clone());
                    self.user_answered = true;
                } else {
                    hold(*step == Step::default(), "a late answer is dropped")?;
                }
            }
            Input::Do(Command::Set { key, value }) => {
                hold(self.set.is_none(), "one Set is given at a time")?;
                self.set = Some((*key, value.clone()));
            }
            Input::Do(Command::Compact) => self.compacts += 1,
            Input::Close => self.closed = true,
            Input::Lost
            | Input::TooLong {
                stream: Stream::Out,
            } => {
                for instruction in self.instructions.iter_mut().filter(|i| !i.ended) {
                    instruction.lost = true;
                }
            }
            Input::Ended { .. } => {
                self.ended = true;
                if self.opened.is_none() {
                    // A tool may end with words that say why: signed out, or no such conversation.
                    use OpenFailure::{Gone, SignIn, Tool};
                    let failed =
                        |e: &Event| matches!(e, Event::OpenFailed(Tool { .. } | SignIn | Gone));
                    hold(
                        step.events.iter().any(failed),
                        "Ended before Opened is OpenFailed(Tool, SignIn or Gone)",
                    )?;
                } else {
                    hold(step.events.is_empty(), "Ended after Opened has no events")?;
                }
            }
            _ => {}
        }
        for write in &step.writes {
            hold(write.id > self.last_write, "write ids go up from 1")?;
            self.last_write = write.id;
        }
        for event in &step.events {
            self.event(event)?;
        }
        for turn in std::mem::take(&mut self.ended_turns) {
            let left = |item: &Seen| {
                item.open && !item.command && !item.request && item.turn.as_ref() == Some(&turn)
            };
            hold(
                !self.items.values().any(left),
                "a turn's items are closed when it ends",
            )?;
        }
        if step.process.is_some() && !self.closed {
            let open = self.turn.is_some() || self.items.values().any(|item| item.open);
            hold(
                !open,
                "a tool that is ended without Close leaves nothing open",
            )?;
        }
        Ok(())
    }

    fn instruction(&mut self, id: &str) -> &mut Instruction {
        let at = self.instructions.iter().position(|i| i.id == id);
        // Not given here: one of `Open::unsettled`.
        let at = at.unwrap_or_else(|| {
            let id = id.to_owned();
            self.instructions.push(Instruction {
                id,
                steer: true,
                has_turn: true,
                ..Default::default()
            });
            self.instructions.len() - 1
        });
        &mut self.instructions[at]
    }

    fn end(&mut self, id: &str) -> Result<&mut Instruction, &'static str> {
        let instruction = self.instruction(id);
        hold(!instruction.ended, "an instruction ends only once")?;
        instruction.ended = true;
        Ok(instruction)
    }

    fn event(&mut self, event: &Event) -> Rule {
        if matches!(
            event,
            Event::TurnStarted { .. }
                | Event::TurnEnded { .. }
                | Event::Waiting { .. }
                | Event::Unconfirmed { .. }
                | Event::Accepted { .. }
                | Event::Refused { .. }
                | Event::Returned { .. }
                | Event::Finished { .. }
        ) {
            hold(
                self.opened == Some(true),
                "no turn or instruction before Opened",
            )?;
        }
        if let Event::Waiting { instruction }
        | Event::Unconfirmed { instruction }
        | Event::Accepted { instruction }
        | Event::Refused { instruction, .. }
        | Event::Returned { instruction }
        | Event::Finished { instruction } = event
            && let Some((_, used)) = self.uncounted.iter_mut().find(|(id, _)| id == instruction)
        {
            *used |= !matches!(event, Event::Waiting { .. } | Event::Accepted { .. });
            return Ok(());
        }
        match event {
            Event::Opened { .. } | Event::OpenFailed(_) => {
                hold(
                    self.opened.is_none(),
                    "Opened or OpenFailed comes exactly once",
                )?;
                self.opened = Some(matches!(event, Event::Opened { .. }));
            }
            Event::OpenWaits => {
                hold(
                    self.opened.is_none() && !self.waited,
                    "OpenWaits comes at most once, before Opened or OpenFailed",
                )?;
                self.waited = true;
            }
            Event::TurnStarted { turn, by, quiet } => {
                hold(self.turn.is_none(), "one turn is open at a time")?;
                self.turn = Some(turn.clone());
                self.tool_turn = *by == TurnBy::Tool;
                if *quiet && self.compacts > 0 {
                    self.compacts -= 1;
                } else if *by == TurnBy::User {
                    let next = |want: fn(&Instruction) -> bool| {
                        self.instructions
                            .iter()
                            .position(|i| !i.has_turn && want(i))
                    };
                    let at = next(|i| i.owes_turn)
                        .or_else(|| next(|i| !i.ended && !i.steer))
                        .or_else(|| next(|i| !i.ended));
                    if let Some(at) = at {
                        self.instructions[at].has_turn = true;
                        self.instructions[at].owes_turn = false;
                    } else if let Some(again) = self
                        .instructions
                        .iter_mut()
                        .find(|i| i.lost && !i.ended && !i.turned_again)
                    {
                        again.turned_again = true;
                    } else {
                        let unused = self.uncounted.iter_mut().find(|(_, used)| !used);
                        unused.ok_or("a user turn answers an instruction")?.1 = true;
                    }
                }
            }
            Event::TurnEnded { turn, end } => {
                hold(self.turn.as_ref() == Some(turn), "only the open turn ends")?;
                self.turn = None;
                self.tool_turn = false;
                if *end == TurnEnd::Quiet {
                    let busy = |item: &Seen| item.open && item.turn.as_ref() == Some(turn);
                    hold(
                        !self.items.values().any(busy),
                        "no Quiet over an open request or item",
                    )?;
                }
                self.ended_turns.push(turn.clone());
            }
            Event::Waiting { instruction } => {
                let instruction = self.instruction(instruction);
                hold(!instruction.ended, "no Waiting after the end")?;
                instruction.waiting = true;
            }
            Event::Accepted { instruction } => {
                let between = self.turn.is_none();
                let instruction = self.end(instruction)?;
                hold(
                    instruction.steer
                        || instruction.waiting
                        || instruction.lost
                        || !instruction.answered,
                    "Accepted comes before the first item of the answer",
                )?;
                instruction.owes_turn = (!instruction.steer || between) && !instruction.has_turn;
            }
            Event::Unconfirmed { instruction } => {
                self.end(instruction)?;
            }
            Event::Refused { instruction, .. } | Event::Returned { instruction } => {
                let instruction = self.end(instruction)?;
                hold(!instruction.finished, "an instruction ends only once")?;
                instruction.dropped = true;
            }
            Event::Finished { instruction } => {
                let instruction = self.instruction(instruction);
                hold(
                    !instruction.dropped,
                    "no Finished for an instruction that was refused or returned",
                )?;
                hold(
                    !instruction.has_turn,
                    "one turn or Finished for an instruction",
                )?;
                instruction.has_turn = true;
                instruction.finished = true;
                instruction.owes_turn = false;
            }
            Event::Item(update) => self.item(update)?,
            Event::Append { key, .. } => {
                let open = self.items.get(key).is_some_and(|item| item.open);
                hold(open, "Append only to an open item")?;
            }
            Event::Closed { key, .. } => {
                if let Some(item) = self.items.get_mut(key) {
                    item.open = false;
                }
            }
            Event::RequestClosed { request } => {
                if let Some(at) = self.answers.iter().position(|a| a == request) {
                    self.answers.remove(at);
                }
                if let Some(item) = self.items.get_mut(request) {
                    item.open = false;
                }
            }
            Event::AnswerFailed { request } => {
                let at = self.answers.iter().position(|a| a == request);
                self.answers
                    .remove(at.ok_or("AnswerFailed only for an Answer")?);
            }
            Event::Reported(said) => {
                let settled = |(key, asked): &(SettingKey, Option<String>)| {
                    said.settles(*key, asked.as_deref())
                };
                if self.set.as_ref().is_some_and(settled) {
                    self.set = None;
                }
            }
            Event::SettingRefused { key, .. } => {
                let asked = self.set.take().is_some_and(|(set, _)| set == *key);
                hold(asked, "SettingRefused only for a Set")?;
            }
            Event::Chose { .. } => {
                hold(self.user_answered, "a setting is chosen only by an answer")?;
            }
            Event::Work(Some(work)) => {
                all_written_out(work.iter().map(|work| work.command.as_str()))?;
            }
            Event::CompactFailed { .. } => {
                self.compacts = self
                    .compacts
                    .checked_sub(1)
                    .ok_or("CompactFailed only for a Compact")?;
            }
            _ => {}
        }
        Ok(())
    }

    fn item(&mut self, update: &ItemUpdate) -> Rule {
        all_written_out(written_out(&update.body))?;
        match &update.body {
            ChatItemBody::Notice { code, .. } => {
                use NoticeCode::{RequestLost, Retrying, Tool, UnknownRequest};
                let ours = matches!(code, Tool | UnknownRequest | Retrying | RequestLost);
                hold(ours, "this notice is the actor's to write")?;
            }
            ChatItemBody::User { instruction, .. } => {
                hold(
                    instruction.is_none(),
                    "an adapter reports only what others said",
                )?;
            }
            ChatItemBody::Preparation { .. } => return Err("Preparation is the actor's to write"),
            ChatItemBody::Request(request) => {
                hold(request.id == update.key, "a request's key is its id")?;
                let waiting = update.open && request.state == RequestState::Open;
                hold(waiting, "a request is an open Request item")?;
            }
            _ => {}
        }
        let answers = matches!(
            update.body,
            ChatItemBody::Answer { .. }
                | ChatItemBody::Thinking { .. }
                | ChatItemBody::Command { .. }
                | ChatItemBody::Files { .. }
                | ChatItemBody::Tool { .. }
        );
        // A subagent works on while an instruction waits, and its items have no turn.
        let answers = answers && update.turn.is_some() && !self.tool_turn;
        if answers && !self.items.contains_key(&update.key) {
            for instruction in &mut self.instructions {
                instruction.answered |= !instruction.ended && !instruction.waiting;
            }
        }
        let seen = Seen {
            open: update.open,
            turn: update.turn.clone(),
            command: matches!(update.body, ChatItemBody::Command { .. }),
            request: matches!(update.body, ChatItemBody::Request(_)),
        };
        self.items.insert(update.key.clone(), seen);
        Ok(())
    }

    /// What is still owed at the end of a trace. A tool that ended owes nothing more: the actor
    /// closes what is left.
    pub fn finish(&self) -> Result<(), Broken> {
        let owed = || -> Rule {
            hold(
                self.opened.is_some(),
                "Opened or OpenFailed comes exactly once",
            )?;
            if self.ended {
                return Ok(());
            }
            hold(self.turn.is_none(), "every turn ends")?;
            let owes = self.instructions.iter().any(|i| i.owes_turn);
            hold(!owes, "an accepted instruction has a turn or Finished")?;
            hold(self.answers.is_empty(), "every Answer finishes")?;
            hold(self.set.is_none(), "every Set finishes")?;
            hold(self.compacts == 0, "every Compact finishes")
        };
        owed().map_err(|rule| Broken {
            step: self.steps.saturating_sub(1),
            rule,
        })
    }
}
