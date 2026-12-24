//! What changed between two texts, for a tool that gives the texts and not a diff.

use crate::model::text::patches;
use std::collections::{HashMap, HashSet};

const NO_END: &str = "\\ No newline at end of text\n";

/// A change that is known as the texts before and after, and not where in a file it is.
pub(super) struct Sides {
    pub diff: String,
    /// A line is drawn the same on both sides and is not the same, or one side is nothing but
    /// line feeds against an empty one: the diff does not show the change.
    pub hidden: bool,
}

/// The lines of one side.
pub(super) fn marked(text: &str, sign: char) -> String {
    text.lines().map(|line| format!("{sign}{line}\n")).collect()
}

/// A side that does not end in a line feed says so when the other side does, or is empty.
pub(super) fn sides(old: &str, new: &str) -> Sides {
    let [before, after] = patches(old, new);
    let side = |drawn: &str, sign, text: &str, other: &str| {
        let mut side = marked(drawn, sign);
        let open = !text.is_empty() && !text.ends_with('\n');
        if open && (other.is_empty() || other.ends_with('\n')) {
            side.push_str(NO_END);
        }
        side
    };
    let mut removed: HashMap<&str, HashSet<&str>> = HashMap::new();
    for (drawn, line) in before.lines().zip(old.lines()) {
        removed.entry(drawn).or_default().insert(line);
    }
    let alike = after.lines().zip(new.lines()).any(|(drawn, line)| {
        let same = removed.get(drawn);
        same.is_some_and(|lines| lines.iter().any(|removed| *removed != line))
    });
    let blank =
        |text: &str| !text.is_empty() && text.replace("\r\n", "\n").split('\n').all(str::is_empty);
    Sides {
        hidden: alike || (old.is_empty() && blank(new)) || (new.is_empty() && blank(old)),
        diff: side(&before, '-', old, new) + &side(&after, '+', new, old),
    }
}

/// The diff of a file that gets `content`, which says when its last line does not end.
pub(super) fn new_file(content: &str) -> String {
    let mut diff = whole(content, '+');
    if !content.is_empty() && !content.ends_with('\n') {
        diff.push_str(NO_END);
    }
    diff
}

/// The diff of an added or removed file, from its content.
pub(super) fn whole(content: &str, sign: char) -> String {
    let lines = content.lines().count();
    if lines == 0 {
        return String::new();
    }
    let range = if sign == '+' {
        format!("-0,0 +1,{lines}")
    } else {
        format!("-1,{lines} +0,0")
    };
    let body: String = content
        .lines()
        .map(|line| format!("{sign}{line}\n"))
        .collect();
    format!("@@ {range} @@\n{body}")
}
