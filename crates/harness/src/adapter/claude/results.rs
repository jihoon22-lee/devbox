//! What came of a tool call: the `tool_result` of a `user` line closes its item.

use super::items::{Held, OpenItem, files};
use super::{Session, wire};
use crate::adapter::diff::{sides, whole};
use crate::adapter::{Event, ItemUpdate, Step};
use crate::model::text::{MARK, clean, patch, short_id};
use crate::model::{ChatFileChange, ChatItemBody, ChatOutput, ItemStatus, NoticeCode, NoticeLevel};
use serde_json::value::RawValue;

const NO_OUTPUT: &str = "(Bash completed with no output)";
const HOOK_CHANGED: &str = "Claude Code의 훅이 도구의 입력을 바꿔서 실행했습니다. \
    대화에는 바뀌기 전의 입력이 보입니다.";

/// How the call ended, and whether its text is for the user.
fn ending(meta: Option<&wire::Meta>, error: bool) -> (ItemStatus, bool) {
    let decision = meta.and_then(|meta| meta.permission_decision.as_ref());
    if let Some(decision) = decision
        && decision.decision.as_deref() == Some("reject")
    {
        // Without a card of ours the text is the only place that says why.
        let by_user = decision.source.as_deref() == Some("user_reject");
        return (ItemStatus::Refused, !by_user);
    }
    // The text of a stopped call is said to the model.
    if meta.is_some_and(|meta| meta.non_execution_kind.is_some() || meta.stop_kind.is_some()) {
        (ItemStatus::Stopped, false)
    } else if error {
        (ItemStatus::Failed, true)
    } else {
        (ItemStatus::Done, true)
    }
}

/// The text blocks of a content that is a text or a list.
fn texts(content: Option<&RawValue>) -> String {
    let Some(content) = content.map(RawValue::get) else {
        return String::new();
    };
    if let Ok(text) = serde_json::from_str::<String>(content) {
        return text;
    }
    let parts: Vec<wire::Part> = serde_json::from_str(content).unwrap_or_default();
    let texts: Vec<String> = parts
        .into_iter()
        .filter(|part| part.kind.as_deref() == Some("text"))
        .filter_map(|part| part.text)
        .collect();
    texts.join("\n")
}

/// The result's text as the user reads it: without what is said to the model.
fn said(content: Option<&RawValue>, meta: Option<&wire::Meta>) -> String {
    let mut text = texts(content);
    let inner = text
        .strip_prefix("<tool_use_error>")
        .and_then(|text| text.strip_suffix("</tool_use_error>"));
    if let Some(inner) = inner {
        text = inner.to_owned();
    }
    for piece in meta
        .and_then(|meta| meta.for_claude.as_deref())
        .unwrap_or_default()
    {
        text = text.replacen(piece, "", 1);
    }
    text
}

/// The exit code a failed command's text starts with, and the rest of the text.
fn exit_code(text: &str) -> Option<(i32, &str)> {
    let rest = text.strip_prefix("Error: ").unwrap_or(text);
    let rest = rest.strip_prefix("Exit code ")?;
    let (code, rest) = rest.split_once('\n').unwrap_or((rest, ""));
    Some((code.parse().ok()?, rest))
}

fn hunked(hunks: &[wire::Hunk]) -> String {
    let mut diff = String::new();
    for hunk in hunks {
        let number = |n: Option<u64>| n.unwrap_or_default();
        diff.push_str(&format!(
            "@@ -{},{} +{},{} @@\n",
            number(hunk.old_start),
            number(hunk.old_lines),
            number(hunk.new_start),
            number(hunk.new_lines),
        ));
        for line in hunk.lines.iter().flatten() {
            diff.push_str(line);
            diff.push('\n');
        }
    }
    diff
}

/// What the file became, when the result tells it. `path` is the one of the call, which the
/// result's replaces: a hook may have changed the input.
fn changed(done: &wire::Done, path: &str) -> ChatItemBody {
    let (change, diff, actual) = if let Some(notebook) = &done.notebook_path {
        let old = done.old_source.as_deref().unwrap_or_default();
        // A deleted cell's `new_source` is not written anywhere.
        let new = match done.edit_mode.as_deref() {
            Some("delete") => "",
            _ => done.new_source.as_deref().unwrap_or_default(),
        };
        (ChatFileChange::Edit, sides(old, new).diff, Some(notebook))
    } else if done.kind.as_deref() == Some("create") {
        let content = patch(&texts(done.content.as_deref()));
        (
            ChatFileChange::Add,
            whole(&content, '+'),
            done.file_path.as_ref(),
        )
    } else {
        let hunks = done.structured_patch.as_deref().unwrap_or_default();
        let diff = patch(&hunked(hunks));
        (ChatFileChange::Edit, diff, done.file_path.as_ref())
    };
    let path = actual.map_or(path, String::as_str);
    files(path, change, diff, ItemStatus::Done)
}

impl Session {
    pub(super) fn results(&mut self, step: &mut Step, line: &wire::Line<'_>) {
        let Some(returned) = line.read::<wire::Returned>() else {
            return;
        };
        if returned.is_replay == Some(true) || returned.is_synthetic == Some(true) {
            return;
        }
        let results = returned.message.and_then(|message| message.content);
        // A text when the call failed; a subagent's lines have none.
        let done: Option<wire::Done> = returned
            .tool_use_result
            .as_deref()
            // A struct would also be read from the list an MCP tool gives.
            .filter(|raw| raw.get().starts_with('{'))
            .and_then(|raw| serde_json::from_str(raw.get()).ok());
        for result in results.unwrap_or_default() {
            let (Some("tool_result"), Some(id)) = (result.kind.as_deref(), &result.tool_use_id)
            else {
                continue;
            };
            let said_id = id;
            let id = short_id(id);
            // Two subagents may use one id at the same time.
            let under = line.parent_tool_use_id.as_deref().map(short_id);
            let newest = |of: &dyn Fn(&OpenItem) -> bool| {
                (self.0.items.iter()).rposition(|item| item.is_call(&id) && of(item))
            };
            let open = newest(&|item| item.under == under).or_else(|| newest(&|_| true));
            let Some(at) = open else {
                continue;
            };
            // Also when the lines that said so were lost.
            let started = done.as_ref().is_some_and(|done| {
                done.background_task_id.is_some()
                    || done.status.as_deref() == Some("async_launched")
            });
            // Before it leaves: the item still has its turn.
            if let Some(task) = done.as_ref().and_then(|d| d.background_task_id.as_deref()) {
                self.named_by_result(task, said_id);
            }
            if started {
                self.leave(step, &id);
            }
            let item = if self.0.items[at].background {
                self.0.items[at].clone()
            } else {
                self.0.items.remove(at)
            };
            let metas = returned.tool_result_meta.iter().flatten();
            let meta = { metas }.find(|meta| meta.id.as_deref().map(short_id) == Some(id.clone()));
            let error = result.is_error == Some(true);
            if let Some(meta) = meta.filter(|meta| meta.input_changed == Some(true)) {
                // A hook's yes is not ours, even when a card was answered.
                let decided = meta.permission_decision.as_ref();
                let hook = decided.is_some_and(|d| d.source.as_deref() == Some("hook"));
                self.changed_unseen(step, &item, hook);
            }
            // The rest of its text is said to the model, and its end is the task's.
            if item.background {
                let stdout = done.as_ref().and_then(|done| done.stdout.as_deref());
                let text = clean(stdout.unwrap_or_default());
                if !text.is_empty() {
                    let key = item.key;
                    step.events.push(Event::Append { key, text });
                }
                continue;
            }
            close(
                step,
                item,
                done.as_ref(),
                meta,
                error,
                result.content.as_deref(),
            );
        }
    }
}

impl Session {
    /// A hook changed the input and nothing shown had the new one. Once a generation.
    fn changed_unseen(&mut self, step: &mut Step, item: &OpenItem, hook: bool) {
        let Held::Call { body, shown, .. } = &item.held else {
            return;
        };
        let told = matches!(
            **body,
            ChatItemBody::Command { .. } | ChatItemBody::Tool { .. }
        );
        if told && (hook || !shown) && !self.0.hook_told {
            self.0.hook_told = true;
            self.notice(step, NoticeLevel::Info, NoticeCode::Tool, HOOK_CHANGED);
        }
    }
}

/// The events that end one call's item.
fn close(
    step: &mut Step,
    item: OpenItem,
    done: Option<&wire::Done>,
    meta: Option<&wire::Meta>,
    error: bool,
    content: Option<&RawValue>,
) {
    let (status, told) = ending(meta, error);
    let OpenItem {
        key, turn, held, ..
    } = item;
    let Held::Call { body, .. } = held else {
        return;
    };
    let closed = |step: &mut Step| {
        step.events.push(Event::Closed {
            key: key.clone(),
            status,
        });
    };
    let full = |step: &mut Step, body| {
        step.events.push(Event::Item(ItemUpdate {
            key: key.clone(),
            turn: turn.clone(),
            open: false,
            body,
        }));
    };
    match *body {
        ChatItemBody::Command { command, .. } if told => {
            let mut left_out = 0;
            let mut text = match done.and_then(|done| done.stdout.clone()) {
                // Standard error is mixed into it.
                Some(stdout) => {
                    let whole = done.and_then(|done| done.persisted_output_size);
                    left_out = whole.unwrap_or(0).saturating_sub(stdout.len() as u64);
                    stdout
                }
                None => said(content, meta),
            };
            let mut code = None;
            if status == ItemStatus::Failed {
                if let Some((number, rest)) = exit_code(&text) {
                    code = Some(number);
                    text = rest.to_owned();
                }
            } else if status == ItemStatus::Done {
                if text == NO_OUTPUT {
                    text = String::new();
                }
                // A code the tool took for no failure is not said.
                // Without the result's details, as for a subagent, nothing tells that.
                code = done
                    .filter(|done| done.return_code_interpretation.is_none())
                    .map(|_| 0);
            }
            let mut text = clean(&text);
            if left_out > 0 {
                // It is the end that the tool left out.
                text.push_str(MARK);
            }
            full(
                step,
                ChatItemBody::Command {
                    command,
                    folder: None,
                    output: ChatOutput { text, left_out },
                    exit_code: code,
                    status,
                },
            );
        }
        ChatItemBody::Tool { name, .. } if told => {
            // The result of a subagent mixes in what is said to the model; its report does not.
            let report = done.filter(|done| name == "Agent" && done.content.is_some());
            let text = match report {
                Some(done) => texts(done.content.as_deref()),
                None => said(content, meta),
            };
            let text = clean(&text);
            if !text.is_empty() {
                step.events.push(Event::Append {
                    key: key.clone(),
                    text,
                });
            }
            closed(step);
        }
        ChatItemBody::Files { files, .. } if status == ItemStatus::Done => match done {
            Some(done) => {
                let path = files.first().map_or("", |file| file.path.as_str());
                full(step, changed(done, path));
            }
            // The path and diff of the opening stay.
            None => closed(step),
        },
        _ => closed(step),
    }
}
