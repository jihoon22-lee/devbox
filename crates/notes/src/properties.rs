//! Reads the `name: value` lines of a note's front matter without a YAML library.
//! A value is either read as both PyYAML and npm `yaml` read it, or it is
//! `Unsupported` and only its text is kept. Never a guess.

mod open;

use std::collections::HashMap;
use std::ops::Range;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use self::open::{Open, leaves_open};

/// A value as it travels between the screen and the daemon. No value is null.
/// No type is decided here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged)]
pub enum CellValue {
    Text(String),
    List(Vec<String>),
}

pub(crate) const MAX_FRONT: usize = 64 * 1024;
const MAX_RAW: usize = 200;

pub(crate) enum Front<'a> {
    None,
    Open,
    TooLarge,
    Closed(Block<'a>),
}

/// Byte positions of one line in the text that was read.
pub(crate) struct Line {
    pub start: usize,
    /// Where the content ends, before LF or CRLF.
    pub end: usize,
}

pub(crate) struct Block<'a> {
    pub text: &'a str,
    /// The lines between the two fences.
    pub lines: Vec<Line>,
    /// Where the closing fence starts.
    pub close: usize,
    entries: Vec<Entry>,
    twice: Option<(usize, u32)>,
}

impl<'a> Block<'a> {
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter()
    }

    /// The first one when a name is there twice.
    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.key == key)
    }

    /// The first repeated name with its first line and the line that repeats it.
    pub fn twice(&self) -> Option<(&str, u32, u32)> {
        let (first, again) = self.twice?;
        let entry = self.entries.get(first)?;
        Some((&entry.key, entry.line, again))
    }
}

pub(crate) struct Entry {
    pub key: String,
    /// Line of the file, from 1.
    pub line: u32,
    pub form: Form,
    pub value: Option<CellValue>,
    /// The text after the colon with its dependent lines, cut at 200 characters.
    pub raw: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Form {
    Plain,
    Double,
    Single,
    FlowList,
    BlockList,
    Empty,
    Unsupported,
}

/// `text` has no BOM and ends its lines with LF or CRLF. The fences are those of
/// `frontmatter::parse`.
pub(crate) fn read_front(text: &str) -> Front<'_> {
    let Some(rest) = text
        .strip_prefix("---\r\n")
        .or_else(|| text.strip_prefix("---\n"))
    else {
        return Front::None;
    };
    let start = text.len() - rest.len();
    let mut at = start;
    let mut lines = Vec::new();
    for raw in rest.split_inclusive('\n') {
        let content = raw.strip_suffix('\n').unwrap_or(raw);
        let content = content.strip_suffix('\r').unwrap_or(content);
        if content == "---" {
            if at - start > MAX_FRONT {
                return Front::TooLarge;
            }
            return Front::Closed(read_block(text, lines, at));
        }
        lines.push(Line {
            start: at,
            end: at + content.len(),
        });
        at += raw.len();
    }
    Front::Open
}

/// A key line and the lines that belong to it.
struct Draft {
    key: String,
    /// Index into the block's lines.
    line: usize,
    /// The text after the colon and its spaces.
    value: Range<usize>,
    /// Indented and `- ` lines, without blank and comment lines.
    dependents: Vec<usize>,
    /// Index of the last line that belongs here.
    last: usize,
    bad: bool,
}

fn read_block(text: &str, lines: Vec<Line>, close: usize) -> Block<'_> {
    let mut drafts: Vec<Draft> = Vec::new();
    // A quote or a bracket that its own indented lines may still close.
    let mut pending: Option<Open> = None;
    // Once one may run over unindented lines, nothing after it is certain.
    let mut swallowed = false;
    // Some reader breaks a line where we do not, so any key may hide there.
    let mut hidden_break = false;
    // The least indent of a line of the last key that a deeper line may go on,
    // as a plain or block scalar. What opens there may be only its text.
    let mut scalar_indent: Option<usize> = None;
    for (index, line) in lines.iter().enumerate() {
        let content = &text[line.start..line.end];
        let broken = content.contains(BREAKS);
        hidden_break |= broken && may_hide(content);
        let unindented = content.trim_start_matches(' ');
        let aside = unindented.is_empty() || unindented.starts_with('#');
        if let Some(mut open) = pending.take() {
            if aside || content.starts_with([' ', '\t']) {
                match open.feed(content) {
                    None => pending = Some(open),
                    Some(length) => {
                        let rest = content[length..].trim_start_matches([' ', '\t']);
                        swallowed |= !(rest.is_empty() || rest.starts_with('#'));
                    }
                }
                if let Some(draft) = drafts.last_mut() {
                    draft.bad = true;
                    draft.last = index;
                }
                swallowed |= broken && pending.take().is_some();
                continue;
            }
            swallowed = true;
        }
        if aside {
            // What follows the break may be an item of the key above.
            if let Some(draft) = drafts.last_mut() {
                draft.bad |= broken;
            }
            continue;
        }
        if content.starts_with([' ', '\t']) || content == "-" || content.starts_with("- ") {
            let Some(draft) = drafts.last_mut() else {
                swallowed |= leaves_open(content).is_some();
                continue;
            };
            draft.dependents.push(index);
            draft.last = index;
            let indent = content.len() - content.trim_start_matches([' ', '\t']).len();
            // The text of a `|` or `>` scalar cannot reach an unindented line.
            if !text[draft.value.clone()].starts_with(['|', '>']) {
                pending = leaves_open(content);
                if scalar_indent.is_some_and(|least| least < indent) {
                    swallowed |= pending.take().is_some();
                }
            }
            let end = content.trim_end_matches([' ', '\t']);
            if !(end.ends_with(':') || end.trim_start_matches([' ', '\t']) == "-") {
                scalar_indent = Some(scalar_indent.map_or(indent, |least| least.min(indent)));
            }
        } else if let Some((key, after)) = key_line(content) {
            let value = content[after..].trim_start_matches(' ');
            drafts.push(Draft {
                key,
                line: index,
                value: line.end - value.len()..line.end,
                dependents: Vec::new(),
                last: index,
                bad: swallowed || has_bad_char(content) || content[..after].contains('\t'),
            });
            scalar_indent = (!value.is_empty() && !value.starts_with('#')).then_some(0);
            pending = leaves_open(content);
        } else {
            if let Some(draft) = drafts.last_mut() {
                draft.bad = true;
                draft.last = index;
            }
            swallowed |= leaves_open(content).is_some();
        }
        swallowed |= broken && pending.take().is_some();
    }

    let mut entries = Vec::with_capacity(drafts.len());
    let mut seen = HashMap::new();
    let mut twice = None;
    for draft in drafts {
        // Line 1 is the opening fence. MAX_FRONT keeps the count far below u32.
        let number = draft.line as u32 + 2;
        if let Some(&first) = seen.get(&draft.key) {
            twice = twice.or(Some((first, number)));
        } else {
            seen.insert(draft.key.clone(), entries.len());
        }
        let read = if draft.bad || hidden_break {
            None
        } else {
            read_value(text, &lines, &draft)
        };
        let (form, value) = read.unwrap_or((Form::Unsupported, None));
        entries.push(Entry {
            raw: raw_text(&text[draft.value.start..lines[draft.last].end]),
            key: draft.key,
            line: number,
            form,
            value,
        });
    }
    Block {
        text,
        lines,
        close,
        entries,
        twice,
    }
}

fn raw_text(source: &str) -> String {
    // An empty first line says nothing: the value starts on the next one.
    let source = source
        .strip_prefix("\r\n")
        .or_else(|| source.strip_prefix('\n'))
        .unwrap_or(source);
    // Twice the limit is enough even if every second character is a CR.
    let head: String = source.chars().take(MAX_RAW * 2).collect();
    head.replace("\r\n", "\n").chars().take(MAX_RAW).collect()
}

/// Where PyYAML ends a line besides LF.
const BREAKS: [char; 4] = ['\r', '\u{85}', '\u{2028}', '\u{2029}'];

/// Whether the text after such a break could be a key, a fence or the opener of
/// a quote or a bracket.
fn may_hide(line: &str) -> bool {
    line.split(BREAKS).skip(1).any(|part| {
        let part = part.trim_start_matches([' ', '\t']);
        part.contains([':', '"', '\'', '[', '{'])
            || ["---", "...", "?"]
                .iter()
                .any(|start| part.starts_with(start))
    })
}

/// Characters that a reader rejects or changes when they stand raw. A tab is
/// judged where it stands: a quoted scalar may hold one.
fn has_bad_char(line: &str) -> bool {
    line.chars().any(|c| {
        (c.is_control() && c != '\t')
            || matches!(
                c,
                '\u{2028}' | '\u{2029}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}'
            )
    })
}

/// The name of a key line and where the text after its colon starts.
fn key_line(content: &str) -> Option<(String, usize)> {
    let first = content.chars().next()?;
    let (name, colon) = if matches!(first, '"' | '\'') {
        let (name, length) = quoted(content)?;
        let rest = content[length..].trim_start_matches([' ', '\t']);
        rest.starts_with(':')
            .then(|| (name, content.len() - rest.len()))?
    } else {
        let marker = ["---", "..."].iter().any(|marker| {
            content
                .strip_prefix(marker)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t']))
        });
        let spaced = matches!(
            content[first.len_utf8()..].chars().next(),
            None | Some(' ' | '\t')
        );
        if marker || ",[]{}#&*!|>%@`".contains(first) || (matches!(first, '-' | '?') && spaced) {
            return None;
        }
        let colon = content.find(':')?;
        // A tab here marks the entry bad; it is no part of the name.
        let name = content[..colon].trim_end_matches([' ', '\t']);
        if name.is_empty() || name.contains('#') {
            return None;
        }
        (name.to_owned(), colon)
    };
    let after = colon + 1;
    let rest = &content[after..];
    (rest.is_empty() || rest.starts_with([' ', '\t'])).then_some((name, after))
}

fn read_value(text: &str, lines: &[Line], draft: &Draft) -> Option<(Form, Option<CellValue>)> {
    let value = &text[draft.value.clone()];
    if draft.dependents.is_empty() {
        return if value.starts_with('[') {
            let items = flow_list(value)?;
            Some((Form::FlowList, Some(CellValue::List(items))))
        } else {
            let (form, read) = scalar(value)?;
            Some((form, read.map(CellValue::Text)))
        };
    }
    // Only a list may follow, and only below a value that is not written at all.
    if !(value.is_empty() || value.starts_with('#')) || value.contains('\t') {
        return None;
    }
    let mut indent = None;
    let mut items = Vec::new();
    for &index in &draft.dependents {
        let line = &text[lines[index].start..lines[index].end];
        let item = line.trim_start_matches(' ');
        if *indent.get_or_insert(line.len() - item.len()) != line.len() - item.len()
            || has_bad_char(line)
            || !(item == "-" || item.starts_with("- "))
        {
            return None;
        }
        items.extend(scalar(item[1..].trim_start_matches(' '))?.1);
    }
    Some((Form::BlockList, Some(CellValue::List(items))))
}

/// Only spaces, or a comment after a space, may follow a value on its line.
fn ends_line(rest: &str) -> bool {
    let after = rest.trim_start_matches(' ');
    !rest.contains('\t') && (after.is_empty() || (rest.starts_with(' ') && after.starts_with('#')))
}

/// A value written on one line, other than a flow list. `value` starts at its
/// first character that is not a space. `None` means unsupported.
fn scalar(value: &str) -> Option<(Form, Option<String>)> {
    let Some(first) = value.chars().next() else {
        return Some((Form::Empty, None));
    };
    match first {
        '"' | '\'' => {
            let (read, length) = quoted(value)?;
            let form = if first == '"' {
                Form::Double
            } else {
                Form::Single
            };
            ends_line(&value[length..]).then_some((form, Some(read)))
        }
        '#' => (!value.contains('\t')).then_some((Form::Empty, None)),
        _ => {
            if value.contains('\t') {
                return None;
            }
            let plain = value.find(" #").map_or(value, |at| &value[..at]);
            let plain = plain.trim_end_matches(' ');
            if !plain_start(plain) || plain.contains(": ") || plain.ends_with(':') {
                return None;
            }
            Some(match plain {
                "~" | "null" | "Null" | "NULL" => (Form::Empty, None),
                _ => (Form::Plain, Some(plain.to_owned())),
            })
        }
    }
}

/// Whether a plain scalar may start like this. `=` and `<<` are tags of YAML 1.1
/// that PyYAML refuses to construct.
fn plain_start(plain: &str) -> bool {
    let mut chars = plain.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let spaced = matches!(chars.next(), None | Some(' '));
    !",[]{}#&*!|>'\"%@`".contains(first)
        && !(matches!(first, '-' | '?' | ':') && spaced)
        && !matches!(plain, "=" | "<<")
}

/// The items of a `[…]` that closes on its line.
fn flow_list(value: &str) -> Option<Vec<String>> {
    let mut rest = value.strip_prefix('[')?;
    let mut items = Vec::new();
    loop {
        rest = rest.trim_start_matches(' ');
        if let Some(after) = rest.strip_prefix(']') {
            return ends_line(after).then_some(items);
        }
        if rest.starts_with(['"', '\'']) {
            let (item, length) = quoted(rest)?;
            items.push(item);
            rest = rest[length..].trim_start_matches(' ');
        } else {
            let end = rest.find([',', '[', ']', '{', '}'])?;
            let item = rest[..end].trim_end_matches(' ');
            // Inside brackets PyYAML also ends a plain scalar at `?`, and no
            // item may start with `?` or `:`.
            if !plain_start(item)
                || item.starts_with([':', '?'])
                || item.contains(['?', '\t'])
                || item.contains(" #")
                || item.contains(": ")
                || item.ends_with(':')
            {
                return None;
            }
            if !matches!(item, "~" | "null" | "Null" | "NULL") {
                items.push(item.to_owned());
            }
            rest = &rest[end..];
        }
        if let Some(after) = rest.strip_prefix(',') {
            rest = after;
        } else if !rest.starts_with(']') {
            return None;
        }
    }
}

/// Reads the quoted scalar at the start of `source`: its text and its length
/// with both quotes. `None` when it does not close or has an unknown escape.
fn quoted(source: &str) -> Option<(String, usize)> {
    let mut chars = source.chars();
    let quote = chars.next()?;
    let mut read = String::new();
    loop {
        let c = chars.next()?;
        if c == quote {
            if quote == '\'' && chars.as_str().starts_with('\'') {
                chars.next();
                read.push('\'');
                continue;
            }
            return Some((read, source.len() - chars.as_str().len()));
        }
        if c != '\\' || quote == '\'' {
            read.push(c);
            continue;
        }
        read.push(match chars.next()? {
            c @ ('"' | '\\' | '/' | ' ') => c,
            '0' => '\0',
            'a' => '\x07',
            'b' => '\x08',
            't' => '\t',
            'n' => '\n',
            'v' => '\x0b',
            'f' => '\x0c',
            'r' => '\r',
            'e' => '\x1b',
            'N' => '\u{85}',
            '_' => '\u{a0}',
            'L' => '\u{2028}',
            'P' => '\u{2029}',
            'x' => char::from_u32(hex(&mut chars, 2)?)?,
            'U' => char::from_u32(hex(&mut chars, 8)?)?,
            'u' => utf16_escape(&mut chars)?,
            _ => return None,
        });
    }
}

/// The character after `\u`. A surrogate half counts only with its other half.
fn utf16_escape(chars: &mut std::str::Chars<'_>) -> Option<char> {
    let unit = hex(chars, 4)?;
    if !(0xd800..0xdc00).contains(&unit) {
        return char::from_u32(unit);
    }
    if chars.next()? != '\\' || chars.next()? != 'u' {
        return None;
    }
    let low = hex(chars, 4)?
        .checked_sub(0xdc00)
        .filter(|low| *low < 0x400)?;
    char::from_u32(0x10000 + ((unit - 0xd800) << 10) + low)
}

fn hex(chars: &mut std::str::Chars<'_>, digits: u32) -> Option<u32> {
    (0..digits).try_fold(0, |number, _| {
        Some(number * 16 + chars.next()?.to_digit(16)?)
    })
}
