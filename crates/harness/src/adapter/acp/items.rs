//! Tool calls and plans, shown as items of the common model.

use super::Session;
use super::part::{Call, Change, StepState};
use super::wire::{ToolCall, ToolDiff};
use super::work;
use crate::adapter::diff::{Sides, alike, fragment, hunk};
use crate::adapter::{Event, ItemUpdate, Step};
use crate::model::text::{clean, cut_end, patch, short_id, visible};
use crate::model::{ChatFile, ChatFileChange, ChatItemBody, ChatOutput, ItemStatus};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[cfg(test)]
thread_local! {
    pub(super) static RESOLUTIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many calls are followed at once.
const MAX_CALLS: usize = 200;
/// The limit of a name in an item, kept for the saved name and title too.
const MAX_NAME: usize = 4 * 1024;

/// A call that is not over.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Held {
    /// The tool's, shortened.
    id: String,
    key: String,
    /// Empty for a call of a subagent.
    turn: String,
    /// The subagent whose call this is, its id shortened.
    child: Option<String>,
    /// Its line in the list of work, when it goes on after its turn.
    lasting: Option<String>,
    name: Option<String>,
    title: Option<String>,
    /// What was last shown, within the limits of an item and without output.
    body: Option<ChatItemBody>,
}

impl Held {
    fn is_command(&self) -> bool {
        matches!(self.body, Some(ChatItemBody::Command { .. }))
    }
}

impl Session {
    pub(super) fn call(&mut self, step: &mut Step, call: ToolCall) {
        let id = short_id(&call.id);
        let calls = &self.state.turns.calls;
        let at = calls
            .iter()
            .position(|held| held.id == id && held.child.is_none());
        let over = matches!(call.status.as_deref(), Some("completed" | "failed"));
        if at.is_none() && over && self.timer_over(step, &id) {
            return;
        }
        let held = match at {
            Some(at) => {
                // The end of a command an earlier turn left is not of the open one.
                let turn = self.state.turns.turn.as_deref();
                if turn == Some(self.state.turns.calls[at].turn.as_str()) {
                    self.close_shown_text(step);
                    // The model goes on after it: an end sign before this was not the end.
                    self.unsigned();
                }
                self.state.turns.calls.remove(at)
            }
            // What is not known is only new when the tool says so.
            None => {
                if !call.new || !self.content(step) {
                    return;
                }
                self.close_text(step);
                if self.state.turns.calls.len() >= MAX_CALLS {
                    return;
                }
                let (key, turn) = self.next_key();
                Held {
                    id,
                    key,
                    turn: turn.unwrap_or_default(),
                    ..Held::default()
                }
            }
        };
        let place = at.unwrap_or(self.state.turns.calls.len());
        if let Some(held) = self.tell_call(step, held, call) {
            self.state.turns.calls.insert(place, held);
        }
    }

    /// A call of the subagent `child`: it is of no turn and touches none.
    pub(super) fn child_call(&mut self, step: &mut Step, child: &str, call: ToolCall) {
        let id = short_id(&call.id);
        let mut calls = self.state.turns.calls.iter();
        let at = calls.position(|held| held.id == id && held.child.as_deref() == Some(child));
        let held = match at {
            Some(at) => self.state.turns.calls.remove(at),
            None => {
                if !call.new || self.state.turns.calls.len() >= MAX_CALLS {
                    return;
                }
                self.state.last_item += 1;
                let generation = self.state.open.generation;
                Held {
                    id,
                    key: format!("g{generation}-x{}", self.state.last_item),
                    child: Some(child.to_owned()),
                    ..Held::default()
                }
            }
        };
        let place = at.unwrap_or(self.state.turns.calls.len());
        if let Some(held) = self.tell_call(step, held, call) {
            self.state.turns.calls.insert(place, held);
        }
    }

    /// Tells what a line changes. Returns the call unless it is over.
    fn tell_call(&mut self, step: &mut Step, mut held: Held, call: ToolCall) -> Option<Held> {
        let cut = |text: &String| {
            let mut text = text.clone();
            cut_end(&mut text, MAX_NAME);
            text
        };
        held.name = call.name.as_ref().map(cut).or(held.name);
        held.title = call.title.as_ref().map(cut).or(held.title);
        if held.child.is_none()
            && let Some(name) = &held.name
            && let Some(input) = &call.input
            && let Some(lasting) = self.part.lasting(name, input)
        {
            held.lasting = Some(work::line(&lasting));
        }
        let status = call.status.as_deref().unwrap_or("in_progress");
        let completed = status == "completed";
        let over = completed || status == "failed";
        let input = call.input.as_ref();
        let given = input.is_some_and(|input| input.keys().any(|field| !self.part.idle(field)));
        // Still on its way: nothing to show yet.
        if status == "pending" && !given && held.body.is_none() && call.diffs.is_empty() {
            return Some(held);
        }
        let mut body = match self.chosen(&held, &call, given, completed) {
            Chosen::Before(body) => body,
            Chosen::New(new) => {
                let mut body = self.item_body(new);
                body.bound();
                body
            }
        };
        let changed = held.body.as_ref() != Some(&body);
        held.body = Some(body.clone());
        let mut status = if completed {
            ItemStatus::Done
        } else if over {
            ItemStatus::Failed
        } else {
            ItemStatus::Running
        };
        // A plan the tool did not take is a call like any other.
        if status == ItemStatus::Failed && matches!(body, ChatItemBody::Plan { .. }) {
            body = self.item_body(whole(
                held.name.as_deref(),
                held.title.as_deref(),
                call.input.as_ref(),
            ));
        }
        if over {
            status = self.finish(&mut body, &call, status);
            let output = call.output.as_ref().and_then(Value::as_object);
            self.state.quiet.hid |=
                held.child.is_none() && output.is_some_and(|output| self.part.hides(output));
        }
        if over && !completed {
            let ours = held.child.is_none();
            if self.call_refused(held.child.as_deref(), &held.id) {
                status = ItemStatus::Refused;
            } else if ours && self.stopping()
                || self.turn_refused() && self.state.turns.turn.as_deref() == Some(&held.turn)
            {
                status = ItemStatus::Stopped;
            }
        }
        if over {
            self.forget_refusal(held.child.as_deref(), &held.id);
        }
        let plan = matches!(body, ChatItemBody::Plan { .. });
        // A proposed plan may still fail. Retain the steps in Held for completion, but
        // neither a proposal nor a child session can replace the parent's current plan.
        if (!completed || held.child.is_some())
            && let ChatItemBody::Plan { steps, .. } = &mut body
        {
            *steps = None;
        }
        body.end(status);
        if over || changed {
            body.bound();
            step.events.push(Event::Item(ItemUpdate {
                key: held.key.clone(),
                turn: held.child.is_none().then(|| held.turn.clone()),
                open: !over && !plan,
                body,
            }));
        }
        (!over).then(|| {
            // Kept as it is while under way, to compare the next line with.
            if let Some(body) = &mut held.body {
                body.end(ItemStatus::Running);
            }
            held
        })
    }

    /// A call of this turn is not over, and does not go on after it. `past_commands`: those that
    /// still run do, too.
    pub(super) fn calls_in(&self, turn: &str, past_commands: bool) -> bool {
        let mut calls = self.state.turns.calls.iter();
        calls.any(|held| {
            let goes_on = held.lasting.is_some() || past_commands && held.is_command();
            held.turn == turn && !goes_on
        })
    }

    pub(super) fn has_command(&self) -> bool {
        self.state.turns.calls.iter().any(Held::is_command)
    }

    pub(super) fn child_calling(&self, child: &str) -> bool {
        self.state
            .turns
            .calls
            .iter()
            .any(|held| held.child.as_deref() == Some(child))
    }

    /// Closes the calls of a subagent that is over.
    pub(super) fn close_child_calls(&mut self, step: &mut Step, child: &str) {
        self.state.turns.calls.retain(|held| {
            if held.child.as_deref() != Some(child) {
                return true;
            }
            if !matches!(held.body, None | Some(ChatItemBody::Plan { .. })) {
                step.events.push(Event::Closed {
                    key: held.key.clone(),
                    status: ItemStatus::Stopped,
                });
            }
            false
        });
    }

    /// Forgets every call, and returns the keys of those whose item is open.
    pub(super) fn drain_calls(&mut self) -> Vec<String> {
        let calls = std::mem::take(&mut self.state.turns.calls).into_iter();
        // A plan is never open, and what was not shown has nothing to close.
        let open =
            calls.filter(|held| !matches!(held.body, None | Some(ChatItemBody::Plan { .. })));
        open.map(|held| held.key).collect()
    }

    /// The key of the item of the call `id`, when it has one.
    pub(super) fn key_of(&self, child: Option<&str>, id: &str) -> Option<String> {
        let calls = &self.state.turns.calls;
        let held = calls
            .iter()
            .find(|held| held.id == id && held.child.as_deref() == child)?;
        held.body.is_some().then(|| held.key.clone())
    }

    /// The first of these that fits.
    fn chosen(&self, held: &Held, call: &ToolCall, given: bool, completed: bool) -> Chosen {
        if !given
            && call.diffs.is_empty()
            && let Some(before) = &held.body
        {
            return Chosen::Before(before.clone());
        }
        let name = held.name.as_deref();
        // An earlier line may have shown the diff of the whole file.
        if completed
            && call.diffs.is_empty()
            && let Some(before @ ChatItemBody::Files { .. }) = &held.body
            && name.is_some_and(|name| self.shaped(name, call).is_some())
        {
            return Chosen::Before(before.clone());
        }
        Chosen::New(self.formed(name, held.title.as_deref(), call, completed))
    }

    pub(super) fn shaped(&self, name: &str, call: &ToolCall) -> Option<Call> {
        let empty = Map::new();
        self.part.shape(name, call.input.as_ref().unwrap_or(&empty))
    }

    /// What one line says the call does, without what an earlier one showed.
    pub(super) fn formed(
        &self,
        name: Option<&str>,
        title: Option<&str>,
        call: &ToolCall,
        completed: bool,
    ) -> Call {
        let diffs = &call.diffs;
        if !diffs.is_empty() && (completed || self.part.whole_diffs()) {
            return files(diffs, hunked);
        }
        if let Some(shaped) = name.and_then(|name| self.shaped(name, call)) {
            return shaped;
        }
        let empty = Map::new();
        let input = call.input.as_ref().unwrap_or(&empty);
        let open = &self.state.open;
        if let (Some(delegate), Some(name)) = (&open.delegate, name)
            && let Some(tool) = self.part.split_delegate(open, name, title)
        {
            return Call::Tool {
                server: Some(delegate.server.clone()),
                name: tool.into(),
                input: Value::Object(input.clone()),
            };
        }
        if name.is_none()
            && let Some(line) = input.get("command").and_then(Value::as_str)
        {
            return Call::Command {
                line: line.into(),
                folder: input.get("cwd").and_then(Value::as_str).map(str::to_owned),
            };
        }
        if !diffs.is_empty() {
            return files(diffs, fragment);
        }
        whole(name, title, call.input.as_ref())
    }

    /// The call as an item that is under way.
    pub(super) fn item_body(&self, call: Call) -> ChatItemBody {
        let status = ItemStatus::Running;
        match call {
            Call::Command { line, folder } => ChatItemBody::Command {
                command: visible(&line),
                folder: folder
                    .filter(|folder| !folder.is_empty())
                    .map(|folder| visible(&self.absolute(folder))),
                output: ChatOutput::default(),
                exit_code: None,
                status,
            },
            Call::Files(changes) => ChatItemBody::Files {
                files: self.files(changes, patch),
                more: 0,
                status,
            },
            Call::Tool {
                name,
                server,
                input,
            } => {
                let empty = input.is_null() || input.as_object().is_some_and(Map::is_empty);
                // Strings and numbers of a parsed input always serialize.
                let input = if empty {
                    String::new()
                } else {
                    serde_json::to_string_pretty(&input).unwrap_or_default()
                };
                ChatItemBody::Tool {
                    name: visible(&name),
                    server: server.map(|server| visible(&server)),
                    input: visible(&input),
                    output: ChatOutput::default(),
                    status,
                }
            }
            Call::Plan(steps) => plan_body(&steps, true),
        }
    }

    /// One for each path. A request writes its diffs out with `visible`, an item with `patch`.
    pub(super) fn files(&self, changes: Vec<Change>, diff: fn(&str) -> String) -> Vec<ChatFile> {
        let mut joined: Vec<Change> = Vec::new();
        for change in changes {
            let path = self.absolute(change.path);
            match joined.iter_mut().find(|file| file.path == path) {
                Some(file) => {
                    file.diff.push_str(&change.diff);
                    file.hidden |= change.hidden;
                }
                None => joined.push(Change { path, ..change }),
            }
        }
        let files = joined.into_iter().map(|change| ChatFile {
            path: visible(&change.path),
            change: change.kind,
            diff: diff(&change.diff),
            left_out: 0,
        });
        files.collect()
    }

    /// Relative to the conversation's folder. The tool reads `~` as the home folder.
    pub(super) fn absolute(&self, path: String) -> String {
        #[cfg(test)]
        RESOLUTIONS.set(RESOLUTIONS.get() + 1);
        if path.starts_with('~') {
            return path;
        }
        let folder = self
            .child_folder
            .as_ref()
            .unwrap_or(&self.state.open.folder);
        let joined = folder.join(&path);
        joined.to_str().map(str::to_owned).unwrap_or(path)
    }

    /// Adds what only the last line says, and returns the status it ends with.
    fn finish(&self, body: &mut ChatItemBody, call: &ToolCall, status: ItemStatus) -> ItemStatus {
        let raw = call.output.as_ref();
        let said = if call.said.is_empty() {
            raw.and_then(Value::as_str).unwrap_or_default().to_owned()
        } else {
            call.said.join("\n")
        };
        match body {
            ChatItemBody::Command {
                output, exit_code, ..
            } => {
                output.text = clean(&self.part.output(said));
                *exit_code = raw
                    .and_then(Value::as_object)
                    .and_then(|raw| self.part.exit(raw));
                if exit_code.is_some_and(|code| code != 0) {
                    return ItemStatus::Failed;
                }
            }
            ChatItemBody::Tool { output, .. } => output.text = clean(&said),
            ChatItemBody::Files { files, .. } => {
                if status == ItemStatus::Done
                    && self.part.created(&said)
                    && let Some(file) = files.first_mut()
                {
                    file.change = ChatFileChange::Add;
                }
            }
            _ => {}
        }
        status
    }

    /// The plan of the protocol, one for each turn.
    pub(super) fn plan(&mut self, step: &mut Step, steps: &[(String, StepState)], intact: bool) {
        if !self.content(step) {
            return;
        }
        self.past_trouble(step);
        let turn = self.state.turns.turn.clone();
        let body = plan_body(steps, intact);
        step.events.push(Event::Item(ItemUpdate {
            key: format!("{}/plan", turn.as_deref().unwrap_or_default()),
            turn,
            open: false,
            body,
        }));
    }

    /// Closes the calls a turn leaves. A command that runs may outlive its turn, and ends later;
    /// what goes on in the list of work does so there. Only a cancel ends both: a tool goes on
    /// with them after an answer, a failure and a refusal.
    pub(super) fn end_calls(&mut self, step: &mut Step, cancelled: bool) {
        let mut timers = Vec::new();
        for held in std::mem::take(&mut self.state.turns.calls) {
            let refused = self.call_refused(held.child.as_deref(), &held.id);
            let goes_on = !cancelled && !refused;
            if held.child.is_some() || goes_on && held.lasting.is_none() && held.is_command() {
                self.state.turns.calls.push(held);
                continue;
            }
            let status = match held.lasting {
                Some(line) if goes_on => {
                    timers.push((held.id, line, held.turn));
                    ItemStatus::Done
                }
                _ if refused => ItemStatus::Refused,
                _ => ItemStatus::Stopped,
            };
            // A plan is never open, and what was not shown has nothing to close.
            if !matches!(held.body, None | Some(ChatItemBody::Plan { .. })) {
                step.events.push(Event::Closed {
                    key: held.key,
                    status,
                });
            }
        }
        self.keep_timers(step, timers);
    }
}

enum Chosen {
    /// The body of an earlier line, as it was shown.
    Before(ChatItemBody),
    New(Call),
}

/// The call with its whole input, under the name or else the title.
fn whole(name: Option<&str>, title: Option<&str>, input: Option<&Map<String, Value>>) -> Call {
    Call::Tool {
        name: name.or(title).unwrap_or_default().into(),
        server: None,
        input: Value::Object(input.cloned().unwrap_or_default()),
    }
}

fn hunked(old: &str, new: &str) -> Sides {
    Sides {
        diff: hunk(old, new),
        hidden: alike(old, new, &[old, new].map(visible)),
    }
}

fn files(diffs: &[ToolDiff], sides: fn(&str, &str) -> Sides) -> Call {
    let changes = diffs.iter().map(|changed| {
        let old = changed.old.as_deref();
        let Sides { diff, hidden } = sides(old.unwrap_or_default(), &changed.new);
        Change {
            path: changed.path.clone(),
            kind: match old {
                Some(_) => ChatFileChange::Edit,
                None => ChatFileChange::Add,
            },
            diff,
            hidden,
        }
    });
    Call::Files(changes.collect())
}

fn plan_body(steps: &[(String, StepState)], intact: bool) -> ChatItemBody {
    ChatItemBody::from_plan(
        steps.iter().map(|(text, state)| (text.as_str(), state.0)),
        intact,
    )
}
