//! JSON that keeps the order of its keys and the text of its numbers, so a definition
//! can be rewritten without losing what this app does not know.

use std::collections::HashSet;

use serde_json::value::RawValue;

use crate::definition::ProblemKind;

/// A block is part of a note, so no longer than one; bounds what is built from it.
pub(crate) const MAX_BYTES: usize = devbox_documents::NOTE_LIMIT as usize;
const MAX_DEPTH: usize = 32;

/// `line` counts from the first line of the JSON.
#[derive(Debug)]
pub(crate) struct ProblemAt {
    pub kind: ProblemKind,
    pub line: u32,
    pub found: Option<String>,
    /// The member that is repeated.
    pub at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    Number(String),
    Text(String),
    List(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    /// The value of a member of an object.
    pub(crate) fn member(&self, name: &str) -> Option<&Json> {
        match self {
            Json::Object(members) => members.iter().find(|(n, _)| n == name).map(|(_, v)| v),
            _ => None,
        }
    }
}

pub(crate) fn read_json(source: &str) -> Result<Json, ProblemAt> {
    if source.len() > MAX_BYTES {
        let found = format!("{}바이트({MAX_BYTES}바이트까지)", source.len());
        return Err(problem(ProblemKind::Limit, 1, Some(found)));
    }
    // serde_json checks the syntax without recursion; the walk below relies on it.
    serde_json::from_str::<&RawValue>(source).map_err(|error| {
        // An end of input is reported on the empty line after the last one.
        let last = source.trim_end().split('\n').count();
        problem(
            ProblemKind::BadJson,
            error.line().clamp(1, last) as u32,
            None,
        )
    })?;
    Walk::new(source, None).value(1)
}

/// The line of the member or item `at` names (`views[1].groupBy`), or of the nearest
/// one around it that is there.
pub(crate) fn line_of(source: &str, at: &str) -> u32 {
    let mut walk = Walk::new(source, Some(at));
    // Only the lines passed on the way matter.
    let _ = walk.value(1);
    walk.found
}

fn problem(kind: ProblemKind, line: u32, found: Option<String>) -> ProblemAt {
    ProblemAt {
        kind,
        line,
        found,
        at: None,
    }
}

struct Walk<'a> {
    source: &'a str,
    at: usize,
    line: u32,
    path: String,
    seek: Option<&'a str>,
    found: u32,
}

impl<'a> Walk<'a> {
    fn new(source: &'a str, seek: Option<&'a str>) -> Self {
        Walk {
            source,
            at: 0,
            line: 1,
            path: String::new(),
            seek,
            found: 1,
        }
    }

    /// The next byte that is not white space.
    fn peek(&mut self) -> Option<u8> {
        while let Some(&byte) = self.source.as_bytes().get(self.at) {
            if !matches!(byte, b' ' | b'\t' | b'\r' | b'\n') {
                return Some(byte);
            }
            self.line += u32::from(byte == b'\n');
            self.at += 1;
        }
        None
    }

    fn broken(&self) -> ProblemAt {
        problem(ProblemKind::BadJson, self.line, None)
    }

    /// `depth` counts the lists and objects down to this value.
    fn value(&mut self, depth: usize) -> Result<Json, ProblemAt> {
        let open = self.peek().ok_or_else(|| self.broken())?;
        if matches!(open, b'{' | b'[') && depth > MAX_DEPTH {
            let found = format!("{depth}겹({MAX_DEPTH}겹까지)");
            return Err(problem(ProblemKind::Limit, self.line, Some(found)));
        }
        match open {
            b'{' => {
                let mut members = Vec::new();
                let mut names = HashSet::new();
                self.at += 1;
                while self.next_in(b'}')? {
                    let line = self.line;
                    let name = self.string()?;
                    if self.peek() == Some(b':') {
                        self.at += 1;
                    }
                    let outer = self.path.len();
                    if outer > 0 {
                        self.path.push('.');
                    }
                    self.path.push_str(&name);
                    self.pass(line);
                    if !names.insert(name.clone()) {
                        return Err(ProblemAt {
                            kind: ProblemKind::Repeated,
                            line,
                            found: Some(name),
                            at: Some(self.path.clone()),
                        });
                    }
                    members.push((name, self.value(depth + 1)?));
                    self.path.truncate(outer);
                }
                Ok(Json::Object(members))
            }
            b'[' => {
                let mut items = Vec::new();
                self.at += 1;
                while self.next_in(b']')? {
                    let outer = self.path.len();
                    self.path.push_str(&format!("[{}]", items.len()));
                    self.pass(self.line);
                    items.push(self.value(depth + 1)?);
                    self.path.truncate(outer);
                }
                Ok(Json::List(items))
            }
            b'"' => self.string().map(Json::Text),
            _ => {
                let rest = &self.source[self.at..];
                let length = rest
                    .find([',', ']', '}', ' ', '\t', '\r', '\n'])
                    .unwrap_or(rest.len());
                self.at += length;
                match &rest[..length] {
                    "" => Err(self.broken()),
                    "null" => Ok(Json::Null),
                    "true" => Ok(Json::Bool(true)),
                    "false" => Ok(Json::Bool(false)),
                    number => Ok(Json::Number(number.to_owned())),
                }
            }
        }
    }

    /// Steps over a comma. `false` after the closer.
    fn next_in(&mut self, close: u8) -> Result<bool, ProblemAt> {
        if self.peek() == Some(b',') {
            self.at += 1;
        }
        match self.peek() {
            Some(byte) if byte == close => {
                self.at += 1;
                Ok(false)
            }
            Some(_) => Ok(true),
            None => Err(self.broken()),
        }
    }

    fn string(&mut self) -> Result<String, ProblemAt> {
        let start = self.at;
        let bytes = self.source.as_bytes();
        self.at += 1;
        while let Some(&byte) = bytes.get(self.at) {
            self.at += if byte == b'\\' { 2 } else { 1 };
            if byte == b'"' {
                break;
            }
        }
        // Half a surrogate pair passes the syntax check and fails here.
        self.source
            .get(start..self.at)
            .and_then(|quoted| serde_json::from_str(quoted).ok())
            .ok_or_else(|| self.broken())
    }

    fn pass(&mut self, line: u32) {
        let around = self.seek.is_some_and(|seek| {
            seek.strip_prefix(self.path.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '[']))
        });
        if around {
            self.found = line;
        }
    }
}

type Members = [(String, Json)];

/// The lines of a definition in the one form this app writes, with a last newline.
pub(crate) fn write_definition(json: &Json) -> String {
    let mut out = match json {
        Json::Object(top) => {
            let lines: Vec<String> = ordered(top, &["version", "id", "fields", "views"])
                .into_iter()
                .map(|(name, value)| {
                    let value = match (name, value) {
                        ("fields", Json::List(items)) => lined(items, "  ", field),
                        ("views", Json::List(items)) => lined(items, "  ", view),
                        _ => inline(value),
                    };
                    format!("  {}: {value}", quoted(name))
                })
                .collect();
            if lines.is_empty() {
                "{}".to_owned()
            } else {
                format!("{{\n{}\n}}", lines.join(",\n"))
            }
        }
        other => inline(other),
    };
    out.push('\n');
    out
}

/// One item per line, two spaces deeper than `indent`.
fn lined(items: &[Json], indent: &str, write: fn(&Json) -> String) -> String {
    if items.is_empty() {
        return "[]".to_owned();
    }
    let lines: Vec<String> = items
        .iter()
        .map(|item| format!("{indent}  {}", write(item)))
        .collect();
    format!("[\n{}\n{indent}]", lines.join(",\n"))
}

fn field(json: &Json) -> String {
    let Json::Object(members) = json else {
        return inline(json);
    };
    braced(
        ordered(members, &["key", "type", "name", "options"])
            .into_iter()
            .map(|(name, value)| match (name, value) {
                ("options", Json::List(items)) => (name, lined(items, "    ", option)),
                _ => (name, inline(value)),
            }),
    )
}

fn option(json: &Json) -> String {
    known(json, &["value", "name"])
}

fn view(json: &Json) -> String {
    let Json::Object(members) = json else {
        return inline(json);
    };
    let board = members
        .iter()
        .any(|(name, value)| name == "type" && matches!(value, Json::Text(t) if t == "board"));
    // A list that is not written is an empty one; a board writes no empty columns.
    let empty = Json::List(Vec::new());
    let order: &[&str] = if board {
        &[
            "id", "name", "type", "groupBy", "columns", "filters", "sort",
        ]
    } else {
        &[
            "id", "name", "type", "columns", "groupBy", "filters", "sort",
        ]
    };
    let mut all: Vec<(&str, &Json)> = members
        .iter()
        .map(|(name, value)| (name.as_str(), value))
        .filter(|(name, value)| !(board && *name == "columns" && **value == empty))
        .collect();
    let lists: &[&str] = if board {
        &["filters", "sort"]
    } else {
        &["columns", "filters", "sort"]
    };
    for &list in lists {
        if !members.iter().any(|(name, _)| name == list) {
            all.push((list, &empty));
        }
    }
    all.sort_by_key(|(name, _)| rank(order, name));
    braced(all.into_iter().map(|(name, value)| {
        let value = match (name, value) {
            ("filters", Json::List(items)) => listed(items.iter().map(filter)),
            ("sort", Json::List(items)) => listed(items.iter().map(sort)),
            _ => inline(value),
        };
        (name, value)
    }))
}

fn filter(json: &Json) -> String {
    known(json, &["key", "op", "value"])
}

fn sort(json: &Json) -> String {
    known(json, &["key", "dir"])
}

/// An object on one line with the known names first.
fn known(json: &Json, order: &[&str]) -> String {
    match json {
        Json::Object(members) => braced(
            ordered(members, order)
                .into_iter()
                .map(|(name, value)| (name, inline(value))),
        ),
        other => inline(other),
    }
}

/// Unknown names keep their order after the known ones: the sort is stable.
fn ordered<'a>(members: &'a Members, order: &[&str]) -> Vec<(&'a str, &'a Json)> {
    let mut all: Vec<(&str, &Json)> = members
        .iter()
        .map(|(name, value)| (name.as_str(), value))
        .collect();
    all.sort_by_key(|(name, _)| rank(order, name));
    all
}

fn rank(order: &[&str], name: &str) -> usize {
    order
        .iter()
        .position(|known| *known == name)
        .unwrap_or(order.len())
}

fn braced<'a>(members: impl Iterator<Item = (&'a str, String)>) -> String {
    let parts: Vec<String> = members
        .map(|(name, value)| format!("{}: {value}", quoted(name)))
        .collect();
    if parts.is_empty() {
        "{}".to_owned()
    } else {
        format!("{{ {} }}", parts.join(", "))
    }
}

fn listed(items: impl Iterator<Item = String>) -> String {
    format!("[{}]", items.collect::<Vec<_>>().join(", "))
}

fn inline(json: &Json) -> String {
    match json {
        Json::Null => "null".to_owned(),
        Json::Bool(value) => value.to_string(),
        Json::Number(text) => text.clone(),
        Json::Text(text) => quoted(text),
        Json::List(items) => listed(items.iter().map(inline)),
        Json::Object(members) => braced(
            members
                .iter()
                .map(|(name, value)| (name.as_str(), inline(value))),
        ),
    }
}

fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
