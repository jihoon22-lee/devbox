//! Work that goes on after the tool has answered its call: omp says the rest of it in updates of
//! the same call, also after the turn has ended. And how the user ends it.

use super::{Session, items};
use crate::adapter::rpc::items::{Call, ToolResult};
use crate::adapter::rpc::pipe::Why;
use crate::adapter::rpc::wire::{Line, odd, said};
use crate::adapter::{ChatWork, Event, Step};
use crate::model::text::{short_id, visible};
use crate::model::{ChatItemBody, ItemStatus};
use serde::{Deserialize, Serialize};
use serde_json::json;
use serde_json::value::RawValue;

/// `details` of a result: what goes on of its call.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Details {
    #[serde(rename = "async", deserialize_with = "odd")]
    work: Async,
    /// The subagents of a `task`.
    #[serde(deserialize_with = "odd")]
    progress: Vec<Progress>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Async {
    #[serde(deserialize_with = "odd")]
    state: String,
    #[serde(deserialize_with = "odd")]
    job_id: String,
    #[serde(deserialize_with = "odd")]
    job_ids: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Progress {
    #[serde(deserialize_with = "odd")]
    id: String,
    #[serde(deserialize_with = "odd")]
    status: String,
}

impl Details {
    fn of(result: &ToolResult) -> Self {
        let raw = result.details.as_deref().map(RawValue::get);
        raw.filter(|raw| raw.starts_with('{'))
            .and_then(|raw| serde_json::from_str(raw).ok())
            .unwrap_or_default()
    }

    /// Every id of work the result names.
    fn ids(&self) -> Vec<String> {
        let mut ids = self.work.job_ids.clone();
        if ids.is_empty() {
            ids.push(self.work.job_id.clone());
        }
        ids.retain(|id| !id.is_empty());
        ids
    }

    /// Those of them that have not ended.
    fn running(&self) -> Vec<String> {
        let ended = |id: &String| {
            let mut said = self.progress.iter();
            said.any(|p| &p.id == id && !matches!(p.status.as_str(), "pending" | "running"))
        };
        let mut ids = self.ids();
        ids.retain(|id| !ended(id));
        ids
    }
}

/// As much as an item shows of an output.
const MAX_TEXT: usize = 64 * 1024;

/// Calls that go on after the tool has answered them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Jobs(Vec<Job>);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Job {
    /// The ids of its work that still runs.
    left: Vec<String>,
    /// Every id this call has started.
    all: Vec<String>,
    /// `short_id(toolCallId)`.
    id: String,
    call: Call,
    /// The call ended with an error: its item never becomes done.
    failed: bool,
    /// What the item of a `task` says, at most `MAX_TEXT` bytes: what its work says at its end
    /// goes below it.
    text: String,
}

impl Job {
    fn command(&self) -> bool {
        matches!(self.call.body, Some(ChatItemBody::Command { .. }))
    }

    /// The status of the item when its work says `status`.
    fn ended(&self, status: ItemStatus) -> ItemStatus {
        match status {
            ItemStatus::Done if self.failed => ItemStatus::Failed,
            status => status,
        }
    }

    /// Closes the item with what its work said last.
    fn finish(&self, step: &mut Step, last: &ToolResult, status: ItemStatus) {
        let mut text = self.text.clone();
        if !text.is_empty() && !last.text.is_empty() {
            text.push('\n');
        }
        text.push_str(&last.text);
        let result = ToolResult {
            text,
            details: last.details.clone(),
            structured_content: None,
        };
        let status = self.ended(status);
        self.call.finish(step, &result, status, items::fill);
    }

    fn work(&self, id: &str) -> ChatWork {
        let process = self.call.name == "bash";
        let command = match &self.call.body {
            Some(ChatItemBody::Command { command, .. }) if process => command.clone(),
            _ => visible(&format!("{} · {id}", self.call.name)),
        };
        ChatWork {
            id: id.to_owned(),
            command,
            turn: self.call.turn.clone(),
            process,
            can_cancel: None,
            subagent: self.call.name == "task",
        }
    }
}

impl Jobs {
    fn list(&self) -> Vec<ChatWork> {
        let all = self.0.iter();
        all.flat_map(|job| job.left.iter().map(|id| job.work(id)))
            .collect()
    }

    /// Tells the list when it is not what it was.
    fn changed(&self, step: &mut Step, before: Vec<ChatWork>) {
        let now = self.list();
        if now != before {
            step.events.push(Event::Work(Some(now)));
        }
    }

    /// Whether a command of this turn goes on in the background.
    pub fn holds(&self, turn: &str) -> bool {
        let of_turn = |job: &Job| job.command() && job.call.turn.as_deref() == Some(turn);
        self.0.iter().any(of_turn)
    }

    /// The conversation is left: what goes on is not followed any more.
    pub fn close(&mut self, step: &mut Step) {
        let before = self.list();
        for job in self.0.drain(..).filter(Job::command) {
            let status = ItemStatus::Stopped;
            let key = job.call.key;
            step.events.push(Event::Closed { key, status });
        }
        self.changed(step, before);
    }

    /// The kept call with this `short_id(toolCallId)`.
    pub fn call(&self, id: &str) -> Option<&Call> {
        let job = self.0.iter().rfind(|job| job.id == id)?;
        Some(&job.call)
    }

    /// Keeps a call whose result says that it goes on. Gives it back when it does not.
    pub fn keep(
        &mut self,
        step: &mut Step,
        id: &str,
        call: Call,
        result: &ToolResult,
        failed: bool,
    ) -> Option<Call> {
        let details = Details::of(result);
        let left = details.running();
        if details.work.state != "running" || left.is_empty() {
            return Some(call);
        }
        let before = self.list();
        let mut text = String::new();
        if call.name == "task" {
            text.clone_from(&result.text);
            text.truncate(text.floor_char_boundary(MAX_TEXT));
        }
        let job = Job {
            left,
            all: details.ids(),
            id: id.to_owned(),
            call,
            failed,
            text,
        };
        // A command stays open. What the result says here is said to the model.
        if !job.command() {
            let status = job.ended(ItemStatus::Done);
            job.call.finish(step, result, status, items::fill);
        }
        self.0.push(job);
        self.changed(step, before);
        None
    }

    /// What the tool says about work that is kept. False when it is about none of it.
    pub fn told(&mut self, step: &mut Step, result: &ToolResult) -> bool {
        let details = Details::of(result);
        let ids = details.ids();
        let about = |job: &Job| ids.iter().any(|id| job.all.contains(id));
        let Some(at) = self.0.iter().position(about) else {
            return false;
        };
        let before = self.list();
        let ended = match details.work.state.as_str() {
            "completed" => Some(ItemStatus::Done),
            "failed" => Some(ItemStatus::Failed),
            "cancelled" => Some(ItemStatus::Stopped),
            _ => None,
        };
        if let Some(status) = ended {
            let job = self.0.remove(at);
            job.finish(step, result, status);
        } else {
            let running = details.running();
            let job = &mut self.0[at];
            // Work that has left the list never comes back.
            job.left.retain(|id| running.contains(id));
            if job.command() {
                job.call.grow(step, &result.text);
            }
        }
        self.changed(step, before);
        true
    }

    /// One piece of work has ended and its last line did not come.
    pub fn gone(&mut self, step: &mut Step, work: &str, status: ItemStatus) {
        let Some(at) = self.at(work) else {
            return;
        };
        let before = self.list();
        self.0[at].left.retain(|id| id != work);
        if self.0[at].left.is_empty() {
            let job = self.0.remove(at);
            if job.command() {
                let key = job.call.key;
                step.events.push(Event::Closed { key, status });
            }
        }
        self.changed(step, before);
    }

    fn at(&self, work: &str) -> Option<usize> {
        let has = |job: &Job| job.left.iter().any(|id| id == work);
        self.0.iter().position(has)
    }

    pub fn has(&self, work: &str) -> bool {
        self.at(work).is_some()
    }
}

/// The report of background work that has ended, said to the model.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Report {
    #[serde(deserialize_with = "odd")]
    jobs: Vec<Reported>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Reported {
    #[serde(deserialize_with = "odd")]
    job_id: String,
    #[serde(deserialize_with = "odd")]
    status: String,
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
    #[serde(deserialize_with = "odd")]
    details: Option<Box<RawValue>>,
    // Of the role `toolResult`.
    #[serde(deserialize_with = "odd")]
    tool_call_id: String,
    #[serde(deserialize_with = "said")]
    content: String,
    #[serde(deserialize_with = "odd")]
    is_error: bool,
}

impl Session {
    /// Ends one piece of background work by the builtin command.
    pub(super) fn end_work(&mut self, step: &mut Step, work: String) {
        if self.0.closed || !self.0.jobs.has(&work) {
            return;
        }
        // The model names its subagents, and `/jobs kill all` ends every one.
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"._-".contains(&byte);
        if !self.0.builtin_jobs || !work.bytes().all(plain) || work.eq_ignore_ascii_case("all") {
            let text = format!("이 작업은 여기서 끝낼 수 없습니다: {}", visible(&work));
            return self.warn(step, &text);
        }
        let fields = json!({"message": format!("/jobs kill {work}")});
        self.0
            .pipe
            .ask(step, Why::EndWork { work }, "prompt", fields);
    }

    /// What omp prints about a kill we asked for.
    pub(super) fn kill_said(&mut self, step: &mut Step, work: &str, text: &str) {
        // The next line of the call says that it ended.
        if text.starts_with("Cancelled background job") {
            return;
        }
        if text.starts_with("No running background job with id") {
            self.0.jobs.gone(step, work, ItemStatus::Stopped);
        } else {
            self.warn(step, text);
        }
    }

    /// `tool_execution_end`, or the message of a call whose end line was lost.
    pub(super) fn called(&mut self, step: &mut Step, id: &str, result: &ToolResult, failed: bool) {
        let key = short_id(id);
        let mut goes_on = false;
        if let Some(call) = self.0.talk.calls.remove(&key) {
            match self.0.jobs.keep(step, &key, call, result, failed) {
                Some(call) => {
                    self.0.talk.calls.insert(key.clone(), call);
                }
                None => goes_on = true,
            }
        }
        let done = self.0.talk.done(step, id, result, failed, items::fill);
        let ran = if goes_on {
            self.0.jobs.call(&key)
        } else {
            done.as_ref().filter(|_| !failed)
        };
        if let Some(call) = ran {
            let permission = self.0.open.settings.permission.as_deref();
            let (rights, talk) = (&mut self.0.rights, &mut self.0.talk);
            rights.ran(step, talk, permission, call, result);
        }
    }

    /// A message that says the end of a call or of background work. True when nothing else is
    /// to be read of it.
    pub(super) fn ended_by_message(&mut self, step: &mut Step, line: &Line<'_>) -> bool {
        let message = line.read::<Messaged>().message;
        match message.role.as_str() {
            "custom" if message.custom_type == "async-result" => {
                let raw = message.details.as_deref().map(RawValue::get);
                let report: Report = raw
                    .and_then(|raw| serde_json::from_str(raw).ok())
                    .unwrap_or_default();
                for job in report.jobs {
                    let status = match job.status.as_str() {
                        "completed" => ItemStatus::Done,
                        "failed" => ItemStatus::Failed,
                        "cancelled" => ItemStatus::Stopped,
                        _ => continue,
                    };
                    self.0.jobs.gone(step, &job.job_id, status);
                }
                true
            }
            // Before `Talk` reads it: a command that goes on must not be closed as done.
            "toolResult"
                if line.kind == "message_end"
                    && self
                        .0
                        .talk
                        .calls
                        .contains_key(&short_id(&message.tool_call_id)) =>
            {
                let result = ToolResult {
                    text: message.content,
                    details: message.details,
                    structured_content: None,
                };
                self.called(step, &message.tool_call_id, &result, message.is_error);
                true
            }
            _ => false,
        }
    }
}
