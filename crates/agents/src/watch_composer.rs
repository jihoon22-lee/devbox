//! Tail rules are scoped only when the tool's ordinary input area is recognizable.
use super::{codex, shows_prompt};
use crate::profile::Hooks;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Region {
    LastRows,
    /// First physical row to include, before taking the last six non-empty rows.
    From(usize),
    /// Other hints can occur inside the box. Approvals and questions start below the draft.
    CodexDraft {
        top: usize,
        end: usize,
    },
    Nothing,
    /// A focused choice or shell picker is visible, but its last row
    /// has not finished painting yet. This can block a send, never grant one.
    Redrawing(&'static str),
    Picker,
}

pub(crate) fn composer(hooks: Hooks) -> Option<fn(&str) -> Region> {
    match hooks {
        Hooks::Claude => Some(claude),
        Hooks::Codex => Some(codex_region),
        Hooks::Pi => Some(pi),
        Hooks::Opencode => Some(opencode),
        _ => None,
    }
}

fn rule(row: &str) -> bool {
    row.starts_with("────────") && row.trim_end().chars().all(|c| c == '─')
}

fn frame(rows: &[&str]) -> Option<(usize, usize)> {
    let mut rules = rows.iter().enumerate().rev().filter(|(_, row)| rule(row));
    let (lower, bottom) = rules.next()?;
    let (upper, top) = rules.next()?;
    (top.trim_end() == bottom.trim_end()).then_some((upper, lower))
}

fn unfinished(last: &str, full: &str) -> bool {
    let last = last.trim();
    last.len() >= 4 && last.len() < full.len() && full.starts_with(last)
}

fn selected_trust(rows: &[&str], title: &str, choice: &str, next: &str) -> bool {
    let mut tail = rows
        .iter()
        .rev()
        .map(|row| row.trim())
        .filter(|row| !row.is_empty());
    tail.next().is_some_and(|last| unfinished(last, next))
        && tail.next() == Some(choice)
        && tail.take(20).any(|row| row == title)
}

fn claude(capture: &str) -> Region {
    let rows: Vec<_> = capture.lines().collect();
    if selected_trust(
        &rows,
        "Accessing workspace:",
        "❯ No, exit",
        "Yes, I trust this folder",
    ) {
        return Region::Redrawing(crate::family_patterns::REASON_TRUST);
    }
    if let Some((top, bottom)) = frame(&rows)
        && let Some(rest) = rows[top + 1].strip_prefix(['>', '❯'])
    {
        if rest.trim_matches([' ', '\t', '\u{a0}']).is_empty() {
            return Region::Nothing;
        }
        // An intact ordinary composer with its shortcut footer separates
        // quoted choices and examples in the transcript from a live prompt.
        if rest.starts_with(char::is_whitespace)
            && rows[bottom + 1..]
                .iter()
                .any(|row| row.trim() == "? for shortcuts")
        {
            return Region::From(bottom + 1);
        }
    }
    Region::LastRows
}

fn pi(capture: &str) -> Region {
    let rows: Vec<_> = capture.lines().collect();
    if selected_trust(
        &rows,
        "Trust project folder?",
        "→ Trust",
        "Trust parent folder",
    ) {
        return Region::Redrawing(crate::family_patterns::REASON_TRUST);
    }
    if let Some((top, bottom)) = frame(&rows)
        && rows[bottom + 1..].iter().any(|s| !s.trim().is_empty())
    {
        return Region::From(top);
    }
    Region::LastRows
}

fn opencode(capture: &str) -> Region {
    let rows: Vec<_> = capture.lines().collect();
    if let Some(end) = rows
        .iter()
        .rposition(|row| row.trim_start().starts_with("╹▀"))
        && end > 0
        && rows[end - 1].trim_start().starts_with('┃')
    {
        if rows[end - 1]
            .trim()
            .strip_prefix('┃')
            .is_some_and(|row| row.trim() == "Shell")
            && rows[end + 1..]
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .next_back()
                .is_some_and(|last| {
                    last.starts_with("esc exit ") && unfinished(last, "esc exit shell mode")
                })
        {
            return Region::Redrawing(crate::family_patterns::REASON_SHELL);
        }
        return Region::From(end + 1);
    }
    Region::LastRows
}

fn status(row: &str) -> bool {
    row.starts_with("  ")
        && (row.contains("? for shortcuts")
            || row.contains(" · /")
            || row.contains(" · ~/")
            || row.contains("% context left")
            || row.trim().split(" · ").any(|item| item == "Ready"))
}

// A centered picker can have a normal-looking composer below it.
// Require both the adjacent control footer and a focused numbered choice.
// An older picker followed by transcript output no longer owns the prompt.
fn picker_above(rows: &[&str]) -> bool {
    let mut lines = rows
        .iter()
        .rev()
        .map(|r| r.trim())
        .filter(|r| !r.is_empty());
    if lines.next() != Some("enter select · esc back") {
        return false;
    }
    // The selected row may be followed by several wrapped explanations.
    lines.take(24).any(|r| {
        r.strip_prefix("› ")
            .and_then(|word| word.split_once(". "))
            .is_some_and(|(number, label)| number.parse::<u16>().is_ok() && !label.is_empty())
    })
}

fn codex_region(capture: &str) -> Region {
    let rows: Vec<_> = capture.lines().collect();
    // A bare box may follow a rule printed by the answer itself.
    let plain = rows
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, row)| !row.trim().is_empty())
        .take(6)
        .find(|(_, row)| **row == "›" || row.starts_with("› "));
    let (top, input, end) = if let Some((i, _)) = plain
        && !rows[i + 1..].iter().any(|row| rule(row))
    {
        let Some(footer) = rows[i + 1..].iter().position(|row| status(row)) else {
            return Region::LastRows;
        };
        (i, i, i + 1 + footer)
    } else if let Some((top, bottom)) = frame(&rows)
        && rows[top + 1].starts_with('›')
    {
        (top, top + 1, bottom)
    } else {
        return Region::LastRows;
    };

    let question = rows[..top]
        .iter()
        .rev()
        .filter(|r| !r.trim().is_empty())
        .take(6)
        .any(|r| r.contains("main prompt") || r.trim() == "enter submit");
    let first = rows[input].strip_prefix('›').unwrap_or_default();
    let mut words = std::iter::once(first)
        .chain(rows[input + 1..end].iter().copied())
        .flat_map(str::split_whitespace);
    let menu = words
        .next()
        .is_some_and(|word| word.starts_with(['!', '/', '?', '#', '@', '$']))
        || words.any(|word| word.starts_with(['@', '$']));
    if picker_above(&rows[..top]) {
        Region::Picker
    } else if question || menu {
        Region::LastRows
    } else {
        Region::CodexDraft { top, end }
    }
}

/// Only a visible, ordinary Codex composer is safe to recheck. Without a frame,
/// require a shortcuts hint below the latest input.
/// Do not mistake a transcript row above a clipped shell, overlay or editor for input.
pub(crate) fn codex_composer(capture: &str) -> Option<CodexComposer> {
    let rows: Vec<_> = capture
        .lines()
        .rev()
        .map(str::trim_end)
        .filter(|row| !row.is_empty())
        .take(10)
        .collect();
    // Rows are newest first. A divider above the input belongs to the answer.
    let input = rows
        .iter()
        .position(|row| *row == "›" || row.starts_with("› "))?;
    let (draft, ready) = if let Some(bottom) = rows[..input].iter().position(|row| rule(row)) {
        let upper = rows.get(input + 1)?;
        if input != bottom + 1 || !rule(upper) || *upper != rows[bottom] {
            return None;
        }
        let draft = rows[input].strip_prefix("› ").unwrap_or_default();
        // The ruled composer can omit shortcuts and trim an empty draft to just ›.
        // Require a status footer below the box. Activity above or below it still
        // owns this send, and the draft itself cannot supply either signal.
        let footer = &rows[..bottom];
        let status = footer.iter().any(|row| {
            row.contains("? for shortcuts")
                || row.contains(" · /")
                || row.contains(" · ~/")
                || row.trim().split(" · ").any(|item| item == "Ready")
        });
        let working = codex::ruled_busy(&rows[bottom + 3..], footer);
        (draft, status && !working)
    } else {
        if !rows[..input]
            .iter()
            .any(|row| row.contains("? for shortcuts"))
        {
            return None;
        }
        (
            rows[input].strip_prefix("› ").unwrap_or_default(),
            shows_prompt(capture),
        )
    };
    let leading = draft.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    (!leading.starts_with(['!', '/', '@', '?'])).then(|| CodexComposer {
        draft: draft.to_owned(),
        ready,
    })
}

/// The draft is checked across redraws. A working turn can accept a follow-up through
/// the same composer, so only positive ready evidence can put that turn before the send.
pub(crate) struct CodexComposer {
    pub draft: String,
    pub ready: bool,
}
