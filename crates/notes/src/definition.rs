//! The definition of a database: the one `devbox-db` block of a page. It is found the
//! way the reading view finds code blocks, checked whole, and never repaired.

mod check;

// The one grammar of a number and a date, also of a stored value.
pub(crate) use check::{date, number};

use std::ops::Range;

use data_encoding::HEXLOWER;
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ts_rs::TS;

use crate::definition_json::{Json, line_of, read_json, write_definition};
use crate::ids::valid_id;
use crate::properties::CellValue;
use crate::render::OPTIONS;

const MARKER: &str = "devbox-db";
/// How much of a name or a place a problem repeats.
const MAX_SHOWN: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum FieldType {
    Text,
    Url,
    Number,
    Date,
    Checkbox,
    Select,
    Status,
    Multi,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Choice {
    pub value: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Field {
    pub key: String,
    pub r#type: FieldType,
    pub name: String,
    /// Only `select`, `status` and `multi` have them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub options: Option<Vec<Choice>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum Op {
    Is,
    Contains,
    Before,
    After,
    Between,
    Any,
    All,
    Empty,
    Filled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Filter {
    /// A field key, or `title`.
    pub key: String,
    pub op: Op,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub value: Option<CellValue>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum Dir {
    Asc,
    Desc,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Sort {
    pub key: String,
    pub dir: Dir,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
pub enum ViewType {
    Table,
    Board,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct View {
    pub id: String,
    pub name: String,
    pub r#type: ViewType,
    pub columns: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub group_by: Option<String>,
    pub filters: Vec<Filter>,
    pub sort: Vec<Sort>,
}

/// `rev` is of the whole definition, `fields_rev` of its id and fields only: the first
/// 16 characters of the SHA-256 of the rewritten text, so spacing changes neither.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
// The runs screens already have a `Definition` on the wire.
#[ts(rename = "DatabaseDefinition")]
pub struct Definition {
    pub id: String,
    pub rev: String,
    pub fields_rev: String,
    pub fields: Vec<Field>,
    pub views: Vec<View>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    OpenFence,
    TwoBlocks,
    BadJson,
    Repeated,
    UnknownVersion,
    UnknownType,
    WrongShape,
    BadName,
    UnknownName,
    Limit,
    SameId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DefinitionProblem {
    pub kind: ProblemKind,
    /// Where in the JSON, as `views[1].groupBy`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub at: Option<String>,
    /// Line of the file, from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub line: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    /// Depends on `kind`: the line of the first block for `two_blocks`, Korean text such
    /// as `65개(64개까지)` for `limit`, else what was written where it went wrong.
    pub found: Option<String>,
    /// The pages that share an ID.
    pub paths: Vec<String>,
}

pub(crate) enum Page {
    None,
    Problem {
        /// Kept when it could be read: a broken definition still takes its ID.
        id: Option<String>,
        problem: DefinitionProblem,
    },
    Ready {
        json: Json,
        definition: Definition,
        /// The bytes of the text between the two fences.
        inside: Range<usize>,
    },
}

#[cfg(test)]
thread_local! {
    /// How often a page was parsed on this thread.
    pub(crate) static PARSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `text` is a whole note, with or without a BOM.
pub(crate) fn read_page(text: &str) -> Page {
    if !text.contains(MARKER) {
        return Page::None;
    }
    let blocks = blocks(text);
    let block = match blocks.as_slice() {
        [] => return Page::None,
        [block] => block.clone(),
        [first, second, ..] => {
            let first = line_at(text, first.start).to_string();
            return broken(
                ProblemKind::TwoBlocks,
                line_at(text, second.start),
                Some(first),
            );
        }
    };
    let opened = line_at(text, block.start);
    let Some(inside) = between_fences(text, block) else {
        return broken(ProblemKind::OpenFence, opened, None);
    };
    let source = &text[inside.clone()];
    let first = line_at(text, inside.start);
    let json = match read_json(source) {
        Ok(json) => json,
        Err(problem) => {
            return Page::Problem {
                id: None,
                problem: DefinitionProblem {
                    kind: problem.kind,
                    at: problem.at.map(shown),
                    line: Some(first + problem.line - 1),
                    found: problem.found.map(shown),
                    paths: Vec::new(),
                },
            };
        }
    };
    match check::check(&json) {
        Ok((id, fields, views)) => {
            let definition = Definition {
                rev: rev(&json),
                fields_rev: fields_rev(&json),
                id,
                fields,
                views,
            };
            if serde_json::to_vec(&definition)
                .is_ok_and(|bytes| bytes.len() > crate::tree::PAGE_BYTES)
            {
                return Page::Problem {
                    id: Some(definition.id),
                    problem: page_limit(Some(opened)),
                };
            }
            Page::Ready {
                json,
                definition,
                inside,
            }
        }
        Err(bad) => {
            let at = bad.at.as_deref();
            let line = at.map_or(1, |at| line_of(source, at));
            Page::Problem {
                id: match json.member("id") {
                    Some(Json::Text(id)) if valid_id(id) => Some(id.clone()),
                    _ => None,
                },
                problem: DefinitionProblem {
                    kind: bad.kind,
                    line: Some(first + line - 1),
                    at: bad.at.map(shown),
                    found: bad.found.map(shown),
                    paths: Vec::new(),
                },
            }
        }
    }
}

pub(crate) fn page_limit(line: Option<u32>) -> DefinitionProblem {
    DefinitionProblem {
        kind: ProblemKind::Limit,
        at: Some("devbox-db".into()),
        line,
        found: Some(format!("{} KiB", crate::tree::PAGE_BYTES / 1024)),
        paths: Vec::new(),
    }
}

fn broken(kind: ProblemKind, line: u32, found: Option<String>) -> Page {
    Page::Problem {
        id: None,
        problem: DefinitionProblem {
            kind,
            at: None,
            line: Some(line),
            found,
            paths: Vec::new(),
        },
    }
}

fn shown(text: String) -> String {
    match text.char_indices().nth(MAX_SHOWN) {
        Some((end, _)) => text[..end].to_owned(),
        None => text,
    }
}

fn line_at(text: &str, byte: usize) -> u32 {
    text[..byte].bytes().filter(|&b| b == b'\n').count() as u32 + 1
}

/// The `devbox-db` fences that are not inside anything else.
fn blocks(text: &str) -> Vec<Range<usize>> {
    #[cfg(test)]
    PARSES.set(PARSES.get() + 1);
    let start = if text.starts_with('\u{feff}') { 3 } else { 0 };
    let (_, body) = crate::frontmatter::parse(&text[start..]);
    let base = text.len() - body.len();
    let mut depth = 0usize;
    let mut blocks = Vec::new();
    for (event, range) in Parser::new_ext(body, OPTIONS).into_offset_iter() {
        match event {
            Event::Start(tag) => {
                if depth == 0
                    && let Tag::CodeBlock(CodeBlockKind::Fenced(info)) = &tag
                    && info.split_whitespace().next() == Some(MARKER)
                {
                    blocks.push(base + range.start..base + range.end);
                }
                depth += 1;
            }
            Event::End(_) => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    blocks
}

/// `None` when the block has no closing fence: the parser does not say, but it would
/// have closed the block at a last line that could close it.
fn between_fences(text: &str, block: Range<usize>) -> Option<Range<usize>> {
    let source = &text[block.clone()];
    let opener = source.trim_start_matches(' ');
    let fence = opener.chars().next()?;
    let length = |line: &str| line.len() - line.trim_start_matches(fence).len();
    let inside = source.find('\n')? + 1;
    let trimmed = source.trim_end_matches(['\r', '\n']);
    let last = trimmed.rfind('\n')? + 1;
    let closer = trimmed[last..].trim_start_matches(' ');
    let closes = trimmed.len() - last - closer.len() <= 3
        && length(closer) >= length(opener)
        && closer
            .trim_start_matches(fence)
            .trim_matches([' ', '\t'])
            .is_empty();
    closes.then(|| block.start + inside..block.start + last)
}

/// The fields and views of the `json` of a [`Page::Ready`].
pub(crate) fn parts(json: &Json) -> Option<(Vec<Field>, Vec<View>)> {
    let (_, fields, views) = check::check(json).ok()?;
    Some((fields, views))
}

pub(crate) fn rev(json: &Json) -> String {
    let mut hex = HEXLOWER.encode(&Sha256::digest(write_definition(json)));
    hex.truncate(16);
    hex
}

fn fields_rev(json: &Json) -> String {
    let part = ["id", "fields"]
        .into_iter()
        .filter_map(|name| Some((name.to_owned(), json.member(name)?.clone())))
        .collect();
    rev(&Json::Object(part))
}
