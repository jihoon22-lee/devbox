//! Changes one property of a note's front matter. Every byte that is not its value
//! stays, and where the reader is not certain nothing is written.

use std::collections::HashSet;
use std::ops::Range;

use crate::ids;
use crate::properties::{Block, CellValue, Entry, Form, Front, Item, is_bad, read_front};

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
    /// The value that is there is not one that is read.
    Unsupported {
        line: u32,
    },
    /// No key can be added because of this line: it is not `name: value` and stands
    /// before the first key, ends the document or may hide a key, or it is a
    /// `name:` whose nested or unclosed value leaves what follows uncertain.
    NotProperties {
        line: u32,
    },
    /// The caller gave a `Bare` that would not be read back as itself.
    BadBare,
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
    let read_back = match read_front(&new) {
        Front::Closed(block) => block
            .get(key)
            .is_none_or(|entry| put.is(entry.value.as_ref())),
        _ => return Err(Refused::TooLarge),
    };
    if read_back {
        Ok(new)
    } else {
        Err(Refused::BadBare)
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
    if let Some(line) = block.uncertain_key {
        return Err(Refused::NotProperties { line });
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
            let items: Vec<String> = kept.chain(added(&entry.items, new)).collect();
            on_key_line(block, entry, &format!("[{}]", items.join(", ")))
        }
        _ => on_key_line(block, entry, &put.on_one_line().unwrap_or_default()),
    })
}

/// Leave a handwritten comment on its own line at the original indentation.
fn remove_item(item: &Item) -> (Range<usize>, String) {
    (
        item.before_comment.as_ref().unwrap_or(&item.at).clone(),
        String::new(),
    )
}

/// Drops the items that go and adds the new ones after the last.
fn change_items(text: &str, entry: &Entry, new: &[String]) -> String {
    let gone = entry.items.iter().filter(|item| !stays(&item.text, new));
    let mut edits: Vec<_> = gone.map(remove_item).collect();
    if let Some(last) = entry.items.last() {
        let line = &text[last.at.clone()];
        let indent = &line[..line.len() - line.trim_start_matches(' ').len()];
        let lines = added(&entry.items, new).map(|item| format!("{indent}- {item}\n"));
        edits.push((last.at.end..last.at.end, lines.collect()));
    }
    replace(text, edits)
}

/// A null item is not ours to judge: it stays with the others.
fn stays(item: &Option<String>, new: &[String]) -> bool {
    item.as_ref().is_none_or(|item| new.contains(item))
}

/// The items of `new` that are not there yet, each once and as it is written.
fn added<'a>(there: &'a [Item], new: &'a [String]) -> impl Iterator<Item = String> {
    let there = there.iter().filter_map(|item| item.text.as_deref());
    let mut seen: HashSet<&str> = there.collect();
    let new = new.iter().filter(move |item| seen.insert(item));
    new.map(|item| scalar(item))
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
        edits.extend(lines.map(remove_item));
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
                let items: Vec<String> = added(&[], items).collect();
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
