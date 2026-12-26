//! Says whether the keys after a key are certain. PyYAML lets a quote or a
//! bracket run over unindented lines, so this is an allow-list: a key's own
//! lines are one of these shapes, or every later key is `Unsupported`.
//!
//! Blank and comment lines go with any shape. "Deeper" is indented. A quote or a
//! flow "closes" on the line it starts on when no `:` follows it: other text there
//! spoils only its own key. Over deeper lines, nothing but a space and a comment
//! may follow.
//!
//! 1. Nothing opens on the key line and nothing follows it.
//! 2. A quoted text on the key line goes on over deeper lines and closes.
//! 3. A flow list or mapping, on the key line or alone on the first deeper line,
//!    goes on over deeper lines and closes.
//! 4. A block list. Each item is empty, a plain text (its deeper lines as in 7),
//!    a quoted text (which may go on over deeper lines and close) or a one-line
//!    flow list.
//! 5. A `|` or `>` block with its indicators and an optional comment. Its deeper
//!    lines are text.
//! 6. A plain value on the first deeper line, whose deeper lines hold no quote,
//!    bracket, `#`, `: ` or a line that ends in `:`.
//! 7. A plain value on the key line. Its deeper lines hold no `: ` and none ends
//!    in `:`; a quote, a bracket or `#` in them opens nothing.
//!
//! 8. Indented mappings and lists of mappings whose values close on their own lines.
//!
//! Lines under no key are certain when none of them leaves anything open.

use super::open::{Open, complete_item, leaves_open};

/// `value` is the text after the colon of `key_line`, without its spaces, and
/// `body` the lines that belong to the key.
pub(super) fn key_is_certain(key_line: &str, value: &str, body: &[&str]) -> bool {
    let first = body.iter().position(|line| !aside(line));
    match value.chars().next() {
        Some('"' | '\'' | '[' | '{') => closes(value, body, 0),
        Some('|' | '>') if block_header(value) => {
            body.iter().all(|line| aside(line) || indented(line))
        }
        None | Some('#') => {
            let Some(at) = first else {
                return true;
            };
            let line = body[at];
            let text = line.trim_start_matches([' ', '\t']);
            if nested_mapping(&body[at..]) {
                true
            } else if is_item(line.trim_start_matches(' ')) {
                block_list(&body[at..])
            } else if indented(line) && text.starts_with(['[', '{']) {
                closes(text, &body[at + 1..], 0)
            } else {
                plain_lines(body)
            }
        }
        Some(start) => {
            leaves_open(key_line).is_none()
                && (first.is_none()
                    || (plain_start(start) && body.iter().all(|line| goes_on(line))))
        }
    }
}

/// Stray lines and lines before the first key.
pub(super) fn loose_is_certain(lines: &[&str]) -> bool {
    lines
        .iter()
        .all(|line| aside(line) || leaves_open(line).is_none())
}

pub(super) fn aside(line: &str) -> bool {
    let text = line.trim_start_matches(' ');
    text.is_empty() || text.starts_with('#')
}

fn indented(line: &str) -> bool {
    line.starts_with([' ', '\t'])
}

fn is_item(text: &str) -> bool {
    text == "-" || text.starts_with("- ")
}

/// Whether the quote or flow that `start` begins with closes, over `rest` if it
/// must, with nothing but asides after it.
fn closes(start: &str, rest: &[&str], indent: usize) -> bool {
    closed_after(start, rest, indent)
        .is_some_and(|used| rest[used..].iter().all(|line| aside(line)))
}

/// How many lines of `rest` it takes to close what `start` begins with. A line
/// it goes on over is indented by more than `indent`.
fn closed_after(start: &str, rest: &[&str], indent: usize) -> Option<usize> {
    let mut open = Open::new();
    let mut line = start;
    let mut used = 0;
    loop {
        if let Some(length) = open.feed(line) {
            let after = &line[length..];
            let text = after.trim_start_matches([' ', '\t']);
            let ends = if used == 0 {
                !text.starts_with(':')
            } else {
                text.is_empty() || (text.len() < after.len() && text.starts_with('#'))
            };
            return ends.then_some(used);
        }
        line = rest.get(used)?;
        used += 1;
        let spaces = line.len() - line.trim_start_matches(' ').len();
        let deeper = spaces > indent || (indent == 0 && indented(line));
        // Outside a quote an unindented comment is still a comment.
        let blank = line.trim_start_matches([' ', '\t']).is_empty();
        if !(deeper || blank || (!open.in_quote() && aside(line))) {
            return None;
        }
    }
}

fn block_header(value: &str) -> bool {
    let after = value[1..].trim_start_matches(|c: char| c.is_ascii_digit() || "+-".contains(c));
    let text = after.trim_start_matches(' ');
    text.is_empty() || (text.len() < after.len() && text.starts_with('#'))
}

fn block_list(lines: &[&str]) -> bool {
    let mut indent = None;
    let mut at = 0;
    while let Some(&line) = lines.get(at) {
        at += 1;
        if aside(line) {
            continue;
        }
        let item = line.trim_start_matches(' ');
        let spaces = line.len() - item.len();
        if *indent.get_or_insert(spaces) != spaces || !is_item(item) {
            return false;
        }
        let value = item[1..].trim_start_matches(' ');
        match value.chars().next() {
            None | Some('#') => {}
            Some('"' | '\'') => {
                let Some(used) = closed_after(value, &lines[at..], spaces) else {
                    return false;
                };
                at += used;
            }
            // No line is given: it closes on its own.
            Some('[') => {
                if closed_after(value, &[], spaces).is_none() {
                    return false;
                }
            }
            Some('{' | '|' | '>' | '&' | '*' | '!') => return false,
            Some(_) => {
                let plain = value.find(" #").map_or(value, |end| &value[..end]);
                let plain = plain.trim_end_matches([' ', '\t']);
                if is_item(plain)
                    || plain.starts_with("? ")
                    || plain.contains(": ")
                    || plain.contains(":\t")
                    || plain.ends_with(':')
                {
                    return false;
                }
                // A long text is folded onto deeper lines.
                while let Some(&next) = lines.get(at) {
                    let deeper = next.len() - next.trim_start_matches(' ').len() > spaces
                        || (spaces == 0 && indented(next));
                    // A blank line does not end a plain text; a comment does.
                    if next.trim_start_matches([' ', '\t']).is_empty() {
                        at += 1;
                        continue;
                    }
                    if aside(next) || !deeper {
                        break;
                    }
                    if !(plain.starts_with(plain_start) && goes_on(next)) {
                        return false;
                    }
                    at += 1;
                }
            }
        }
    }
    true
}

/// Whether a plain text may start like this, so that deeper lines go on it.
fn plain_start(first: char) -> bool {
    !",[]{}#&*!|>'\"%@`".contains(first)
}

/// A line below a plain text that already stands after its key or its `-`: it
/// can only be more of that text, unless it names something.
fn goes_on(line: &str) -> bool {
    aside(line)
        || (indented(line)
            && !line.contains(": ")
            && !line.contains(":\t")
            && !line.trim_end_matches([' ', '\t']).ends_with(':'))
}

/// Lines that can only go on a plain text: nothing in them opens or names.
fn plain_lines(lines: &[&str]) -> bool {
    lines.iter().all(|line| {
        aside(line) || (goes_on(line) && !line.contains(['"', '\'', '[', ']', '{', '}', '#']))
    })
}

/// A mapping below an empty key can end by dedenting. Only recognize lines
/// whose own nodes close. A stray continuation or an open quote/flow keeps
/// subsequent top-level names uncertain. Never interpret the nested keys.
fn nested_mapping(lines: &[&str]) -> bool {
    let mut mapping = false;
    for line in lines.iter().copied().filter(|line| !aside(line)) {
        let item = line.trim_start_matches(' ');
        let text = if is_item(item) {
            item[1..].trim_start_matches(' ')
        } else if item.len() < line.len() {
            item
        } else {
            return false;
        };
        if let Some((_, after)) = key_line(text) {
            let value = text[after..].trim_start_matches(' ');
            if value.starts_with('\t') || !complete_item(value) {
                return false;
            }
            mapping = true;
        } else if !mapping || !is_item(item) || !complete_item(text) {
            return false;
        }
    }
    mapping
}

/// The name of a key line and where the text after its colon starts.
pub(super) fn key_line(content: &str) -> Option<(String, usize)> {
    let first = content.chars().next()?;
    let (name, colon) = if matches!(first, '"' | '\'') {
        let (name, length) = super::quoted(content)?;
        let rest = content[length..].trim_start_matches([' ', '\t']);
        rest.starts_with(':')
            .then(|| (name, content.len() - rest.len()))?
    } else {
        let spaced = matches!(
            content[first.len_utf8()..].chars().next(),
            None | Some(' ' | '\t')
        );
        if super::is_marker(content)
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
