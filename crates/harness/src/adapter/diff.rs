//! What changed between two texts, for a tool that gives the texts and not a diff.

use crate::model::text::patches;

const NO_END: &str = "\\ No newline at end of text\n";

/// A change that is known as the texts before and after, and not where in a file it is.
pub(super) struct Sides {
    pub diff: String,
    /// The texts differ and the lines of the two sides do not: the diff does not show the change.
    pub hidden: bool,
}

/// The lines of one side.
pub(super) fn marked(text: &str, sign: char) -> String {
    text.lines().map(|line| format!("{sign}{line}\n")).collect()
}

/// When only one side ends in a line feed, the other one says that it does not.
pub(super) fn sides(old: &str, new: &str) -> Sides {
    let one_ends = old.ends_with('\n') != new.ends_with('\n');
    let [before, after] = patches([old, new]);
    let side = |text: &str, sign| {
        let mut side = marked(text, sign);
        if one_ends && !text.is_empty() && !text.ends_with('\n') {
            side.push_str(NO_END);
        }
        side
    };
    let (before, after) = (side(&before, '-'), side(&after, '+'));
    let lines = |side: &str| -> Vec<String> {
        side.lines()
            .map(|line| line.chars().skip(1).collect())
            .collect()
    };
    Sides {
        hidden: old != new && lines(&before) == lines(&after),
        diff: before + &after,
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
