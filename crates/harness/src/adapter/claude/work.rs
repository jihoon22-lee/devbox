//! What runs beside the turn: background commands, subagents and timers. They are told as `Work`,
//! their items stay open until they end, and each can be ended by itself.

use super::items::{Held, OpenItem};
use super::{MAX_MESSAGE, Pending, Session, wire};
use crate::adapter::{ChatWork, Event, ItemUpdate, Step, WriteKind};
use crate::model::text::{clean, cut_end, short_id, visible};
use crate::model::{ChatItemBody, ItemStatus, NoticeCode, NoticeLevel};
use serde::{Deserialize, Serialize};
use serde_json::json;

const CRON: &str = "cron:";
const NO_END: &str = "Claude Code의 예약은 여기서 끝낼 수 없습니다. 지우라고 지시하세요.";

/// Something that runs beside the turn. `id` and `call` as the tool said them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Task {
    id: String,
    call: Option<String>,
    /// The key of the item of `call`, which another call may share its id with.
    item: Option<String>,
    /// Its description, to tell a summary that says nothing more.
    said: String,
    command: String,
    turn: Option<String>,
    process: bool,
    subagent: bool,
    /// In the last list: it runs in the background.
    listed: bool,
    ambient: bool,
}

impl Task {
    fn new(id: String, description: Option<String>) -> Self {
        let said = bounded(description.unwrap_or_default());
        Self {
            id,
            command: bounded(visible(&said)),
            said,
            ..Self::default()
        }
    }

    fn call_id(&self) -> Option<String> {
        self.call.as_deref().map(short_id)
    }
}

/// A schedule of this process.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Cron {
    id: String,
    command: String,
}

fn bounded(mut text: String) -> String {
    cut_end(&mut text, MAX_MESSAGE);
    text
}

/// The schedules an answer to `initialize` lists. `None` when the tool did not say.
pub(super) fn crons(work: Option<&wire::WorkInFlight>) -> Option<Vec<Cron>> {
    let listed = work?.session_cron_list.as_ref()?;
    let crons = listed.iter().map(|cron| {
        let once = if cron.recurring == Some(false) {
            "한 번 · "
        } else {
            ""
        };
        let schedule = cron.schedule.as_deref().unwrap_or_default();
        let prompt = cron.prompt.as_deref().unwrap_or_default();
        Cron {
            id: short_id(cron.id.as_deref().unwrap_or_default()),
            command: bounded(visible(&format!("{once}{schedule} · {prompt}"))),
        }
    });
    Some(crons.collect())
}

impl Session {
    /// The open call `id` made below the call `under`, or by the conversation itself. Two
    /// subagents may use one id at the same time.
    pub(super) fn call_under(&self, id: &str, under: Option<&str>) -> Option<usize> {
        (self.0.items.iter()).rposition(|item| item.is_call(id) && item.under.as_deref() == under)
    }

    /// The open call `id` of the subagent with the task `by`, or of the conversation itself.
    pub(super) fn call_of(&self, id: &str, by: Option<&str>) -> Option<usize> {
        let Some(by) = by else {
            return self.call_under(id, None);
        };
        let task = self.0.tasks.iter().find(|task| task.id == by);
        match task.and_then(Task::call_id) {
            Some(under) => self.call_under(id, Some(&under)),
            None => self.only_below(id),
        }
    }

    /// The open call `id` of a subagent nobody named, when it cannot be mistaken for another's.
    fn only_below(&self, id: &str) -> Option<usize> {
        let items = self.0.items.iter().enumerate();
        let mut calls = items.filter(|(_, item)| item.is_call(id) && item.under.is_some());
        let only = calls.next().map(|(at, _)| at);
        only.filter(|_| calls.next().is_none())
    }

    fn item_at(&self, key: Option<&str>) -> Option<usize> {
        (self.0.items.iter()).position(|item| Some(item.key.as_str()) == key)
    }

    /// `background_tasks_changed`: the whole list, not a change of it.
    pub(super) fn listed(&mut self, step: &mut Step, line: &wire::Line<'_>) {
        let said: Option<wire::TasksChanged> = line.read();
        let Some(now) = said.and_then(|said| said.tasks) else {
            return;
        };
        let mut before = std::mem::take(&mut self.0.tasks);
        let mut tasks: Vec<Task> = Vec::new();
        for said in now {
            let Some(id) = said.task_id else {
                continue;
            };
            if tasks.iter().any(|task| task.id == id) {
                continue;
            }
            let mut task = match before.iter().position(|task| task.id == id) {
                Some(at) => before.remove(at),
                None => Task::new(id, said.description),
            };
            task.listed = true;
            task.subagent |= said.task_type.as_deref() == Some("local_agent");
            task.ambient |= said.ambient == Some(true);
            tasks.push(task);
        }
        let mut lost = Vec::new();
        for task in &mut before {
            if std::mem::take(&mut task.listed) {
                lost.extend(task.call_id().map(|call| (call, task.item.clone())));
            }
        }
        tasks.append(&mut before);
        self.0.tasks = tasks;
        // The word of its end comes before the list, so it was lost.
        for (call, key) in lost {
            let open = self.item_at(key.as_deref()).map(|at| &self.0.items[at]);
            // Without an item it is a subagent that woke again, with calls of its own.
            if open.is_none_or(|item| item.background) {
                self.close_below(step, &call);
                self.close_call(step, key.as_deref(), ItemStatus::Stopped);
            }
        }
        for key in self.listed_items() {
            if let Some(at) = self.item_at(Some(&key)) {
                self.leave(step, at);
            }
        }
    }

    /// The keys of the items whose tasks run in the background.
    fn listed_items(&self) -> Vec<String> {
        let listed = self.0.tasks.iter().filter(|task| task.listed);
        listed.filter_map(|task| task.item.clone()).collect()
    }

    /// `task_started`: which tool call the task belongs to.
    pub(super) fn linked(&mut self, step: &mut Step, line: &wire::Line<'_>) {
        let Some(said) = line.read::<wire::StartedTask>() else {
            return;
        };
        let Some(id) = said.task_id else {
            return;
        };
        let at = self.0.tasks.iter().position(|task| task.id == id);
        let at = at.unwrap_or_else(|| {
            self.0.tasks.push(Task::new(id, said.description.clone()));
            self.0.tasks.len() - 1
        });
        self.0.tasks[at].subagent |= said.task_type.as_deref() == Some("local_agent");
        self.0.tasks[at].ambient |= said.ambient == Some(true);
        // Told again, the item may have left its turn by now.
        if let Some(call) = said.tool_use_id
            && self.0.tasks[at].call.as_ref() != Some(&call)
        {
            self.0.tasks[at].said = bounded(said.description.unwrap_or_default());
            let by = said.parent_task_id.as_deref();
            let id = short_id(&call);
            // Not recorded: a subagent launched by another one. Its line may not name the other.
            let unnamed = || self.only_below(&id).filter(|_| by.is_none());
            let item = self.call_of(&id, by).or_else(unnamed);
            self.link(at, call, item);
        }
        let task = &self.0.tasks[at];
        let item = self.item_at(task.item.as_deref()).filter(|_| task.listed);
        if let Some(item) = item {
            self.leave(step, item);
        }
    }

    /// Takes what the open item of `call` says of the task.
    fn link(&mut self, at: usize, call: String, item: Option<usize>) {
        let task = &mut self.0.tasks[at];
        task.call = Some(call);
        task.item = None;
        task.command = bounded(visible(&task.said));
        task.turn = None;
        task.process = false;
        if let Some(OpenItem {
            key,
            turn,
            held: Held::Call { body, .. },
            ..
        }) = item.map(|at| &self.0.items[at])
        {
            task.item = Some(key.clone());
            task.turn.clone_from(turn);
            if let ChatItemBody::Command { command, .. } = &**body {
                task.command = bounded(command.clone());
                task.process = true;
            } else if matches!(&**body, ChatItemBody::Tool { name, server: None, .. } if name == "Agent")
            {
                task.subagent = true;
            }
        }
    }

    /// The result of a call names its task, which links them when `task_started` was lost.
    pub(super) fn named_by_result(&mut self, task: &str, call: &str, item: usize) {
        let key = Some(&self.0.items[item].key);
        let mut tasks = self.0.tasks.iter();
        // Linked before, the item may have left its turn since.
        let unlinked = |known: &Task| known.id == task && known.item.as_ref() != key;
        if let Some(at) = tasks.position(unlinked) {
            self.link(at, call.to_owned(), Some(item));
        }
    }

    /// Whether a call that left its turn may still be at work.
    pub(super) fn runs_on(&self) -> bool {
        self.background() || self.0.items.iter().any(|item| item.background)
    }

    /// `task_notification`.
    pub(super) fn task_over(&mut self, step: &mut Step, line: &wire::Line<'_>) {
        let Some(over) = line.read::<wire::OverTask>() else {
            return;
        };
        let task = self
            .0
            .tasks
            .iter()
            .find(|task| Some(&task.id) == over.task_id.as_ref());
        let said = task.map(|task| task.said.clone());
        let call = over.tool_use_id.as_deref().map(short_id);
        let Some(call) = call.or_else(|| task.and_then(Task::call_id)) else {
            return;
        };
        let listed = task.is_some_and(|task| task.listed);
        let open = match task.filter(|task| task.call.is_some()) {
            Some(task) => self.item_at(task.item.as_deref()),
            // Nothing said whose it is. Only a call in the background ends here.
            None => {
                let calls = self.0.items.iter().enumerate();
                let calls = calls.filter(|(_, item)| item.is_call(&call));
                let last = calls.max_by_key(|(at, item)| (item.background, *at));
                last.map(|(at, _)| at)
            }
        };
        let open = open.map(|at| &self.0.items[at]);
        // What was waited for in front ends with its result line. A call without an item was in
        // the background when its task is listed: a subagent that woke again.
        if !open.map_or(listed, |item| item.background) {
            return;
        }
        let command = open.is_some_and(|item| {
            matches!(&item.held, Held::Call { body, .. }
                if matches!(**body, ChatItemBody::Command { .. }))
        });
        let key = open.map(|item| item.key.clone());
        self.close_below(step, &call);
        let Some(key) = key else {
            return;
        };
        let status = match over.status.as_deref() {
            Some("completed") => ItemStatus::Done,
            Some("failed") => ItemStatus::Failed,
            _ => ItemStatus::Stopped,
        };
        // A subagent's report, or why it failed.
        let tells = status == ItemStatus::Failed || (status == ItemStatus::Done && !command);
        // `said` was cut, so it is compared with a cut copy; the whole report is told.
        let summary = over.summary.unwrap_or_default();
        if tells && Some(&bounded(summary.clone())) != said.as_ref() {
            let text = clean(&summary);
            if !text.is_empty() {
                let key = key.clone();
                step.events.push(Event::Append { key, text });
            }
        }
        self.close_call(step, Some(&key), status);
    }

    fn close_call(&mut self, step: &mut Step, key: Option<&str>, status: ItemStatus) {
        if let Some(at) = self.item_at(key) {
            let key = self.0.items.remove(at).key;
            step.events.push(Event::Closed { key, status });
        }
    }

    /// Where the open items below a call are, at any depth, with the depth of each. An item in
    /// `apart` and what is below it are not looked at.
    fn below(&self, call: &str, apart: &[String]) -> Vec<(usize, usize)> {
        let mut calls = vec![(call.to_owned(), 0)];
        let mut found = Vec::new();
        // An item is told after the call that launched it.
        for (at, item) in self.0.items.iter().enumerate() {
            let Some(under) = &item.under else {
                continue;
            };
            let Some(depth) = calls.iter().find(|(call, _)| call == under).map(|c| c.1) else {
                continue;
            };
            if apart.contains(&item.key) {
                continue;
            }
            if let Held::Call { tool_use, .. } = &item.held {
                calls.push((tool_use.clone(), depth + 1));
            }
            found.push((at, depth + 1));
        }
        found
    }

    /// Stops what is open below a call, deepest first, but for what still runs by itself.
    fn close_below(&mut self, step: &mut Step, call: &str) {
        let mut found = self.below(call, &self.listed_items());
        found.sort_by_key(|(_, depth)| std::cmp::Reverse(*depth));
        for (at, _) in &found {
            step.events.push(Event::Closed {
                key: self.0.items[*at].key.clone(),
                status: ItemStatus::Stopped,
            });
        }
        let mut gone: Vec<usize> = found.into_iter().map(|(at, _)| at).collect();
        gone.sort_unstable();
        for at in gone.into_iter().rev() {
            self.0.items.remove(at);
        }
    }

    /// The call at `at` goes on after the turn: it and what is open below it are told again
    /// without a turn.
    pub(super) fn leave(&mut self, step: &mut Step, at: usize) {
        let item = &mut self.0.items[at];
        if std::mem::replace(&mut item.background, true) {
            return;
        }
        let mut places = vec![at];
        if let Held::Call { tool_use, .. } = &item.held {
            let call = tool_use.clone();
            places.extend(self.below(&call, &[]).into_iter().map(|(at, _)| at));
        }
        let mut keys = Vec::new();
        for at in places {
            let item = &mut self.0.items[at];
            keys.push(item.key.clone());
            if item.turn.take().is_none() {
                continue;
            }
            let Held::Call { body, .. } = &mut item.held else {
                continue;
            };
            step.events.push(Event::Item(ItemUpdate {
                key: item.key.clone(),
                turn: None,
                open: true,
                body: (**body).clone(),
            }));
            // Kept only to tell it this once.
            if let ChatItemBody::Files { files, .. } = &mut **body {
                files.iter_mut().for_each(|file| file.diff.clear());
            }
        }
        self.tell_requests_again(step, &keys);
    }

    /// Whether anything is in the background, the tool's own housekeeping too.
    pub(super) fn background(&self) -> bool {
        self.0.tasks.iter().any(|task| task.listed)
    }

    /// Forgets what neither runs in the background nor belongs to an open call.
    pub(super) fn forget_tasks(&mut self) {
        let items = &self.0.items;
        self.0.tasks.retain(|task| {
            let open = |key: &String| items.iter().any(|item| item.key == *key);
            task.listed || task.item.as_ref().is_some_and(open)
        });
    }

    pub(super) fn end_work(&mut self, step: &mut Step, work: &str) {
        if let Some(id) = work.strip_prefix(CRON) {
            // The tool says it ended a schedule and does nothing.
            if self.0.crons.iter().flatten().any(|cron| cron.id == id) {
                self.notice(step, NoticeLevel::Info, NoticeCode::Tool, NO_END);
            }
            return;
        }
        let mut tasks = self.0.tasks.iter();
        let Some(task) = tasks.find(|task| short_id(&task.id) == work) else {
            return;
        };
        let request = json!({"subtype": "stop_task", "task_id": task.id});
        self.ask(step, Pending::EndWork(0), WriteKind::Other, request);
        if let Some(write) = step.writes.last() {
            let number = self.0.last_request;
            self.0.pending.insert(number, Pending::EndWork(write.id));
        }
    }

    /// Asks for the schedules of this process, which only `initialize` lists.
    pub(super) fn ask_schedules(&mut self, step: &mut Step) {
        if (self.0.pending.values()).any(|p| matches!(p, Pending::Work(_))) {
            return;
        }
        let request = json!({"subtype": "initialize", "hooks": null});
        self.ask(step, Pending::Work(0), WriteKind::Other, request);
        if let Some(write) = step.writes.last() {
            let number = self.0.last_request;
            self.0.pending.insert(number, Pending::Work(write.id));
        }
    }

    /// Only `work_in_flight` is read: the question changes nothing of the conversation.
    pub(super) fn schedules_answered(&mut self, reply: Result<Option<&str>, String>) {
        let Ok(Some(body)) = reply else {
            return;
        };
        let answer: wire::Initialized = serde_json::from_str(body).unwrap_or_default();
        self.0.crons = crons(answer.work_in_flight.as_ref());
    }

    /// What runs now. `None` when the tool did not say.
    pub(super) fn work(&self) -> Option<Vec<ChatWork>> {
        let crons = self.0.crons.as_ref()?;
        let tasks = self.0.tasks.iter();
        let tasks = tasks.filter(|task| task.listed && !task.ambient);
        let tasks = tasks.map(|task| ChatWork {
            id: short_id(&task.id),
            command: task.command.clone(),
            turn: task.turn.clone(),
            process: task.process,
            can_cancel: None,
            subagent: task.subagent,
        });
        let crons = crons.iter().map(|cron| ChatWork {
            id: format!("{CRON}{}", cron.id),
            command: cron.command.clone(),
            turn: None,
            process: false,
            can_cancel: None,
            subagent: false,
        });
        Some(tasks.chain(crons).collect())
    }
}
