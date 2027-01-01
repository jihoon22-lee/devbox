//! Codex's items as the common items, and the text that arrives in pieces.

use super::requests::shown_changes;
use super::wire::{self, ToolCall};
use super::{OpenItem, Session};
use crate::adapter::diff::whole;
use crate::adapter::importing::{over, placeholder};
use crate::adapter::{Event, ItemUpdate, Step};
use crate::model::text::{Cleaner, clean, patch, short_id, visible};
use crate::model::{
    ChatField, ChatFile, ChatFileChange, ChatItemBody, ChatOutput, ChatPlanProgress, FieldKind,
    FieldOption, ItemStatus,
};
use serde_json::Value;
use serde_json::value::RawValue;

fn status(said: Option<&str>, completed: bool) -> ItemStatus {
    match said {
        Some("inProgress") => ItemStatus::Running,
        Some("completed") => ItemStatus::Done,
        Some("failed") => ItemStatus::Failed,
        Some("declined") => ItemStatus::Refused,
        Some("interrupted") => ItemStatus::Stopped,
        _ if completed => ItemStatus::Done,
        _ => ItemStatus::Running,
    }
}

fn texts(content: &[wire::Content]) -> String {
    let texts: Vec<&str> = content
        .iter()
        .filter_map(|part| part.text.as_deref())
        .collect();
    texts.join("\n")
}

fn fields(questions: Vec<wire::Question>) -> Vec<ChatField> {
    questions
        .into_iter()
        .enumerate()
        .map(|(at, question)| {
            let options = question.options.unwrap_or_default();
            let kind = if options.is_empty() {
                FieldKind::Text
            } else {
                FieldKind::One
            };
            ChatField {
                name: format!("q{}", at + 1),
                label: visible(&question.title),
                kind,
                other: kind == FieldKind::One,
                options: options
                    .into_iter()
                    .map(|option| FieldOption {
                        label: visible(&option),
                        value: option,
                        description: None,
                    })
                    .collect(),
                ..ChatField::default()
            }
        })
        .collect()
}

fn file(change: wire::Change) -> ChatFile {
    // First, since `whole` takes the line endings apart.
    let written = patch(&change.diff);
    let (kind, diff) = match change.kind.kind.as_str() {
        "add" => (ChatFileChange::Add, whole(&written, '+')),
        "delete" => (ChatFileChange::Delete, whole(&written, '-')),
        _ => {
            let kind = match change.kind.move_path {
                Some(to) => ChatFileChange::Move { to: visible(&to) },
                None => ChatFileChange::Edit,
            };
            (kind, written)
        }
    };
    ChatFile {
        path: visible(&change.path),
        change: kind,
        diff,
        left_out: 0,
    }
}

fn tool(kind: &str, call: ToolCall, completed: bool) -> ChatItemBody {
    let arguments = call.arguments.map(|raw| raw.get().to_owned());
    let input = match kind {
        "webSearch" => call.query,
        "imageGeneration" => call.revised_prompt,
        "collabAgentToolCall" => arguments.or(call.prompt),
        _ => arguments,
    };
    let output = if let Some(error) = call.error {
        error.message
    } else if kind == "mcpToolCall" {
        let result = call
            .result
            .as_deref()
            .and_then(wire::read::<wire::McpResult>);
        result.map_or_else(String::new, |result| texts(&result.content))
    } else {
        texts(&call.content_items.unwrap_or_default())
    };
    ChatItemBody::Tool {
        name: visible(call.tool.as_deref().unwrap_or(kind)),
        server: call
            .server
            .filter(|_| kind == "mcpToolCall")
            .map(|server| visible(&server)),
        input: visible(&input.unwrap_or_default()),
        output: ChatOutput {
            text: clean(&output),
            left_out: 0,
        },
        // Some of these have no status of their own.
        status: status(call.status.as_deref(), completed),
    }
}

/// The body of an item, and the cleaner of the text it may still get. `None` when the item cannot
/// be read.
fn body(kind: &str, item: &RawValue, completed: bool) -> Option<(ChatItemBody, Cleaner)> {
    let mut cleaner = Cleaner::default();
    let body = match kind {
        "agentMessage" => {
            let message: wire::AgentMessage = wire::read(item)?;
            ChatItemBody::Answer {
                text: cleaner.push(&message.text),
                questions: fields(message.questions.unwrap_or_default()),
            }
        }
        "reasoning" => {
            let reasoning: wire::Reasoning = wire::read(item)?;
            ChatItemBody::Thinking {
                text: cleaner.push(&reasoning.summary.join("\n\n")),
            }
        }
        "plan" => {
            let plan: wire::Plan = wire::read(item)?;
            ChatItemBody::Plan {
                text: cleaner.push(&plan.text),
                steps: None,
            }
        }
        "commandExecution" => {
            let command: wire::CommandExecution = wire::read(item)?;
            // The pieces miss the start of the output, so the end replaces them.
            let output = command.aggregated_output.unwrap_or_default();
            ChatItemBody::Command {
                command: visible(&command.command),
                folder: command.cwd.map(|folder| visible(&folder)),
                output: ChatOutput {
                    text: cleaner.push(&output),
                    left_out: 0,
                },
                exit_code: command.exit_code,
                status: status(command.status.as_deref(), completed),
            }
        }
        "fileChange" => {
            let change: wire::FileChange = wire::read(item)?;
            ChatItemBody::Files {
                files: change.changes.into_iter().map(file).collect(),
                more: 0,
                status: status(change.status.as_deref(), completed),
            }
        }
        "mcpToolCall"
        | "dynamicToolCall"
        | "collabAgentToolCall"
        | "webSearch"
        | "imageGeneration" => tool(kind, wire::read(item)?, completed),
        "contextCompaction" => ChatItemBody::Compaction {
            status: status(None, completed),
        },
        _ => ChatItemBody::Hidden { name: kind.into() },
    };
    Some((body, cleaner))
}

/// An item of a thread that is only read. An instruction of ours is one here too: this
/// conversation has no other sign of it.
pub(super) fn past(raw: &RawValue) -> Option<ChatItemBody> {
    let head: wire::ItemHead = wire::read(raw)?;
    if head.kind == "userMessage" {
        let said: wire::UserMessage = wire::read(raw)?;
        let parts = said
            .content
            .iter()
            .map(|part| match part.kind.as_str() {
                "text" | "" => part.text.as_deref(),
                kind => Some(placeholder(kind)),
            })
            .collect::<Option<Vec<_>>>()?;
        if parts.is_empty() {
            return None;
        }
        return Some(ChatItemBody::User {
            text: clean(&parts.join("\n")),
            instruction: None,
            images: vec![],
        });
    }
    let (body, _) = body(
        &head.kind,
        raw,
        !matches!(head.kind.as_str(), "commandExecution" | "fileChange"),
    )?;
    Some(over(body))
}

impl Session {
    /// `item/started` and `item/completed`. Item ids start over in every turn.
    pub(super) fn item(&mut self, step: &mut Step, params: &RawValue, completed: bool) {
        let Some(notice) = wire::read::<wire::ItemNotice>(params) else {
            return;
        };
        self.record(step, &notice.turn_id, &notice.item, completed);
    }

    /// An item as a notification or a page of the history has it.
    pub(super) fn record(
        &mut self,
        step: &mut Step,
        turn_id: &str,
        raw: &RawValue,
        completed: bool,
    ) {
        let Some(head) = wire::read::<wire::ItemHead>(raw) else {
            return;
        };
        let turn = short_id(turn_id);
        let key = format!("{turn}/{}", short_id(&head.id));
        if head.kind == "userMessage" {
            self.user_message(step, key, turn, raw);
            return;
        }
        let Some((body, cleaner)) = body(&head.kind, raw, completed) else {
            // An open card must not go on offering the changes of before.
            let held = self
                .0
                .items
                .get_mut(&key)
                .and_then(|item| item.changes.as_mut());
            if let Some(changes) = held.filter(|_| !completed) {
                changes.whole = false;
                self.ask_again(step, &key);
            }
            return;
        };
        let mut ran_on = false;
        if completed {
            let item = self.0.items.remove(&key);
            ran_on = item.is_some_and(|item| item.background.is_some());
        } else {
            let process = (head.kind == "commandExecution")
                .then(|| wire::read::<wire::CommandExecution>(raw)?.process_id)
                .flatten();
            let changes = (head.kind == "fileChange").then(|| {
                let item = wire::read::<Value>(raw).unwrap_or_default();
                shown_changes(&item["changes"])
            });
            let item = OpenItem {
                changes,
                turn: turn.clone(),
                command: head.kind == "commandExecution",
                cleaner,
                summary: None,
                process: process.map(|process| short_id(&process)),
                background: None,
            };
            self.0.items.insert(key.clone(), item);
        }
        step.events.push(Event::Item(ItemUpdate {
            key: key.clone(),
            turn: Some(turn),
            open: !completed,
            body,
        }));
        if ran_on {
            self.tell_work(step);
        }
        if !completed && head.kind == "fileChange" {
            self.ask_again(step, &key);
        }
    }

    /// One with a client id is ours: the first one says that it arrived, any other says nothing.
    fn user_message(&mut self, step: &mut Step, key: String, turn: String, item: &RawValue) {
        let Some(said) = wire::read::<wire::UserMessage>(item) else {
            return;
        };
        if let Some(instruction) = said.client_id {
            if self.0.unechoed.remove(&instruction) {
                self.0.awaiting.remove(&instruction);
                step.events.push(Event::Accepted { instruction });
            }
            return;
        }
        step.events.push(Event::Item(ItemUpdate {
            key,
            turn: Some(turn),
            open: false,
            body: ChatItemBody::User {
                text: clean(&texts(&said.content)),
                instruction: None,
                images: vec![],
            },
        }));
    }

    pub(super) fn delta(&mut self, step: &mut Step, params: &RawValue) {
        let Some(delta) = wire::read::<wire::Delta>(params) else {
            return;
        };
        let key = format!("{}/{}", short_id(&delta.turn_id), short_id(&delta.item_id));
        let Some(item) = self.0.items.get_mut(&key) else {
            return;
        };
        let mut piece = delta.delta;
        if let Some(part) = delta.summary_index {
            if item.summary.is_some_and(|last| last != part) {
                piece.insert_str(0, "\n\n");
            }
            item.summary = Some(part);
        }
        let text = item.cleaner.push(&piece);
        if !text.is_empty() {
            step.events.push(Event::Append { key, text });
        }
    }

    /// The new changes of a file item that waits.
    pub(super) fn patch_updated(&mut self, step: &mut Step, params: &RawValue) {
        let update = wire::read::<Value>(params).unwrap_or_default();
        let (Some(turn), Some(item)) = (update["turnId"].as_str(), update["itemId"].as_str())
        else {
            // Which item changed cannot be told, so none is taken as shown.
            self.doubt_changes(step);
            return;
        };
        let turn = short_id(turn);
        let key = format!("{turn}/{}", short_id(item));
        let Some(open) = self
            .0
            .items
            .get_mut(&key)
            .filter(|item| item.changes.is_some())
        else {
            return;
        };
        // What cannot be read makes the request incomplete, not absent.
        open.changes = Some(shown_changes(&update["changes"]));
        if let Some(change) = wire::read::<wire::FileChange>(params) {
            step.events.push(Event::Item(ItemUpdate {
                key: key.clone(),
                turn: Some(turn),
                open: true,
                body: ChatItemBody::Files {
                    files: change.changes.into_iter().map(file).collect(),
                    more: 0,
                    status: ItemStatus::Running,
                },
            }));
        }
        self.ask_again(step, &key);
    }

    /// The plan of a turn as one item, a line per step.
    pub(super) fn plan_updated(&mut self, step: &mut Step, params: &RawValue) {
        let Some(update) = wire::read::<wire::PlanUpdate>(params) else {
            return;
        };
        let entries = update.plan.iter().map(|step| {
            let progress = match step.status.as_str() {
                "pending" => Some(ChatPlanProgress::Pending),
                "inProgress" => Some(ChatPlanProgress::InProgress),
                "completed" => Some(ChatPlanProgress::Completed),
                "failed" => Some(ChatPlanProgress::Failed),
                "skipped" => Some(ChatPlanProgress::Skipped),
                _ => None,
            };
            (step.step.as_str(), progress)
        });
        let turn = short_id(&update.turn_id);
        step.events.push(Event::Item(ItemUpdate {
            key: format!("{turn}/plan"),
            turn: Some(turn),
            open: false,
            body: ChatItemBody::from_plan(entries, true),
        }));
    }
}

#[test]
fn imported_edits_need_positive_completion() {
    for status in [None, Some("future"), Some("completed")] {
        let mut item = serde_json::json!({"type":"fileChange","id":"edit","changes":[]});
        if let Some(status) = status {
            item["status"] = status.into();
        }
        let item = serde_json::value::to_raw_value(&item).expect("fixture");
        let Some(ChatItemBody::Files { status: actual, .. }) = past(&item) else {
            panic!("file change")
        };
        assert_eq!(actual == ItemStatus::Done, status == Some("completed"));
    }
}
