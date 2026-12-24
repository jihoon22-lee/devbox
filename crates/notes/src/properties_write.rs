//! Changes one property of a note's front matter. Every byte that is not its value
//! stays, and where the reader is not certain nothing is written.

use std::ops::Range;

use crate::ids;
use crate::properties::{Block, CellValue, Entry, Form, Front, is_bad, read_front};

/// What becomes of a property. An empty text or list is no value, like `Clear`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Put {
    Text(String),
    /// Written as it is: a number, a date, a checkbox, a choice, a row.
    Bare(String),
    List(Vec<String>),
    Clear,
}

/// Why nothing was written. Lines are those of the file, from 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refused {
    Open,
    /// The front matter is, or would become, larger than what is read.
    TooLarge,
    Twice {
        key: String,
        first: u32,
        second: u32,
    },
    /// The value that is there, or the one to write, is not one that is read.
    Unsupported {
        line: u32,
    },
    /// No key can be added.
    NotProperties {
        line: u32,
    },
}

/// `text` is what `edit_note` gives: LF, no BOM. It comes back as it is when `key`
/// already has the value.
pub(crate) fn set(text: &str, key: &str, put: &Put) -> Result<String, Refused> {
    let new = match read_front(text) {
        Front::Open => return Err(Refused::Open),
        Front::TooLarge => return Err(Refused::TooLarge),
        Front::None => match put.on_one_line() {
            Some(value) => format!("---\n{}: {value}\n---\n{text}", scalar(key)),
            None => return Ok(text.to_owned()),
        },
        Front::Closed(block) => change(&block, key, put)?,
    };
    // What cannot be read back must not reach the file: it would lock the property,
    // or all of them, on the screen that wrote it.
    let unread = match read_front(&new) {
        Front::Closed(block) => {
            let entry = block.get(key).filter(|e| !put.is(e.value.as_ref()));
            entry.map(|entry| entry.line)
        }
        _ => return Err(Refused::TooLarge),
    };
    match unread {
        Some(line) => Err(Refused::Unsupported { line }),
        None => Ok(new),
    }
}

fn change(block: &Block, key: &str, put: &Put) -> Result<String, Refused> {
    let text = block.text;
    if let Some((key, first, second)) = block.twice() {
        return Err(Refused::Twice {
            key: key.to_owned(),
            first,
            second,
        });
    }
    let Some(entry) = block.get(key) else {
        let Some(value) = put.on_one_line() else {
            return Ok(text.to_owned());
        };
        if let Some(line) = block.no_new_key {
            return Err(Refused::NotProperties { line });
        }
        let (before, after) = text.split_at(block.close);
        return Ok(format!("{before}{}: {value}\n{after}", scalar(key)));
    };
    if entry.form == Form::Unsupported {
        return Err(Refused::Unsupported { line: entry.line });
    }
    if put.is(entry.value.as_ref()) {
        return Ok(text.to_owned());
    }
    Ok(match (put, entry.form) {
        (Put::List(new), Form::BlockList) if !new.is_empty() => change_items(text, entry, new),
        (Put::List(new), Form::FlowList) if !new.is_empty() => {
            let kept = entry.items.iter().filter(|item| stays(&item.text, new));
            let kept = kept.map(|item| text[item.at.clone()].to_owned());
            let added = added(entry, new).map(|item| scalar(item));
            let items: Vec<String> = kept.chain(added).collect();
            on_key_line(block, entry, &format!("[{}]", items.join(", ")))
        }
        _ => on_key_line(block, entry, &put.on_one_line().unwrap_or_default()),
    })
}

/// Drops the lines of the items that go and adds the new ones after the last.
fn change_items(text: &str, entry: &Entry, new: &[String]) -> String {
    let gone = entry.items.iter().filter(|item| !stays(&item.text, new));
    let mut edits: Vec<_> = gone.map(|item| (item.at.clone(), String::new())).collect();
    if let Some(last) = entry.items.last() {
        let line = &text[last.at.clone()];
        let indent = &line[..line.len() - line.trim_start_matches(' ').len()];
        let lines = added(entry, new).map(|item| format!("{indent}- {}\n", scalar(item)));
        edits.push((last.at.end..last.at.end, lines.collect()));
    }
    replace(text, edits)
}

/// A null item is not ours to judge: it stays with the others.
fn stays(item: &Option<String>, new: &[String]) -> bool {
    item.as_ref().is_none_or(|item| new.contains(item))
}

fn added<'a>(entry: &Entry, new: &'a [String]) -> impl Iterator<Item = &'a String> {
    new.iter().filter(|new| {
        let mut there = entry.items.iter();
        !there.any(|item| item.text.as_ref() == Some(new))
    })
}

/// Writes `value`, which may be empty, after the colon. The lines of a block list go.
fn on_key_line(block: &Block, entry: &Entry, value: &str) -> String {
    let text = block.text;
    let colon = text[..entry.at.start].trim_end_matches(' ').len();
    let end = block.lines[entry.line as usize - 2].end;
    let alone = !text[entry.at.end..end].contains('#');
    let mut edits = vec![match (value.is_empty(), entry.at.is_empty()) {
        (true, _) if alone => (colon..end, String::new()),
        (false, true) if alone => (colon..end, format!(" {value}")),
        // The first space goes before the value, the others stay before the comment.
        (false, true) => {
            let space = if entry.at.start == colon + 1 { " " } else { "" };
            (colon + 1..colon + 1, format!("{value}{space}"))
        }
        _ => (entry.at.clone(), value.to_owned()),
    }];
    if entry.form == Form::BlockList {
        let lines = entry.items.iter();
        edits.extend(lines.map(|item| (item.at.clone(), String::new())));
    }
    replace(text, edits)
}

/// `edits` are in the order of the text and do not overlap.
fn replace(text: &str, edits: Vec<(Range<usize>, String)>) -> String {
    let mut new = String::with_capacity(text.len());
    let mut at = 0;
    for (range, with) in edits {
        new += &text[at..range.start];
        new += &with;
        at = range.end;
    }
    new + &text[at..]
}

impl Put {
    /// The value as it is written after a colon. `None` when there is none.
    fn on_one_line(&self) -> Option<String> {
        match self {
            Put::Text(text) => (!text.is_empty()).then(|| scalar(text)),
            Put::Bare(text) => (!text.is_empty()).then(|| text.clone()),
            Put::List(items) if !items.is_empty() => {
                let items: Vec<String> = items.iter().map(|item| scalar(item)).collect();
                Some(format!("[{}]", items.join(", ")))
            }
            Put::List(_) | Put::Clear => None,
        }
    }

    /// Whether the value that was read is this one. Neither the order of a list nor
    /// how often an item is there counts.
    fn is(&self, value: Option<&CellValue>) -> bool {
        match (self, value) {
            (Put::Text(new) | Put::Bare(new), Some(CellValue::Text(old))) => new == old,
            (Put::List(new), Some(CellValue::List(old))) => {
                old.iter().all(|item| new.contains(item))
                    && new.iter().all(|item| old.contains(item))
            }
            (_, value) => {
                let empty = match value {
                    None => true,
                    Some(CellValue::Text(old)) => old.is_empty(),
                    Some(CellValue::List(old)) => old.is_empty(),
                };
                empty && self.on_one_line().is_none()
            }
        }
    }
}

/// How a text is written: as it is, or in double quotes. As it is only what both
/// YAML readers take for that text anywhere.
pub(crate) fn scalar(text: &str) -> String {
    if text.starts_with(char::is_alphabetic)
        && !text.ends_with(' ')
        && text.chars().all(|c| c == ' ' || ids::part(c))
        && !ids::reserved(text)
    {
        return text.to_owned();
    }
    let mut written = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => written.extend(['\\', c]),
            '\n' => written += "\\n",
            '\r' => written += "\\r",
            '\t' => written += "\\t",
            c if is_bad(c) => written += &format!("\\u{:04x}", u32::from(c)),
            c => written.push(c),
        }
    }
    written + "\""
}
