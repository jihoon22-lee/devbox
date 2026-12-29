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

fn claude_trust_redrawing(rows: &[&str]) -> bool {
    const YES: &str = "Yes, I trust this folder";
    const CONTINUE: &str = "No, continue without these permissions";
    let mut tail = rows
        .iter()
        .rev()
        .map(|row| row.trim())
        .filter(|row| !row.is_empty());
    let Some(last) = tail.next() else {
        return false;
    };
    // The cursor can appear before its label. The ordinary rule takes over
    // on a complete Yes or Continue, but No, exit alone still needs a guard.
    let partial = if let Some(label) = last.strip_prefix('❯') {
        let label = label.trim_start();
        "No, exit".starts_with(label)
            || (label != CONTINUE && CONTINUE.starts_with(label))
            || (label != YES && YES.starts_with(label) && tail.next() == Some("No, exit"))
    } else {
        last != YES && YES.starts_with(last) && tail.next() == Some("❯ No, exit")
    };
    partial
        && tail
            .take(20)
            .take_while(|row| !rule(row))
            .any(|row| row == "Accessing workspace:")
}

fn claude(capture: &str) -> Region {
    let rows: Vec<_> = capture.lines().collect();
    if claude_trust_redrawing(&rows) {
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

// The regular Pi rule needs both decline choices. Until then a focused
// picker can consume Enter even if drawing stopped between complete rows.
fn pi_trust_redrawing(rows: &[&str]) -> bool {
    let Some(title) = rows
        .iter()
        .rposition(|r| r.trim() == "Trust project folder?")
    else {
        return false;
    };
    let mut lines = rows[title + 1..]
        .iter()
        .map(|r| r.trim())
        .filter(|r| !r.is_empty());
    let Some(first) = lines
        .by_ref()
        .take(20)
        .take_while(|r| !rule(r))
        .find(|r| *r == "Trust" || "→ Trust".starts_with(*r))
    else {
        return false;
    };
    let mut focused = match first {
        "Trust" => false,
        "→ Trust" => true,
        // The cursor can be visible before any of the label is painted.
        _ => return lines.next().is_none(),
    };
    for expected in [
        "Trust parent folder",
        "Trust (this session only)",
        "Do not trust",
        "Do not trust (this session only)",
    ] {
        let Some(row) = lines.next() else {
            return focused;
        };
        let label = if let Some(text) = row.strip_prefix('→') {
            focused = true;
            text.trim_start()
        } else {
            row
        };
        if expected == "Trust parent folder" && label.starts_with("Trust parent folder (") {
            continue;
        }
        if label != expected {
            return focused && expected.starts_with(label) && lines.next().is_none();
        }
    }
    false
}

fn pi(capture: &str) -> Region {
    let rows: Vec<_> = capture.lines().collect();
    if pi_trust_redrawing(&rows) {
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
    const SHELL_HINT: &str = "esc exit shell mode";
    let shell = |row: &str| {
        row.trim_start()
            .strip_prefix('┃')
            .is_some_and(|label| label.trim() == "Shell")
    };
    // Before the corner appears, the last row is a mode label only in
    // the editor frame. A quoted Shell row by itself is not enough.
    let mut tail = capture.trim_end().lines().rev().map(str::trim);
    let last = tail.next().unwrap_or_default();
    let previous = tail.next().unwrap_or_default();
    let partial_label = previous.starts_with('┃')
        && last
            .strip_prefix('┃')
            .map(str::trim)
            .is_some_and(|label| !label.is_empty() && "Shell".starts_with(label));
    if partial_label || (last == "╹" && shell(previous)) {
        return Region::Redrawing(crate::family_patterns::REASON_SHELL);
    }
    let rows: Vec<_> = capture.lines().collect();
    if let Some(end) = rows
        .iter()
        .rposition(|row| row.trim_start().starts_with("╹▀"))
        && end > 0
        && rows[end - 1].trim_start().starts_with('┃')
    {
        // Shell and the bottom border can appear before the first hint
        // character. A complete hint is handled by the ordinary shell rule.
        let hint = rows[end + 1..]
            .iter()
            .map(|s| s.trim())
            .rfind(|s| !s.is_empty())
            .unwrap_or_default();
        if shell(rows[end - 1]) && hint != SHELL_HINT && SHELL_HINT.starts_with(hint) {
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

fn picker_number(choice: &str) -> Option<u16> {
    let (number, label) = choice.split_once(". ")?;
    if label.is_empty() {
        return None;
    }
    number.parse().ok()
}

fn picker_alternative(row: &str) -> Option<u16> {
    row.split("  ")
        .skip(1)
        .find_map(|column| picker_number(column.trim_start()))
}

// A centered picker can have a normal-looking composer below it.
// Require both the adjacent control footer and a focused numbered choice.
// An older picker followed by transcript output no longer owns the prompt.
fn picker_above(rows: &[&str]) -> bool {
    const FOOTER: &str = "enter select · esc back";
    const PLAN: &str = "Implement this plan?";
    let mut lines = rows
        .iter()
        .rev()
        .map(|r| r.trim_end())
        .filter(|r| !r.is_empty());
    let Some(footer) = lines.next().and_then(|row| row.strip_suffix(FOOTER)) else {
        return false;
    };
    let lines = lines
        .take(24)
        .take_while(|row| !rule(row) && !row.ends_with(FOOTER));
    // An earlier turn's numbered list or title cannot corroborate a
    // quotation in this reply. A prompt visible behind an option, or
    // without a reply below it, need not mark a separate turn.
    let mut answered = false;
    let current_rows = lines
        .clone()
        .take_while(|row| {
            answered |= row.starts_with("• ");
            if answered && let Some(prompt) = row.strip_prefix("› ") {
                return prompt.contains("› ")
                    || row.ends_with(PLAN)
                    || picker_alternative(row).is_some();
            }
            true
        })
        .count();
    // A request may show through between two choices. Only consider the
    // item directly above it. Compare plain margins exactly, but do not
    // estimate the width of text showing through either margin.
    let above_request = lines.clone().nth(current_rows + 1).and_then(|row| {
        let option = row.trim_start();
        if let Some(number) = picker_number(option) {
            let margin = row.strip_suffix(option)?;
            return (margin.starts_with("   ") && (!footer.trim().is_empty() || margin == footer))
                .then_some(number);
        }
        picker_alternative(row)
    });
    let current = lines.clone().take(current_rows);
    // The reply can show through behind either row. Its old numbered
    // request at the left edge must not count as the focused option.
    let mut reply = !footer.trim().is_empty();
    for (index, row) in lines.enumerate() {
        reply |= row.starts_with("• ");
        let Some((left, choice)) = row.rsplit_once("› ") else {
            continue;
        };
        if reply && left.is_empty() {
            continue;
        }
        let Some(selected) = picker_number(choice) else {
            continue;
        };
        if index < current_rows && left.trim().is_empty() && footer.trim().is_empty() {
            return true;
        }
        if index < current_rows
            && left.ends_with("  ")
            && (footer.starts_with("   ") || !footer.trim().is_empty())
            && above_request.is_some_and(|number| number < selected)
        {
            return true;
        }
        // Text behind the picker can include wide or combining characters.
        // Look for its title or a different option after the two-space
        // cursor gutter instead of inferring terminal columns from text.
        if current.clone().any(|other| {
            other != row
                && (other.ends_with(PLAN)
                    || picker_alternative(other).is_some_and(|number| number != selected))
        }) {
            return true;
        }
    }
    false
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
