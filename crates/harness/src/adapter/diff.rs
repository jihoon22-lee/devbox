//! What changed between two texts, for a tool that gives the texts and not a diff.

use crate::model::text::patches;
use std::collections::{HashMap, HashSet};

const NO_END: &str = "\\ No newline at end of text\n";
/// Unchanged lines kept on each side of the change.
const CONTEXT: usize = 3;

/// A change that is known as the texts before and after, and not where in a file it is.
pub(super) struct Sides {
    pub diff: String,
    /// A line is drawn the same on both sides and is not the same, or one side is nothing but
    /// line feeds against an empty one: the diff does not show the change.
    pub hidden: bool,
}

/// The lines of one side. Only a line feed ends one: a CR is part of its line.
pub(super) fn marked(text: &str, sign: char) -> String {
    let lines = text.split_inclusive('\n');
    lines
        .map(|line| format!("{sign}{}\n", line.strip_suffix('\n').unwrap_or(line)))
        .collect()
}

/// A side that does not end in a line feed says so when the other side does, or is empty.
pub(super) fn sides(old: &str, new: &str) -> Sides {
    let drawn = patches(old, new);
    let side = |drawn: &str, sign, text: &str, other: &str| {
        let mut side = marked(drawn, sign);
        let open = !text.is_empty() && !text.ends_with('\n');
        if open && (other.is_empty() || other.ends_with('\n')) {
            side.push_str(NO_END);
        }
        side
    };
    let blank =
        |text: &str| !text.is_empty() && text.replace("\r\n", "\n").split('\n').all(str::is_empty);
    Sides {
        hidden: alike(old, new, &drawn)
            || (old.is_empty() && blank(new))
            || (new.is_empty() && blank(old)),
        diff: side(&drawn[0], '-', old, new) + &side(&drawn[1], '+', new, old),
    }
}

/// A line is drawn the same on both sides and is not the same, such as a written-out character
/// and the character itself. `drawn` are the two texts as they are drawn, line by line.
pub(super) fn alike(old: &str, new: &str, drawn: &[String; 2]) -> bool {
    let mut removed: HashMap<&str, HashSet<&str>> = HashMap::new();
    for (drawn, line) in drawn[0].lines().zip(old.lines()) {
        removed.entry(drawn).or_default().insert(line);
    }
    drawn[1].lines().zip(new.lines()).any(|(drawn, line)| {
        let same = removed.get(drawn);
        same.is_some_and(|lines| lines.iter().any(|removed| *removed != line))
    })
}

/// [`sides`] under a header of its own, for a replaced piece whose place in the file is not known.
/// A piece of nothing but line ends counts as hidden against any other: as lines it reads as empty
/// ones, and it may join or part the lines around it.
pub(super) fn fragment(old: &str, new: &str) -> Sides {
    let only_ends = |piece: &str| !piece.is_empty() && piece.chars().all(|c| "\r\n".contains(c));
    let Sides { diff, hidden } = sides(old, new);
    Sides {
        diff: format!("@@\n{diff}"),
        hidden: hidden || old != new && (only_ends(old) || only_ends(new)),
    }
}

/// The diff of an added or removed file, from its content. It says when the last line does not
/// end.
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
    let body = marked(content, sign);
    let end = if content.ends_with('\n') { "" } else { NO_END };
    format!("@@ {range} @@\n{body}{end}")
}

/// What changed between the whole text before and after, as one hunk. Empty when nothing changed.
/// The characters are as they were given: whoever shows it writes them out.
pub(super) fn hunk(old: &str, new: &str) -> String {
    if old == new {
        return String::new();
    }
    if old.is_empty() {
        return whole(new, '+');
    }
    if new.is_empty() {
        return whole(old, '-');
    }
    // A line keeps its line feed, so that adding or losing the last one is a change.
    let old: Vec<&str> = old.split_inclusive('\n').collect();
    let new: Vec<&str> = new.split_inclusive('\n').collect();
    let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    // Only what the common start left, so that no line counts twice.
    let tail = (old[head..].iter().rev())
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let start = head.saturating_sub(CONTEXT);
    let (old_end, new_end) = (old.len() - tail, new.len() - tail);
    let after = tail.min(CONTEXT);
    let range = |end: usize| format!("{},{}", start + 1, end + after - start);
    let mut diff = format!("@@ -{} +{} @@\n", range(old_end), range(new_end));
    let parts = [
        (' ', &old[start..head]),
        ('-', &old[head..old_end]),
        ('+', &new[head..new_end]),
        (' ', &old[old_end..old_end + after]),
    ];
    for (sign, lines) in parts {
        for line in lines {
            diff.push_str(&marked(line, sign));
            if !line.ends_with('\n') {
                diff.push_str(NO_END);
            }
        }
    }
    diff
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hunk_shows_what_changed_between_two_whole_texts() {
        let ten = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n";
        let cases = [
            (
                "one\ntwo\nthree\n",
                "one\nTWO\nthree\n",
                "@@ -1,3 +1,3 @@\n one\n-two\n+TWO\n three\n",
            ),
            ("", "hello\n", "@@ -0,0 +1,1 @@\n+hello\n"),
            ("a\nb\n", "", "@@ -1,2 +0,0 @@\n-a\n-b\n"),
            (
                "a",
                "a\n",
                "@@ -1,1 +1,1 @@\n-a\n\\ No newline at end of text\n+a\n",
            ),
            (
                "",
                "a\r\nb",
                "@@ -0,0 +1,2 @@\n+a\r\n+b\n\\ No newline at end of text\n",
            ),
            ("new\n", "new\nmore\n", "@@ -1,1 +1,2 @@\n new\n+more\n"),
            ("a\nx\na\n", "a\na\n", "@@ -1,3 +1,2 @@\n a\n-x\n a\n"),
            (
                ten,
                &ten.replace("6\n", "six\n"),
                "@@ -3,7 +3,7 @@\n 3\n 4\n 5\n-6\n+six\n 7\n 8\n 9\n",
            ),
            ("a\n", "a\n", ""),
        ];
        for (old, new, expected) in cases {
            assert_eq!(hunk(old, new), expected, "{old:?} to {new:?}");
        }
    }

    #[test]
    fn fragment_shows_a_replaced_piece_without_its_place() {
        let cases = [
            ("two", "TWO", "@@\n-two\n+TWO\n"),
            (
                "two\n",
                "TWO\nTWO2",
                "@@\n-two\n+TWO\n+TWO2\n\\ No newline at end of text\n",
            ),
            ("#", "#\n", "@@\n-#\n\\ No newline at end of text\n+#\n"),
            ("two\n", "TWO\n", "@@\n-two\n+TWO\n"),
            ("", "x", "@@\n+x\n\\ No newline at end of text\n"),
            ("two", "", "@@\n-two\n\\ No newline at end of text\n"),
            ("", "x\n", "@@\n+x\n"),
        ];
        for (old, new, expected) in cases {
            assert_eq!(fragment(old, new).diff, expected, "{old:?} to {new:?}");
        }
    }

    #[test]
    fn a_carriage_return_that_the_old_text_does_not_have_is_shown() {
        let cases = [
            ("a\r\nb", "x\r\ny", "-a\n-b\n+x\n+y\n"),
            ("a", "x\r\ny", "-a\n+x\\u{d}\n+y\n"),
            ("a\r\n", "x\n", "-a\\u{d}\n+x\n"),
            ("a\r\nb\n", "a\r\nc\n", "-a\\u{d}\n-b\n+a\\u{d}\n+c\n"),
            ("", "x\r\n", "+x\\u{d}\n"),
        ];
        for (old, new, expected) in cases {
            let shown = sides(old, new);
            assert_eq!(shown.diff, expected, "{old:?} to {new:?}");
            assert!(!shown.hidden, "{old:?} to {new:?}");
        }
    }

    #[test]
    fn a_change_the_lines_do_not_show_is_hidden() {
        // Of a whole file every character counts, of a piece also what its ends join or part.
        for (old, new, in_sides, in_fragment) in [
            ("a\\u{202e}\nb", "a\u{202e}\nc", true, true),
            ("a\\u{d}\nb\n", "a\r\nc\n", true, true),
            ("", "\n\n", true, true),
            ("\r\n", "", true, true),
            ("a", "\n", false, true),
            ("\r\n", "a", false, true),
            ("\n", "\n", false, false),
            ("#", "#\n", false, false),
        ] {
            assert_eq!(sides(old, new).hidden, in_sides, "{old:?} to {new:?}");
            assert_eq!(fragment(old, new).hidden, in_fragment, "{old:?} to {new:?}");
        }
    }
}
