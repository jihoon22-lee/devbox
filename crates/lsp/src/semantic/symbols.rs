//! Positions are UTF-16. Only server ranges inside the supplied snapshot can establish a change.
use super::{Result, SemanticChange, SemanticChangeKind, SemanticReason};
use SemanticReason::{InvalidResponse, Limited, Unsupported};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::ops::Range;

const MAX_SYMBOLS: usize = 256;
const MAX_SPANS: usize = 4 * 1024 * 1024;

pub(super) struct Symbol {
    kind: u32,
    name: String,
    container: String,
    line: u32,
    column: Option<u32>,
    body: [u8; 32],
    shape: Option<[u8; 32]>,
    pub(super) flat: bool,
}

struct Source<'a> {
    text: &'a str,
    uri: &'a str,
    starts: Vec<usize>,
    budget: usize,
    out: Vec<Symbol>,
}

fn number(value: &Value) -> Result<u32> {
    value
        .as_u64()
        .and_then(|n| n.try_into().ok())
        .ok_or(InvalidResponse)
}

pub(super) fn offset(row: &str, column: usize) -> Result<usize> {
    if row.len() > 16384 {
        return Err(Limited);
    }
    let mut units = 0;
    for (i, c) in row.char_indices() {
        if units == column {
            return Ok(i);
        }
        units += c.len_utf16();
        if units > column {
            return Err(InvalidResponse);
        }
    }
    (units == column)
        .then_some(row.len())
        .ok_or(InvalidResponse)
}

impl Source<'_> {
    fn position(&self, value: &Value) -> Result<usize> {
        let line = number(&value["line"])? as usize;
        let column = number(&value["character"])? as usize;
        let start = *self.starts.get(line).ok_or(InvalidResponse)?;
        let end = self
            .starts
            .get(line + 1)
            .copied()
            .unwrap_or(self.text.len());
        let row = self.text[start..end].trim_end_matches(['\n', '\r']);
        Ok(start + offset(row, column)?)
    }
    fn span(&self, value: &Value, within: &Range<usize>) -> Result<Range<usize>> {
        let start = self.position(&value["start"])?;
        let end = self.position(&value["end"])?;
        if start < within.start || end > within.end || start >= end {
            return Err(InvalidResponse);
        }
        Ok(start..end)
    }
    fn walk(
        &mut self,
        items: &[Value],
        scope: &str,
        within: Range<usize>,
        depth: usize,
    ) -> Result<()> {
        if depth > 12 || scope.len() > 512 || items.len() > MAX_SYMBOLS {
            return Err(Limited);
        }
        for item in items {
            if self.out.len() >= MAX_SYMBOLS {
                return Err(Limited);
            }
            let kind = number(&item["kind"])?;
            let name = item["name"].as_str().ok_or(InvalidResponse)?;
            if !(1..=26).contains(&kind)
                || name.trim().is_empty()
                || name.chars().any(char::is_control)
                || name.len() > 256
            {
                return Err(InvalidResponse);
            }
            // Flat SymbolInformation gives neither a hierarchy nor a guaranteed selection.
            let flat = item.get("location").is_some();
            let range = if flat {
                if depth != 0 || item["location"]["uri"].as_str() != Some(self.uri) {
                    return Err(InvalidResponse);
                }
                &item["location"]["range"]
            } else {
                &item["range"]
            };
            let span = self.span(range, &within)?;
            self.budget = self.budget.checked_sub(span.len()).ok_or(Limited)?;
            let body = &self.text[span.clone()];
            if !body.contains(name) {
                return Err(InvalidResponse);
            }
            let selection = if flat { range } else { &item["selectionRange"] };
            let selected = self.span(selection, &span)?;
            let exact = self.text.get(selected.clone()) == Some(name);
            let line = number(&selection["start"]["line"])? + 1;
            let column = exact
                .then(|| number(&selection["start"]["character"]))
                .transpose()?;
            // A name alone, an empty stub or a repeated body is not rename evidence.
            let tail = &self.text[selected.end..span.end];
            let shape = (exact && !flat && tail.chars().any(char::is_alphanumeric)).then(|| {
                let mut hash = Sha256::new();
                hash.update(&self.text.as_bytes()[span.start..selected.start]);
                hash.update([0]);
                hash.update(tail.as_bytes());
                hash.finalize().into()
            });
            if self
                .out
                .iter()
                .any(|row| row.kind == kind && row.name == name && row.container == scope)
            {
                return Err(Unsupported);
            }
            self.out.push(Symbol {
                kind,
                name: name.into(),
                container: scope.into(),
                line,
                column,
                body: Sha256::digest(body.as_bytes()).into(),
                shape,
                flat,
            });
            if let Some(children) = item.get("children").filter(|v| !v.is_null()) {
                if flat {
                    return Err(InvalidResponse);
                }
                let next = if scope.is_empty() {
                    name.to_owned()
                } else {
                    format!("{scope}::{name}")
                };
                self.walk(
                    children.as_array().ok_or(InvalidResponse)?,
                    &next,
                    span,
                    depth + 1,
                )?;
            }
        }
        Ok(())
    }
}

pub(super) fn parse(text: &str, uri: &str, raw: &Value) -> Result<Vec<Symbol>> {
    let mut starts = vec![0];
    starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
    let mut source = Source {
        text,
        uri,
        starts,
        budget: MAX_SPANS,
        out: Vec::new(),
    };
    let items = raw.as_array().ok_or(Unsupported)?;
    source.walk(items, "", 0..text.len(), 0)?;
    Ok(source.out)
}

fn change(
    before: Option<&Symbol>,
    now: Option<&Symbol>,
    change: SemanticChangeKind,
) -> SemanticChange {
    let symbol = now.or(before).expect("one side of symbol");
    SemanticChange {
        kind: symbol.kind,
        name: symbol.name.clone(),
        container: symbol.container.clone(),
        before_name: before.map(|s| s.name.clone()),
        before_container: before.map(|s| s.container.clone()),
        change,
        old_line: before.map(|s| s.line),
        line: now.map(|s| s.line),
        column: now.and_then(|s| s.column),
        definitions: vec![],
        references: vec![],
    }
}

pub(super) fn changes(old: &[Symbol], new: &[Symbol], moved_file: bool) -> Vec<SemanticChange> {
    use SemanticChangeKind::*;
    // Match by identity first. A line shifting because earlier text changed is not a move.
    let mut paired = vec![false; old.len()];
    let mut used = vec![false; new.len()];
    let mut output = Vec::new();
    for pass in 0..3 {
        for (i, a) in old.iter().enumerate() {
            if paired[i] {
                continue;
            }
            let matches = |b: &Symbol| {
                a.kind == b.kind
                    && match pass {
                        0 => a.name == b.name && a.container == b.container,
                        1 => !a.flat && !b.flat && a.name == b.name && a.body == b.body,
                        _ => a.shape.is_some() && a.shape == b.shape && a.container == b.container,
                    }
            };
            if old.iter().filter(|s| matches(s)).count() != 1 {
                continue;
            }
            let mut choices = new.iter().enumerate().filter(|(_, s)| matches(s));
            let Some((j, b)) = choices.next() else {
                continue;
            };
            if choices.next().is_some() || used[j] {
                continue;
            }
            paired[i] = true;
            used[j] = true;
            let kind = if a.name != b.name {
                Renamed
            } else if a.body != b.body {
                Changed
            } else if moved_file || a.container != b.container {
                Moved
            } else {
                continue;
            };
            output.push(change(Some(a), Some(b), kind));
        }
    }
    for (i, a) in old.iter().enumerate() {
        if !paired[i] {
            output.push(change(Some(a), None, Removed));
        }
    }
    for (i, b) in new.iter().enumerate() {
        if !used[i] {
            output.push(change(None, Some(b), Added));
        }
    }
    output
}
