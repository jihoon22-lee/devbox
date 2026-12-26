//! Codex draws its composer and shortcuts while working too. Waiting patterns
//! are checked separately, before a send or a resumed Ready judgement.
use super::{Observation, codex_composer, last_rows};
use std::time::{Duration, Instant};

pub(super) const TURN_QUIET: Duration = Duration::from_secs(10);

impl Observation {
    pub(super) fn quiet_turn(&self, now: Instant) -> bool {
        let task = &self.snapshot.task;
        now.saturating_duration_since(self.since) >= TURN_QUIET
            && self
                .snapshot
                .binding
                .as_ref()
                .is_some_and(|b| b.unproven_end(task))
            && idle_after(&self.tail, task.follow_ups.last().map(|f| f.text.as_str()))
    }
}

/// A pasted instruction may linger in the box while the tool processes Enter.
pub(crate) fn idle_after(capture: &str, sent: Option<&str>) -> bool {
    let Some(composer) = codex_composer(capture).filter(|c| c.ready) else {
        return false;
    };
    let draft = composer.draft.trim();
    if draft.starts_with("[Pasted Content ") {
        return false;
    }
    let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    draft.is_empty() || sent.is_none_or(|text| !words(text).starts_with(&words(draft)))
}

/// The last input row separates the transcript and progress area from the footer.
/// Its own text can quote the status verbatim (codex-0.167.0/resume-ready.txt).
pub(crate) fn shows_prompt(capture: &str) -> bool {
    let rows = last_rows(capture);
    let Some(input) = rows
        .iter()
        .rposition(|row| *row == "›" || row.starts_with("› "))
    else {
        return false;
    };
    let footer = &rows[input + 1..];
    footer.iter().any(|row| row.contains("? for shortcuts"))
        && !footer.iter().any(|row| busy_footer(row))
        && !progress(&rows[..input], true)
}

/// The ruled composer is read bottom-up. Its box and draft are excluded here.
pub(super) fn ruled_busy(above: &[&str], footer: &[&str]) -> bool {
    let rows: Vec<_> = above.iter().rev().copied().collect();
    footer.iter().any(|row| busy_footer(row)) || progress(&rows, false)
}

/// A legacy draft can wrap below ›. Only a complete status field in that area
/// counts, including a field separated by padding from the shortcuts hint.
fn busy_footer(row: &str) -> bool {
    row.split(" · ")
        .flat_map(|field| field.split("  "))
        .flat_map(|field| field.split(" | "))
        .map(str::trim)
        .any(|field| {
            matches!(
                field,
                "Working" | "• Working" | "tab to queue message" | "esc to interrupt"
            ) || (field.contains(" (") && timer(&compact(field), false))
        })
}

fn compact(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

fn progress(rows: &[&str], legacy: bool) -> bool {
    let mut completed = false;
    for (index, row) in rows.iter().enumerate().rev() {
        let line = row.trim();
        if line.starts_with("› ") {
            break;
        }
        if line.starts_with("Worked for ") {
            if !legacy {
                break;
            }
            completed = true;
            continue;
        }
        if !completed && line == "esc to interrupt" {
            return true;
        }
        // A timer may wrap and a background-job status may sit between it and
        // the composer. Match the status shape, not words mentioned in prose.
        if !line.contains(" (") && !line.starts_with("• ") {
            continue;
        }
        let mut status = String::new();
        for part in &rows[index..] {
            status.extend(part.chars().filter(|c| !c.is_whitespace()));
            if part.contains(')') {
                break;
            }
        }
        if timer(&status, completed) {
            return true;
        }
    }
    false
}

fn timer(status: &str, completed: bool) -> bool {
    let Some((name, timer)) = status.split_once('(') else {
        return false;
    };
    let Some((elapsed, rest)) = timer.split_once(')') else {
        return false;
    };
    if !rest.is_empty() && !rest.starts_with('·') {
        return false;
    }
    // A full live interrupt hint is the stronger signal on a mixed legacy redraw.
    // A bare Working timer above "Worked for" belongs to the transcript.
    let elapsed = match elapsed.strip_suffix("•esctointerrupt") {
        Some(time) => time,
        None if !completed && matches!(name, "Working" | "•Working") => elapsed,
        None => return false,
    };
    elapsed.as_bytes().first().is_some_and(u8::is_ascii_digit)
        && elapsed
            .bytes()
            .all(|b| b.is_ascii_digit() || b"dhms:.".contains(&b))
}
