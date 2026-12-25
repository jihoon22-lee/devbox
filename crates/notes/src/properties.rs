//! Reads the `name: value` lines of a note's front matter without a YAML library.
//! A value is either read as both PyYAML and npm `yaml` read it, or it is
//! `Unsupported` and only its text is kept. Never a guess.

mod open;
mod shape;

use std::collections::HashMap;
use std::ops::Range;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use self::shape::{aside, key_is_certain, loose_is_certain};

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
    /// The line because of which a new key before the closing fence would not be
    /// certain, would name a key twice for YAML or would make it refuse the text.
    pub no_new_key: Option<u32>,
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
    /// Where the value stands on the key line, without spaces and comment. Empty
    /// when nothing is written there.
    pub at: Range<usize>,
    /// What a list holds, in the order of the file.
    pub items: Vec<Item>,
}

pub(crate) struct Item {
    /// `None` when the item is null: it is no part of the value.
    pub text: Option<String>,
    /// In a block line with a comment, just the dash through the spaces before #.
    pub before_comment: Option<Range<usize>>,
    /// The item inside the brackets, or its whole line in a block list.
    pub at: Range<usize>,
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
    let contents: Vec<&str> = lines
        .iter()
        .map(|line| &text[line.start..line.end])
        .collect();
    let mut drafts: Vec<Draft> = Vec::new();
    // Something from here on may run over unindented lines: nothing after it is certain.
    let mut open = None;
    // Some reader breaks a line here where we do not, so any key may hide there.
    let mut hidden_break = None;
    // The first line that is not `name: value` and may hold, for some reader, the
    // start of a mapping or a list, a key or the end of the document.
    let mut foreign = None;
    // The first line of the key or the stray line that the lines below go with.
    let mut head = contents.iter().position(|line| !aside(line)).unwrap_or(0);
    let mut head_is_key = false;
    for (index, &content) in contents.iter().enumerate() {
        let broken = content.contains(BREAKS);
        if broken && may_hide(content) {
            hidden_break.get_or_insert(index);
        }
        if aside(content) {
            // What follows the break may be an item of the key above.
            if let Some(draft) = drafts.last_mut() {
                draft.bad |= broken;
            } else if broken {
                foreign.get_or_insert(index);
            }
            continue;
        }
        if content.starts_with([' ', '\t']) || content == "-" || content.starts_with("- ") {
            // npm `yaml` refuses a line of only a tab once a key follows it.
            let tab = content.starts_with('\t') && content.trim_matches([' ', '\t']).is_empty();
            if drafts.is_empty() || tab {
                foreign.get_or_insert(index);
            }
            if let Some(draft) = drafts.last_mut() {
                draft.dependents.push(index);
                draft.last = index;
            }
            continue;
        }
        if !certain(&contents[head..index], head_is_key) {
            open.get_or_insert(head);
        }
        head = index;
        let key = key_line(content);
        head_is_key = key.is_some();
        if let Some((key, after)) = key {
            let value = content[after..].trim_start_matches(' ');
            let end = lines[index].end;
            drafts.push(Draft {
                key,
                line: index,
                value: end - value.len()..end,
                dependents: Vec::new(),
                last: index,
                bad: open.is_some() || has_bad_char(content) || content[..after].contains('\t'),
            });
        } else if let Some(draft) = drafts.last_mut() {
            draft.bad = true;
            draft.last = index;
            if broken || is_marker(content) || content.starts_with(['?', '&', '*', '!']) {
                foreign.get_or_insert(index);
            }
        } else {
            foreign.get_or_insert(index);
        }
    }
    if !certain(&contents[head..], head_is_key) {
        open.get_or_insert(head);
    }
    // Line 1 is the opening fence. MAX_FRONT keeps the count far below u32.
    let number = |index: usize| index as u32 + 2;

    let mut entries = Vec::with_capacity(drafts.len());
    let mut seen = HashMap::new();
    let mut twice = None;
    for draft in drafts {
        let line = number(draft.line);
        if let Some(&first) = seen.get(&draft.key) {
            twice = twice.or(Some((first, line)));
        } else {
            seen.insert(draft.key.clone(), entries.len());
        }
        let read = if draft.bad || hidden_break.is_some() {
            None
        } else {
            read_value(text, &lines, close, &draft)
        };
        let read = read.unwrap_or(Read {
            form: Form::Unsupported,
            value: None,
            length: 0,
            items: Vec::new(),
        });
        entries.push(Entry {
            raw: raw_text(&text[draft.value.start..lines[draft.last].end]),
            key: draft.key,
            line,
            form: read.form,
            value: read.value,
            at: draft.value.start..draft.value.start + read.length,
            items: read.items,
        });
    }
    let first = [foreign, open, hidden_break].into_iter().flatten().min();
    Block {
        text,
        lines,
        close,
        no_new_key: first.map(number),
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

/// Whether the keys after these lines, a key or a stray line with what goes
/// with it, can be read.
fn certain(lines: &[&str], is_key: bool) -> bool {
    match lines.split_first() {
        Some((&first, body)) if is_key => key_line(first).is_some_and(|(_, after)| {
            key_is_certain(first, first[after..].trim_start_matches([' ', '\t']), body)
        }),
        _ => loose_is_certain(lines),
    }
}

/// Where PyYAML ends a line besides LF.
const BREAKS: [char; 4] = ['\r', '\u{85}', '\u{2028}', '\u{2029}'];

/// Whether the text after such a break could be a key, a fence, a comment or the
/// opener of a quote or a bracket.
fn may_hide(line: &str) -> bool {
    line.split(BREAKS).skip(1).any(|part| {
        let part = part.trim_start_matches([' ', '\t']);
        part.contains([':', '"', '\'', '[', '{', '#'])
            || ["---", "...", "?"]
                .iter()
                .any(|start| part.starts_with(start))
    })
}

/// Characters that a reader rejects or changes when they stand raw. A tab is
/// judged where it stands: a quoted scalar may hold one.
fn has_bad_char(line: &str) -> bool {
    line.chars().any(|c| c != '\t' && is_bad(c))
}

pub(crate) fn is_bad(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{2028}' | '\u{2029}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}'
        )
}

/// A line that starts or ends a YAML document.
fn is_marker(line: &str) -> bool {
    ["---", "..."].iter().any(|marker| {
        line.strip_prefix(marker)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t']))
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
        let spaced = matches!(
            content[first.len_utf8()..].chars().next(),
            None | Some(' ' | '\t')
        );
        if is_marker(content)
            || ",[]{}#&*!|>%@`".contains(first)
            || (matches!(first, '-' | '?') && spaced)
        {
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

struct Read {
    form: Form,
    value: Option<CellValue>,
    /// Bytes of the value on the key line.
    length: usize,
    items: Vec<Item>,
}

fn read_list(form: Form, items: Vec<Item>, length: usize) -> Read {
    let texts = items.iter().filter_map(|item| item.text.clone());
    Read {
        form,
        value: Some(CellValue::List(texts.collect())),
        length,
        items,
    }
}

/// `close` is where the lines end.
fn read_value(text: &str, lines: &[Line], close: usize, draft: &Draft) -> Option<Read> {
    let value = &text[draft.value.clone()];
    if draft.dependents.is_empty() {
        return if value.starts_with('[') {
            let (items, length) = flow_list(value, draft.value.start)?;
            Some(read_list(Form::FlowList, items, length))
        } else {
            let (form, read, length) = scalar(value)?;
            Some(Read {
                form,
                value: read.map(CellValue::Text),
                length,
                items: Vec::new(),
            })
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
        let end = lines.get(index + 1).map_or(close, |next| next.start);
        let value = item[1..].trim_start_matches(' ');
        let (_, parsed, length) = scalar(value)?;
        let tail = value[length..].trim_start_matches(' ');
        let end_line = lines[index].end;
        let before_comment = tail
            .starts_with('#')
            .then_some(end_line - item.len()..end_line - tail.len());
        items.push(Item {
            before_comment,
            text: parsed,
            at: lines[index].start..end,
        });
    }
    Some(read_list(Form::BlockList, items, 0))
}

/// Only spaces, or a comment after a space, may follow a value on its line.
fn ends_line(rest: &str) -> bool {
    let after = rest.trim_start_matches(' ');
    !rest.contains('\t') && (after.is_empty() || (rest.starts_with(' ') && after.starts_with('#')))
}

/// A value written on one line, other than a flow list. `value` starts at its
/// first character that is not a space. The number is its bytes without what
/// follows it. `None` means unsupported.
fn scalar(value: &str) -> Option<(Form, Option<String>, usize)> {
    let Some(first) = value.chars().next() else {
        return Some((Form::Empty, None, 0));
    };
    match first {
        '"' | '\'' => {
            let (read, length) = quoted(value)?;
            let form = if first == '"' {
                Form::Double
            } else {
                Form::Single
            };
            ends_line(&value[length..]).then_some((form, Some(read), length))
        }
        '#' => (!value.contains('\t')).then_some((Form::Empty, None, 0)),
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
                "~" | "null" | "Null" | "NULL" => (Form::Empty, None, plain.len()),
                _ => (Form::Plain, Some(plain.to_owned()), plain.len()),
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

/// The items of a `[…]` that closes on its line, and its length. `start` is where
/// `value` stands in the text.
fn flow_list(value: &str, start: usize) -> Option<(Vec<Item>, usize)> {
    let mut rest = value.strip_prefix('[')?;
    let mut items = Vec::new();
    loop {
        rest = rest.trim_start_matches(' ');
        if let Some(after) = rest.strip_prefix(']') {
            return ends_line(after).then_some((items, value.len() - after.len()));
        }
        let at = start + value.len() - rest.len();
        if rest.starts_with(['"', '\'']) {
            let (item, length) = quoted(rest)?;
            items.push(Item {
                before_comment: None,
                text: Some(item),
                at: at..at + length,
            });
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
            let null = matches!(item, "~" | "null" | "Null" | "NULL");
            items.push(Item {
                before_comment: None,
                text: (!null).then(|| item.to_owned()),
                at: at..at + item.len(),
            });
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
