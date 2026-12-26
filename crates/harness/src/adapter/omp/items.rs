//! What omp says about a tool call, where it differs from what Pi says.

use crate::adapter::rpc::items::{ToolLine, ToolResult, path};
use crate::adapter::rpc::wire::odd;
use crate::model::text::{clean, patch, visible};
use crate::model::{ChatFile, ChatFileChange, ChatItemBody, ChatOutput, ItemStatus};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;
use std::path::Path;

/// What starts a file in the input of omp's own `edit`.
const OPEN: &str = "@@:open ";

#[derive(Default, Deserialize)]
#[serde(default)]
struct Args {
    #[serde(deserialize_with = "odd")]
    input: String,
    #[serde(deserialize_with = "odd")]
    path: String,
}

/// Whether this is surely the path of a file. omp reads the others its own way: a row of a
/// database (`app.db:users:1`), a service (`[proc://dev/kill]`), a file outside the folder
/// (`@/…`, `C:\…`).
pub(super) fn plain(path: &str) -> bool {
    !path.starts_with(['@', '[']) && !path.contains(':')
}

/// A path without the brackets omp takes off around a whole one, and without the tag of a file
/// after the last `#` in them.
pub(super) fn unwrapped(path: &str) -> &str {
    let inner = path.trim_end().strip_prefix('[');
    let Some(inner) = inner.and_then(|rest| rest.strip_suffix(']')) else {
        return path;
    };
    let named = match inner.rsplit_once('#') {
        Some((named, tag)) => {
            let tagged = tag.len() == 4 && tag.bytes().all(|byte| byte.is_ascii_hexdigit());
            tagged.then_some(named)
        }
        None => Some(inner),
    };
    named.filter(|named| !named.is_empty()).unwrap_or(path)
}

/// The paths in an input of omp's `edit`, as they are written there. None when it is given in
/// another way than omp's own.
pub(super) fn opened(input: &str) -> Vec<String> {
    let blank = |line: &&str| line.trim().is_empty();
    let mut lines = input.lines().skip_while(blank).peekable();
    if !lines.peek().is_some_and(|line| line.starts_with(OPEN)) {
        return Vec::new();
    }
    let read = |named: &str| {
        let quoted = named.starts_with('"').then(|| serde_json::from_str(named));
        match quoted {
            Some(Ok(read)) => read,
            _ => named.to_owned(),
        }
    };
    let named = lines.filter_map(|line| line.strip_prefix(OPEN));
    let named = named.map(|named| read(named.trim()));
    named.filter(|named| !named.is_empty()).collect()
}

/// Where omp edits a path. It drops an `@` before one that is not of the folder. One with a
/// colon it reads its own way, so that is shown as it is written.
fn placed(folder: &Path, named: &str) -> String {
    let named = unwrapped(named);
    if named.contains(':') {
        return named.to_owned();
    }
    let bare = named.strip_prefix('@');
    let bare = bare.filter(|rest| rest.starts_with(['/', '~']));
    path(folder, bare.unwrap_or(named))
}

/// omp's `Draw`.
pub(super) fn draw(line: &ToolLine, folder: &Path) -> Option<ChatItemBody> {
    let args = line.args.as_deref().map(RawValue::get)?;
    let said: Args = object(Some(args));
    let status = ItemStatus::Running;
    match line.tool_name.as_str() {
        "edit" => {
            let mut files: Vec<ChatFile> = Vec::new();
            for named in opened(&said.input) {
                let shown = visible(&placed(folder, &named));
                if files.iter().all(|file| file.path != shown) {
                    files.push(changed(shown, ChatFileChange::Edit, String::new()));
                }
            }
            (!files.is_empty()).then_some(ChatItemBody::Files {
                files,
                more: 0,
                status,
            })
        }
        // No file of the folder: writing to `proc://<name>/kill` stops a service.
        "write" if !plain(&said.path) => Some(ChatItemBody::Tool {
            name: visible(&line.tool_name),
            server: None,
            input: visible(args),
            output: ChatOutput::default(),
            status,
        }),
        _ => None,
    }
}

fn changed(path: String, change: ChatFileChange, diff: String) -> ChatFile {
    ChatFile {
        path,
        change,
        diff,
        left_out: 0,
    }
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Details {
    #[serde(deserialize_with = "odd")]
    exit_code: Option<i32>,
    #[serde(deserialize_with = "odd")]
    trace: Traced,
    #[serde(deserialize_with = "odd")]
    meta: Meta,
    #[serde(deserialize_with = "odd")]
    per_file_results: Vec<PerFile>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Traced {
    #[serde(deserialize_with = "odd")]
    status: Option<i32>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Meta {
    #[serde(deserialize_with = "odd")]
    truncation: Truncation,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Truncation {
    #[serde(deserialize_with = "odd")]
    elided_bytes: u64,
}

/// One changed file. `details` itself has this shape when there is one.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PerFile {
    #[serde(deserialize_with = "odd")]
    path: Option<String>,
    #[serde(deserialize_with = "odd")]
    diff: Option<String>,
    #[serde(deserialize_with = "odd")]
    op: String,
    #[serde(rename = "move", deserialize_with = "odd")]
    moved: Option<String>,
    #[serde(deserialize_with = "odd")]
    source_path: Option<String>,
}

impl PerFile {
    fn file(self) -> Option<ChatFile> {
        let path = self.path?;
        let (path, change) = match (self.moved, self.op.as_str()) {
            (Some(to), _) => {
                let from = self.source_path.unwrap_or(path);
                let to = visible(&to);
                (from, ChatFileChange::Move { to })
            }
            (None, "create") => (path, ChatFileChange::Add),
            (None, "delete") => (path, ChatFileChange::Delete),
            (None, _) => (path, ChatFileChange::Edit),
        };
        let diff = patch(&numbered(&self.diff.unwrap_or_default()));
        Some(changed(visible(&path), change, diff))
    }
}

fn object<T: DeserializeOwned + Default>(raw: Option<&str>) -> T {
    let object = raw.filter(|raw| raw.starts_with('{'));
    object
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_default()
}

/// The files a result says were changed.
fn files(result: &ToolResult) -> Vec<ChatFile> {
    let raw = result.details.as_deref().map(RawValue::get);
    let listed = object::<Details>(raw).per_file_results;
    if !listed.is_empty() {
        return listed.into_iter().filter_map(PerFile::file).collect();
    }
    let one: PerFile = object(raw);
    let whole = one.diff.is_some();
    whole.then(|| one.file()).flatten().into_iter().collect()
}

/// omp's `Fill`.
pub(super) fn fill(body: &mut ChatItemBody, result: &ToolResult) {
    let printed = |left_out| ChatOutput {
        text: clean(&result.text),
        left_out,
    };
    match body {
        ChatItemBody::Command {
            output, exit_code, ..
        } => {
            let details: Details = object(result.details.as_deref().map(RawValue::get));
            // What omp adds of the time and the status stays.
            *output = printed(details.meta.truncation.elided_bytes);
            *exit_code = details.exit_code.or(details.trace.status);
        }
        // Only the tool that edits: another may put a `path` and a `diff` in its details.
        ChatItemBody::Tool {
            name,
            output,
            status,
            ..
        } if name == "edit" => {
            let files = files(result);
            if files.is_empty() {
                *output = printed(0);
            } else {
                *body = ChatItemBody::Files {
                    files,
                    more: 0,
                    status: *status,
                };
            }
        }
        ChatItemBody::Files { files: shown, .. } => {
            let files = files(result);
            if !files.is_empty() {
                *shown = files;
            }
        }
        ChatItemBody::Tool { output, .. } => *output = printed(0),
        _ => {}
    }
}

/// The lines of one side of a hunk: where it starts and how many it has.
#[derive(Clone, Copy)]
struct Side {
    start: i64,
    lines: i64,
}

impl Side {
    fn next(self) -> i64 {
        self.start + self.lines
    }

    /// As a unified diff writes it: a side without lines starts on the line before.
    fn head(self) -> String {
        let start = self.start - i64::from(self.lines == 0);
        format!("{start},{}", self.lines)
    }
}

struct Hunk {
    old: Side,
    new: Side,
    text: String,
}

/// omp's numbered lines as a unified diff.
pub(super) fn numbered(diff: &str) -> String {
    let mut out = String::new();
    let mut open: Option<Hunk> = None;
    // New lines minus old lines of the hunks before.
    let mut moved = 0;
    let mut close = |hunk: Option<Hunk>, moved: &mut i64| {
        if let Some(Hunk { old, new, text }) = hunk {
            *moved += new.lines - old.lines;
            out += &format!("@@ -{} +{} @@\n{text}", old.head(), new.head());
        }
    };
    // Not `lines`: a carriage return is part of the file.
    for line in diff.split('\n') {
        let read = || {
            let mark = line.chars().next().filter(|c| " +-".contains(*c))?;
            let (number, text) = line[1..].split_once('|')?;
            // A number that no file reaches would overflow the counting.
            let number: u32 = number.trim().parse().ok()?;
            Some((mark, i64::from(number), text))
        };
        let Some((mark, number, text)) = read() else {
            close(open.take(), &mut moved);
            continue;
        };
        let added = mark == '+';
        let follows = |hunk: &Hunk| {
            number
                == if added {
                    hunk.new.next()
                } else {
                    hunk.old.next()
                }
        };
        if !open.as_ref().is_some_and(follows) {
            close(open.take(), &mut moved);
            let side = |start| Side { start, lines: 0 };
            let (old, new) = if added {
                (number - moved, number)
            } else {
                (number, number + moved)
            };
            open = Some(Hunk {
                old: side(old),
                new: side(new),
                text: String::new(),
            });
        }
        if let Some(hunk) = &mut open {
            hunk.old.lines += i64::from(!added);
            hunk.new.lines += i64::from(mark != '-');
            hunk.text.push(mark);
            hunk.text += text;
            hunk.text.push('\n');
        }
    }
    close(open.take(), &mut moved);
    out
}
