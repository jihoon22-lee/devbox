//! Canonicalize exact changed runs rather than comparing context or line counts alone.
use super::MAX_EDITS;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Edit {
    pub old_start: u32,
    pub old_count: u32,
    pub new_start: u32,
    pub new_count: u32,
    // Never returned by RPC. Includes the sign and actual line ending of every changed line.
    signature: [u8; 32],
}

struct Run {
    old: u32,
    new: u32,
    digest: Sha256,
}

impl Run {
    fn start(old: u32, new: u32) -> Self {
        Self {
            old,
            new,
            digest: Sha256::new(),
        }
    }

    fn line(&mut self, sign: u8, text: &str, newline: bool) {
        self.digest.update([sign, u8::from(newline)]);
        self.digest.update((text.len() as u64).to_le_bytes());
        self.digest.update(text.as_bytes());
    }

    fn finish(self, old: u32, new: u32) -> Edit {
        Edit {
            old_start: self.old,
            old_count: old - self.old,
            new_start: self.new,
            new_count: new - self.new,
            signature: self.digest.finalize().into(),
        }
    }
}

/// A pure addition with the same signature as its corresponding unified diff.
pub(super) fn addition(text: &str) -> Vec<Edit> {
    if text.is_empty() {
        return vec![];
    }
    let mut run = Run::start(1, 1);
    let mut new = 1;
    for line in text.split_inclusive('\n') {
        let content = line.strip_suffix('\n');
        run.line(b'+', content.unwrap_or(line), content.is_some());
        new += 1;
    }
    vec![run.finish(1, new)]
}

fn coordinate(text: &str) -> Option<(u32, u32)> {
    let (start, count) = text.split_once(',').unwrap_or((text, "1"));
    let at: u32 = start.parse().ok()?;
    let count: u32 = count.parse().ok()?;
    // In a unified diff "-0,0" denotes the gap before line one and "-1,0" the gap after it.
    let at = if count == 0 { at.checked_add(1)? } else { at };
    (at > 0).then_some((at, at.checked_add(count)?))
}

/// Parse complete unified hunks only. A report about a fragment with unknown location, a
/// partial body, a second file or an unrecognized marker is not evidence of authorship.
pub fn hunks(diff: &str) -> Option<Vec<Edit>> {
    if diff.contains('\0') || !diff.ends_with('\n') {
        return None;
    }
    let mut edits = Vec::new();
    let mut lines = diff.split_terminator('\n').peekable();
    let mut previous = (1, 1);
    while let Some(header) = lines.next() {
        let (coordinates, _) = header.strip_prefix("@@ -")?.split_once(" @@")?;
        let (left, right) = coordinates.split_once(" +")?;
        let (mut old, old_end) = coordinate(left)?;
        let (mut new, new_end) = coordinate(right)?;
        if old < previous.0 || new < previous.1 {
            return None;
        }
        let mut run: Option<Run> = None;
        let before = edits.len();
        while lines.peek().is_some_and(|line| !line.starts_with("@@")) {
            let raw = lines.next()?;
            let (sign, text) = raw.split_at_checked(1)?;
            let ended = !matches!(
                lines.peek().copied(),
                Some("\\ No newline at end of file" | "\\ No newline at end of text")
            );
            if !ended {
                lines.next();
            }
            match sign {
                " " => {
                    if let Some(active) = run.take() {
                        edits.push(active.finish(old, new));
                    }
                }
                "+" | "-" => run.get_or_insert_with(|| Run::start(old, new)).line(
                    sign.as_bytes()[0],
                    text,
                    ended,
                ),
                _ => return None,
            }
            old = old.checked_add(u32::from(sign != "+"))?;
            new = new.checked_add(u32::from(sign != "-"))?;
            if old > old_end || new > new_end || edits.len() > MAX_EDITS {
                return None;
            }
        }
        if let Some(active) = run {
            edits.push(active.finish(old, new));
        }
        if old != old_end || new != new_end || edits.len() == before || edits.len() > MAX_EDITS {
            return None;
        }
        previous = (old_end, new_end);
    }
    (!edits.is_empty()).then_some(edits)
}
