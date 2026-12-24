//! What the model says and calls, as items: answers, thinking and tool calls, and which of them
//! are still open.

use super::{Session, wire};
use crate::adapter::diff::whole;
use crate::adapter::{Event, ItemUpdate, Step};
use crate::model::text::{Cleaner, clean, sha256_hex, short_id, visible};
use crate::model::{ChatFile, ChatFileChange, ChatItemBody, ChatOutput, ItemStatus};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// How many call keys are kept to tell a reused id.
const MAX_USED: usize = 1024;

/// Where the turn is in the messages of the model; a message holds blocks.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Message {
    /// From 1 in every turn.
    number: u32,
    id: Option<String>,
    /// Blocks of it that came whole.
    seen: u32,
    /// The block whose pieces are coming.
    block: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct OpenItem {
    pub(super) key: String,
    pub(super) turn: Option<String>,
    pub(super) held: Held,
}

/// What is kept of an open item. Never a text that is still coming.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(super) enum Held {
    /// An answer, or thinking.
    Text {
        #[serde(default)]
        thinking: bool,
        #[serde(default)]
        message: u32,
        #[serde(default)]
        index: u32,
        #[serde(default)]
        cleaner: Cleaner,
        /// Given up by the tool; the next text of its kind takes the key.
        #[serde(default)]
        abandoned: bool,
    },
    Call {
        #[serde(default)]
        tool_use: String,
        /// Within the limits of an item and without output or diff: what it takes to tell the
        /// item again.
        #[serde(default = "unknown")]
        body: Box<ChatItemBody>,
        /// The hash of the input the item shows.
        #[serde(default)]
        input: String,
        /// A card showed the input the call runs with.
        #[serde(default)]
        shown: bool,
    },
}

impl Default for Held {
    fn default() -> Self {
        Self::Call {
            tool_use: String::new(),
            body: unknown(),
            input: String::new(),
            shown: false,
        }
    }
}

/// For a saved state that does not say what a call was.
fn unknown() -> Box<ChatItemBody> {
    Box::new(ChatItemBody::Hidden {
        name: String::new(),
    })
}

impl OpenItem {
    fn is_call(&self, id: &str) -> bool {
        matches!(&self.held, Held::Call { tool_use, .. } if tool_use == id)
    }
}

/// The lines of one side of an edit.
pub(super) fn marked(text: &str, sign: char) -> String {
    text.lines().map(|line| format!("{sign}{line}\n")).collect()
}

/// One file of a `Files` item.
pub(super) fn files(
    path: &str,
    change: ChatFileChange,
    diff: String,
    status: ItemStatus,
) -> ChatItemBody {
    let file = ChatFile {
        path: visible(path),
        change,
        diff,
        left_out: 0,
    };
    ChatItemBody::Files {
        files: vec![file],
        more: 0,
        status,
    }
}

/// The texts of a change to a file as `text::patch` shows one, but decided over all of them: an
/// edit that changes only how lines end must not look like none.
fn written<const N: usize>(texts: [&str; N]) -> [String; N] {
    let bare = texts.iter().any(|text| {
        let mut lines = text.split_inclusive('\n');
        lines.any(|line| line.ends_with('\n') && !line.ends_with("\r\n"))
    });
    texts.map(|text| {
        if bare {
            visible(text)
        } else {
            visible(&text.replace("\r\n", "\n"))
        }
    })
}

/// The body of a call that has not run yet. `None` for the calls that are no items.
pub(super) fn body(tool: &str, input: &Value) -> Option<ChatItemBody> {
    let name = tool;
    let raw = input.to_string();
    let input: wire::Input = serde_json::from_str(&raw).unwrap_or_default();
    let text = |text: &Option<String>| text.clone().unwrap_or_default();
    let running = ItemStatus::Running;
    let edited = |path: &str, change, diff: String| files(path, change, diff, running);
    Some(match name {
        "AskUserQuestion" | "EnterPlanMode" | "ExitPlanMode" => return None,
        "Bash" => ChatItemBody::Command {
            command: visible(&text(&input.command)),
            folder: None,
            output: ChatOutput::default(),
            exit_code: None,
            status: running,
        },
        "Write" => {
            let [content] = written([&text(&input.content)]);
            let diff = whole(&content, '+');
            edited(&text(&input.file_path), ChatFileChange::Write, diff)
        }
        // Where in the file it is, is not known yet.
        "Edit" => {
            let [old, new] = written([&text(&input.old_string), &text(&input.new_string)]);
            let diff = marked(&old, '-') + &marked(&new, '+');
            edited(&text(&input.file_path), ChatFileChange::Edit, diff)
        }
        "NotebookEdit" => {
            let diff = if input.edit_mode.as_deref() == Some("delete") {
                String::new()
            } else {
                let [source] = written([&text(&input.new_source)]);
                marked(&source, '+')
            };
            edited(&text(&input.notebook_path), ChatFileChange::Edit, diff)
        }
        _ => {
            let mcp = name.strip_prefix("mcp__");
            let (server, name) = match mcp.and_then(|rest| rest.split_once("__")) {
                Some((server, tool)) => (Some(visible(server)), tool),
                None => (None, name),
            };
            ChatItemBody::Tool {
                name: visible(name),
                server,
                input: visible(&raw),
                output: ChatOutput::default(),
                status: running,
            }
        }
    })
}

/// Of the input as one text, whatever the order of its fields and the spaces were.
fn hash(input: &Value) -> String {
    sha256_hex(input.to_string().as_bytes())
}

/// The stored copy of a call's item: no diff, and no longer than an item may be.
fn kept(body: &ChatItemBody) -> ChatItemBody {
    let mut kept = body.clone();
    if let ChatItemBody::Files { files, .. } = &mut kept {
        for file in files {
            file.diff = String::new();
        }
    }
    kept.bound();
    kept
}

fn text_body(thinking: bool, text: String) -> ChatItemBody {
    if thinking {
        ChatItemBody::Thinking { text }
    } else {
        ChatItemBody::Answer {
            text,
            questions: Vec::new(),
        }
    }
}

impl Session {
    /// `stream_event` of the main conversation: the model works.
    pub(super) fn streamed(&mut self, step: &mut Step, line: &wire::Line<'_>) {
        if line.parent_tool_use_id.is_some() {
            return;
        }
        self.working(step, line.uuids());
        let Some(said) = line.read::<wire::StreamEvent>() else {
            return;
        };
        if let Some(abandoned) = &said.abandoned_blocks {
            self.abandon(abandoned);
        }
        let Some(event) = said.event else {
            return;
        };
        match event.kind.as_deref() {
            Some("message_start") => {
                let id = event.message.and_then(|message| message.id);
                self.next_message(id);
            }
            Some("content_block_stop") => self.0.message.block = None,
            Some("content_block_delta") => {
                self.0.message.block = event.index;
                let Some(delta) = event.delta else {
                    return;
                };
                let index = event.index.unwrap_or_default();
                if let Some(text) = delta.text {
                    self.piece(step, index, false, &text);
                } else if let Some(text) = delta.thinking {
                    self.piece(step, index, true, &text);
                }
            }
            _ => {}
        }
    }

    fn next_message(&mut self, id: Option<String>) {
        self.0.message = Message {
            number: self.0.message.number + 1,
            id: id.map(|id| short_id(&id)),
            ..Message::default()
        };
    }

    pub(super) fn turn_id(&self) -> Option<String> {
        self.0.turn.as_ref().map(|turn| turn.id().to_owned())
    }

    /// The open text of this kind that the pieces of the current message go to.
    fn streaming(&self, thinking: bool, index: Option<u32>) -> Option<usize> {
        let number = self.0.message.number;
        self.0.items.iter().position(|item| {
            matches!(&item.held, Held::Text { thinking: kind, message, index: at, abandoned, .. }
                if *kind == thinking && *message == number && !abandoned
                    && index.is_none_or(|index| index == *at))
        })
    }

    /// The open text of this kind the tool gave up.
    fn given_up(&self, thinking: bool) -> Option<usize> {
        self.0.items.iter().position(|item| {
            matches!(&item.held, Held::Text { thinking: kind, abandoned: true, .. }
                if *kind == thinking)
        })
    }

    fn block_key(&self, number: u32) -> String {
        let turn = self.turn_id().unwrap_or_default();
        format!("{turn}/{}:{number}", self.0.message.number)
    }

    fn piece(&mut self, step: &mut Step, index: u32, thinking: bool, raw: &str) {
        if raw.is_empty() {
            return;
        }
        self.said(!thinking);
        if let Some(at) = self.streaming(thinking, Some(index)) {
            let item = &mut self.0.items[at];
            let Held::Text { cleaner, .. } = &mut item.held else {
                return;
            };
            let text = cleaner.push(raw);
            if !text.is_empty() {
                let key = item.key.clone();
                step.events.push(Event::Append { key, text });
            }
            return;
        }
        let mut cleaner = Cleaner::default();
        let body = text_body(thinking, cleaner.push(raw));
        let held = Held::Text {
            thinking,
            message: self.0.message.number,
            index,
            cleaner,
            abandoned: false,
        };
        let turn = self.turn_id();
        let (key, at) = match self.given_up(thinking) {
            Some(at) => (self.0.items[at].key.clone(), Some(at)),
            None => (self.block_key(index), None),
        };
        let item = OpenItem {
            key: key.clone(),
            turn: turn.clone(),
            held,
        };
        match at {
            Some(at) => self.0.items[at] = item,
            None => self.0.items.push(item),
        }
        step.events.push(Event::Item(ItemUpdate {
            key,
            turn,
            open: true,
            body,
        }));
    }

    /// The text blocks of the message from the given one are written again. Its tool calls did
    /// not run and never come.
    fn abandon(&mut self, said: &wire::Abandoned) {
        let id = said.api_message_id.as_deref().map(short_id);
        if id != self.0.message.id {
            return;
        }
        let from = said.from_block_index.unwrap_or_default();
        let number = self.0.message.number;
        for item in &mut self.0.items {
            if let Held::Text {
                message,
                index,
                abandoned,
                ..
            } = &mut item.held
                && *message == number
                && *index >= from
            {
                *abandoned = true;
            }
        }
    }

    /// An `assistant` line: whole blocks. Of a subagent only its tool calls are read.
    pub(super) fn assistant(&mut self, step: &mut Step, line: &wire::Line<'_>) {
        let Some(said) = line.read::<wire::Assistant>() else {
            return;
        };
        let error = said.is_api_error_message == Some(true);
        let message = said.message.unwrap_or_default();
        // What a command wrote is not the model's work, and it comes again with the result.
        let command = said.local_command_source.is_some()
            || (message.model.as_deref() == Some("<synthetic>") && !error);
        let blocks = message.content.unwrap_or_default();
        if let Some(parent) = &line.parent_tool_use_id {
            if error || command {
                return;
            }
            // The turn of the call that started the subagent, while that is open.
            let launched = self.0.items.iter().rev().find(|item| item.is_call(parent));
            let turn = launched.and_then(|item| item.turn.clone());
            for block in blocks {
                if block.kind.as_deref() == Some("tool_use") {
                    self.tool_call(step, turn.clone(), block);
                }
            }
            return;
        }
        if command {
            return;
        }
        self.working(step, line.uuids());
        if error {
            self.0.api_error = said.error;
            return;
        }
        let id = message.id.map(|id| short_id(&id));
        if self.0.message.number == 0 || id != self.0.message.id {
            self.next_message(id);
        }
        for block in blocks {
            self.block(step, block);
        }
    }

    fn block(&mut self, step: &mut Step, block: wire::Block) {
        let number = self.0.message.block.unwrap_or(self.0.message.seen);
        self.0.message.seen += 1;
        match block.kind.as_deref() {
            Some("text") => self.whole_text(step, number, false, block.text),
            Some("thinking") => self.whole_text(step, number, true, block.thinking),
            Some("redacted_thinking") => {}
            Some("tool_use") => {
                self.said(true);
                let turn = self.turn_id();
                self.tool_call(step, turn, block);
            }
            kind => {
                let key = self.block_key(number);
                let name = kind.unwrap_or_default().to_owned();
                step.events.push(Event::Item(ItemUpdate {
                    key,
                    turn: self.turn_id(),
                    open: false,
                    body: ChatItemBody::Hidden { name },
                }));
            }
        }
    }

    fn whole_text(&mut self, step: &mut Step, number: u32, thinking: bool, text: Option<String>) {
        let text = clean(&text.unwrap_or_default());
        if text.is_empty() {
            return;
        }
        self.said(!thinking);
        let open =
            (self.streaming(thinking, self.0.message.block)).or_else(|| self.given_up(thinking));
        let key = match open {
            Some(at) => self.0.items.remove(at).key,
            None => self.block_key(number),
        };
        step.events.push(Event::Item(ItemUpdate {
            key,
            turn: self.turn_id(),
            open: false,
            body: text_body(thinking, text),
        }));
    }

    fn tool_call(&mut self, step: &mut Step, turn: Option<String>, block: wire::Block) {
        let Some(id) = block.id else {
            return;
        };
        let name = block.name.unwrap_or_default();
        let raw = block.input.as_deref();
        let input: Value = raw
            .and_then(|raw| serde_json::from_str(raw.get()).ok())
            .unwrap_or_else(|| json!({}));
        let before = turn.clone();
        let before = before.unwrap_or_else(|| format!("g{}", self.0.open.generation));
        let key = format!("{before}/{}", short_id(&id));
        if name == "ExitPlanMode" {
            return self.plan_item(step, turn, &short_id(&id), key, &input);
        }
        let Some(body) = body(&name, &input) else {
            return;
        };
        let key = self.new_key(key);
        self.0.items.push(OpenItem {
            key: key.clone(),
            turn: turn.clone(),
            held: Held::Call {
                tool_use: short_id(&id),
                body: Box::new(kept(&body)),
                input: hash(&input),
                shown: false,
            },
        });
        step.events.push(Event::Item(ItemUpdate {
            key,
            turn,
            open: true,
            body,
        }));
    }

    /// The open call a request is about: its key and turn. A hook may have changed the input,
    /// and then the item is told again from the request's.
    pub(super) fn asked_about(
        &mut self,
        step: &mut Step,
        id: &str,
        tool: &str,
        asked: Option<&Value>,
    ) -> Option<(String, Option<String>)> {
        let item = self
            .0
            .items
            .iter_mut()
            .rev()
            .find(|item| item.is_call(id))?;
        let (key, turn) = (item.key.clone(), item.turn.clone());
        let Held::Call {
            body: stored,
            input,
            shown,
            ..
        } = &mut item.held
        else {
            return None;
        };
        if let Some(asked) = asked {
            *shown = true;
            if *input != hash(asked)
                && let Some(body) = body(tool, asked)
            {
                **stored = kept(&body);
                *input = hash(asked);
                step.events.push(Event::Item(ItemUpdate {
                    key: key.clone(),
                    turn: turn.clone(),
                    open: true,
                    body,
                }));
            }
        }
        Some((key, turn))
    }

    /// `key`, with a suffix when a call of this turn already had it: a tool may use an id again,
    /// and an item that ended is not written to.
    pub(super) fn new_key(&mut self, key: String) -> String {
        let used = &mut self.0.used;
        if let Some((_, times)) = used.iter_mut().find(|(used, _)| *used == key) {
            *times += 1;
            return format!("{key}~{times}");
        }
        if used.len() == MAX_USED {
            used.remove(0);
        }
        used.push((key.clone(), 1));
        key
    }

    /// The turn has spoken or called a tool.
    fn said(&mut self, something: bool) {
        if let Some(turn) = &mut self.0.turn {
            turn.said(something);
        }
    }

    /// Closes the chosen open items as stopped, in the order they were told.
    pub(super) fn close_items(&mut self, step: &mut Step, chosen: impl Fn(&OpenItem) -> bool) {
        self.0.items.retain(|item| {
            let close = chosen(item);
            if close {
                step.events.push(Event::Closed {
                    key: item.key.clone(),
                    status: ItemStatus::Stopped,
                });
            }
            !close
        });
    }
}
