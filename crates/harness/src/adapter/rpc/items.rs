//! One tool call, from its start line to its end line.

use super::grown::{Change, Grown};
use super::wire::{Line, odd, said};
use crate::adapter::diff::whole;
use crate::adapter::{Event, ItemUpdate, Step};
use crate::model::text::{Cleaner, clean, patch, visible};
use crate::model::{ChatFile, ChatFileChange, ChatItemBody, ChatOutput, ItemStatus};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::path::Path;

/// How much of the arguments of a running call is kept.
const MAX_INPUT: usize = 256 * 1024;
/// How a mark ends where omp left out a part of a text to fit a line.
pub const ELIDED: &str = "chars elided for RPC frame]";
/// How the last text of a list ends that omp shortened.
pub const ELIDED_ITEMS: &str = "items elided for RPC frame]";
/// The key omp puts into an object that it took others out of.
pub const ELIDED_KEYS: &str = "rpcFrameElidedKeys";

/// Whether omp left out a part of these arguments.
fn shortened(args: &str) -> bool {
    [ELIDED, ELIDED_ITEMS]
        .iter()
        .any(|mark| args.contains(mark))
        || args.contains(&format!("\"{ELIDED_KEYS}\":"))
}

/// `tool_execution_start`, `_update` and `_end`.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ToolLine {
    #[serde(deserialize_with = "odd")]
    pub tool_call_id: String,
    #[serde(deserialize_with = "odd")]
    pub tool_name: String,
    #[serde(deserialize_with = "odd")]
    pub args: Option<Box<RawValue>>,
    #[serde(deserialize_with = "odd")]
    pub partial_result: ToolResult,
    #[serde(deserialize_with = "odd")]
    pub result: ToolResult,
    #[serde(deserialize_with = "odd")]
    pub is_error: bool,
    /// A character of it was lost, so what is shown of its arguments is not all it does.
    #[serde(skip)]
    pub mended: bool,
    /// Said by the tool that has tiers.
    #[serde(skip)]
    pub tier: Option<Tier>,
}

impl ToolLine {
    pub fn of(line: &Line<'_>) -> Self {
        Self {
            mended: line.mended(),
            ..line.read()
        }
    }
}

/// Also what a message of the role `toolResult` holds.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ToolResult {
    #[serde(rename = "content", deserialize_with = "said")]
    pub text: String,
    #[serde(deserialize_with = "odd")]
    pub details: Option<Box<RawValue>>,
    #[serde(deserialize_with = "odd")]
    pub structured_content: Option<Box<RawValue>>,
}

/// Puts a finished result into the item the call was started with. Each tool has its own.
pub type Fill = fn(&mut ChatItemBody, &ToolResult);

/// The item of a starting call where a tool differs from what `Talk::begin` draws. `None`: as it
/// draws it.
pub type Draw = fn(&ToolLine, folder: &Path) -> Option<ChatItemBody>;

/// How far a call that writes reaches, from what omp asks about least. omp keeps what the user
/// allowed for a conversation by tool and tier. Pi has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tier {
    Unasked,
    /// Files of this computer.
    Files,
    /// A running service or another computer.
    Beyond,
    /// Where it writes was not said, or in a way that is not known here.
    Unplaced,
}

/// A call that has not ended.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Call {
    pub key: String,
    pub turn: Option<String>,
    /// The tool's own name of it.
    pub name: String,
    /// The item as it was started, within its limits.
    pub body: Option<ChatItemBody>,
    /// The JSON of the arguments as it came, at most 256 KiB. Shown only through `visible`.
    pub input: String,
    /// `input` is not all of it: over its limit, cut by omp already, or with a character lost.
    pub cut: bool,
    /// From all of its arguments, also those that are not kept.
    pub tier: Option<Tier>,
    /// The user was asked about this call or one made inside it.
    pub asked: bool,
    /// The user refused it.
    pub denied: bool,
    grown: Grown,
    cleaner: Cleaner,
}

impl Call {
    /// A call and the event that opens its item. A path of it is placed in `folder`.
    pub fn started(
        step: &mut Step,
        line: &ToolLine,
        folder: &Path,
        draw: Draw,
        key: String,
        turn: Option<String>,
    ) -> Self {
        let args = line.args.as_deref().map(RawValue::get);
        let drawn = draw(line, folder);
        let mut body = drawn.unwrap_or_else(|| body(&line.tool_name, args, folder));
        body.bound();
        let mut input = args.unwrap_or_default().to_owned();
        let cut = line.mended || input.len() > MAX_INPUT || shortened(&input);
        input.truncate(input.floor_char_boundary(MAX_INPUT));
        let call = Self {
            key,
            turn,
            name: line.tool_name.clone(),
            body: Some(body.clone()),
            input,
            cut,
            tier: line.tier,
            ..Self::default()
        };
        call.tell(step, true, body);
        call
    }

    fn tell(&self, step: &mut Step, open: bool, body: ChatItemBody) {
        step.events.push(Event::Item(ItemUpdate {
            key: self.key.clone(),
            turn: self.turn.clone(),
            open,
            body,
        }));
    }

    /// Shows what is new of the output of a running call.
    pub fn grow(&mut self, step: &mut Step, text: &str) {
        // Changed files are shown when the call ends, not what it prints until then.
        if !matches!(
            self.body,
            Some(ChatItemBody::Command { .. } | ChatItemBody::Tool { .. })
        ) {
            return;
        }
        match self.grown.step(text) {
            Change::Same => {}
            Change::More(more) => {
                let text = self.cleaner.push(more);
                if !text.is_empty() {
                    step.events.push(Event::Append {
                        key: self.key.clone(),
                        text,
                    });
                }
            }
            Change::All => {
                self.cleaner = Cleaner::default();
                let text = self.cleaner.push(text);
                let mut body = self.body.clone();
                if let Some(
                    ChatItemBody::Command { output, .. } | ChatItemBody::Tool { output, .. },
                ) = &mut body
                {
                    *output = ChatOutput { text, left_out: 0 };
                }
                if let Some(mut body) = body {
                    body.bound();
                    self.tell(step, true, body);
                }
            }
        }
    }

    /// The closed item of a call the user refused, as it was started: the text of its result is
    /// said to the model.
    pub fn refuse(&self, step: &mut Step) {
        if let Some(mut body) = self.body.clone() {
            body.end(ItemStatus::Refused);
            self.tell(step, false, body);
        }
    }

    /// The closed item with this result. The call can be told again: work of omp ends after its
    /// call.
    pub fn finish(&self, step: &mut Step, result: &ToolResult, status: ItemStatus, fill: Fill) {
        let Some(mut body) = self.body.clone() else {
            return;
        };
        body.end(status);
        fill(&mut body, result);
        // Changed files have no place for why they were not changed, or for an edit that says
        // nothing of what it changed.
        let bare = |file: &ChatFile| file.change == ChatFileChange::Edit && file.diff.is_empty();
        let shows_nothing = matches!(&body, ChatItemBody::Files { files, .. }
            if status == ItemStatus::Failed
                || status == ItemStatus::Done && files.iter().any(bare));
        if shows_nothing {
            body = ChatItemBody::Tool {
                name: visible(&self.name),
                server: None,
                input: visible(&self.input),
                output: ChatOutput {
                    text: clean(&result.text),
                    left_out: 0,
                },
                status,
            };
        }
        body.bound();
        self.tell(step, false, body);
    }
}

/// The arguments of the calls that have an item of their own.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Args {
    #[serde(deserialize_with = "odd")]
    command: Option<String>,
    #[serde(deserialize_with = "odd")]
    path: Option<String>,
    #[serde(deserialize_with = "odd")]
    content: Option<String>,
}

/// Whether this is `<name>://…`, which names no file of the folder.
pub fn addressed(path: &str) -> bool {
    path.split_once("://").is_some_and(|(name, _)| {
        let of_a_scheme = |byte: u8| byte.is_ascii_alphanumeric() || b"+.-".contains(&byte);
        !name.is_empty() && name.bytes().all(of_a_scheme)
    })
}

/// Whether Pi takes this path as it is written. It drops an `@` in front and resolves `file://`,
/// so either may leave the folder.
fn as_written(path: &str) -> bool {
    !path.starts_with('@') && !path.starts_with("file://")
}

/// The path as it is shown: joined to the folder when it is relative; `~…` and `<name>://…` stay.
pub fn path(folder: &Path, said: &str) -> String {
    if addressed(said) || said.starts_with('~') {
        said.to_owned()
    } else {
        folder.join(said).to_string_lossy().into_owned()
    }
}

/// The item of a call that starts. An extension may use the name of a tool of its own, so
/// arguments of another shape are shown as they are.
fn body(name: &str, args: Option<&str>, folder: &Path) -> ChatItemBody {
    // A struct would also be read from an array, field by field.
    let said: Args = args
        .filter(|args| args.starts_with('{'))
        .and_then(|args| serde_json::from_str(args).ok())
        .unwrap_or_default();
    let status = ItemStatus::Running;
    let file = |said: &str, change, diff: String| ChatItemBody::Files {
        files: vec![ChatFile {
            path: visible(&path(folder, said)),
            change,
            diff,
            left_out: 0,
        }],
        more: 0,
        status,
    };
    match (name, said) {
        (
            "bash",
            Args {
                command: Some(command),
                ..
            },
        ) => ChatItemBody::Command {
            command: visible(&command),
            folder: Some(visible(&folder.to_string_lossy())),
            output: ChatOutput::default(),
            exit_code: None,
            status,
        },
        (
            "write",
            Args {
                path: Some(path),
                content: Some(content),
                ..
            },
        ) if as_written(&path) => {
            // First, since `whole` takes the line endings apart.
            let written = patch(&content);
            file(&path, ChatFileChange::Write, whole(&written, '+'))
        }
        (
            "edit",
            Args {
                path: Some(path), ..
            },
        ) if as_written(&path) => file(&path, ChatFileChange::Edit, String::new()),
        _ => ChatItemBody::Tool {
            name: visible(name),
            server: None,
            input: visible(args.unwrap_or_default()),
            output: ChatOutput::default(),
            status,
        },
    }
}
