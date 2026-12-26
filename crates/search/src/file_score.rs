use crate::snippet::MAX_RANGES;

// A nearby word boundary is more informative than a convenient letter in a
// different component. Bound the lookahead to keep matching linear.
const WORD_LOOKAHEAD: usize = 8;
const WORD_START_BONUS: i64 = 20;

fn fold(c: char, case_sensitive: bool) -> char {
    if case_sensitive {
        c
    } else if c.is_ascii() {
        c.to_ascii_lowercase()
    } else if matches!(c, '가'..='힣') {
        // Precomposed Hangul syllables have no case.
        c
    } else {
        c.to_lowercase().next().unwrap_or(c)
    }
}

fn word_start<T: Copy + Into<char>>(path: &[T], i: usize) -> bool {
    if i == 0 {
        return true;
    }
    let prev = path[i - 1].into();
    !prev.is_alphanumeric() || (prev.is_lowercase() && path[i].into().is_uppercase())
}

/// Walk matched and unmatched spans once, including astral characters.
fn utf16(path: &str, spans: &mut [(u32, u32)]) {
    let mut chars = path.chars();
    let (mut previous, mut units) = (0, 0);
    for (from, to) in spans {
        for boundary in [from, to] {
            units += chars
                .by_ref()
                .take((*boundary - previous) as usize)
                .map(|c| c.len_utf16() as u32)
                .sum::<u32>();
            previous = *boundary;
            *boundary = units;
        }
    }
}

struct Walk {
    score: i64,
    ranges: Vec<(u32, u32)>,
    has_adjacent: bool,
}

struct Pattern {
    chars: Vec<char>,
    prefix: Vec<usize>,
}

impl Pattern {
    fn new(chars: Vec<char>) -> Self {
        // KMP failure links also cover overlapping substring matches.
        let mut prefix = vec![0; chars.len()];
        for i in 1..chars.len() {
            let mut j = prefix[i - 1];
            while j > 0 && chars[i] != chars[j] {
                j = prefix[j - 1];
            }
            prefix[i] = j + usize::from(chars[i] == chars[j]);
        }
        Self { chars, prefix }
    }

    fn best_substring<T: Copy + Into<char>>(
        &self,
        path: &[T],
        name: usize,
        sensitive: bool,
    ) -> Option<(i64, usize)> {
        let q = &self.chars;
        let mut matched = 0;
        let mut best = None;
        for (i, &c) in path.iter().enumerate() {
            let c = fold(c.into(), sensitive);
            while matched > 0 && c != q[matched] {
                matched = self.prefix[matched - 1];
            }
            if c != q[matched] {
                continue;
            }
            matched += 1;
            if matched == q.len() {
                let start = i + 1 - q.len();
                let bonus = 100 * i64::from(word_start(path, start))
                    + 200 * i64::from(start >= name)
                    + 80 * i64::from(start == name)
                    + 120 * i64::from(start == name && i + 1 == path.len());
                if best.is_none_or(|(prior, _)| bonus > prior) {
                    best = Some((bonus, start));
                }
                if start == name {
                    break;
                }
                matched = self.prefix[matched - 1];
            }
        }
        best
    }
}

/// Query and scratch space are shared by all candidates in a single ranking.
pub(crate) struct FileScorer {
    compact: Pattern,
    literal: Option<Pattern>,
    latest: Vec<usize>,
    sensitive: bool,
}

impl FileScorer {
    pub(crate) fn new(text: &str, sensitive: bool) -> Self {
        let chars: Vec<_> = text.trim().chars().map(|c| fold(c, sensitive)).collect();
        let (compact, literal) = if chars.iter().any(|c| c.is_whitespace()) {
            let compact = chars
                .iter()
                .copied()
                .filter(|c| !c.is_whitespace())
                .collect();
            (compact, Some(Pattern::new(chars)))
        } else {
            (chars, None)
        };
        Self {
            compact: Pattern::new(compact),
            literal,
            latest: Vec::new(),
            sensitive,
        }
    }

    pub(crate) fn score(&mut self, path: &str) -> Option<(i64, Vec<(u32, u32)>)> {
        if self.compact.chars.is_empty() || self.compact.chars.len() > path.len() {
            return None;
        }
        if path.is_ascii() {
            return self.match_path(path.as_bytes());
        }
        let chars: Vec<_> = path.chars().collect();
        let (score, mut ranges) = self.match_path(&chars)?;
        utf16(path, &mut ranges);
        Some((score, ranges))
    }

    fn match_path<T: Copy + Into<char>>(&mut self, path: &[T]) -> Option<(i64, Vec<(u32, u32)>)> {
        let q = &self.compact.chars;
        if q.len() > path.len() {
            return None;
        }
        let name = path
            .iter()
            .rposition(|&c| c.into() == '/')
            .map_or(0, |i| i + 1);
        let penalty = path.len() as i64;
        let hit = |start: usize, len: usize, bonus: i64| {
            (
                1000 + bonus - penalty,
                vec![(start as u32, (start + len) as u32)],
            )
        };
        if let Some(literal) = &self.literal
            && let Some((bonus, start)) = literal.best_substring(path, name, self.sensitive)
        {
            // Exact path or basename, then literal substring, then compact matches.
            // Each step exceeds any u32 path length plus the usual match bonuses.
            const STEP: i64 = 1 << 33;
            let len = literal.chars.len();
            let exact = len == path.len() || (start == name && start + len == path.len());
            let priority = if exact { 2 * STEP } else { STEP };
            return Some(hit(start, len, priority + bonus));
        }
        if let Some((bonus, start)) = self.compact.best_substring(path, name, self.sensitive) {
            return Some(hit(start, q.len(), bonus));
        }

        let folded = |i: usize| fold(path[i].into(), self.sensitive);
        // A backwards pass bounds every choice by the last position that
        // still has a viable suffix. Prefer the basename if it fits there.
        self.latest.resize(q.len(), 0);
        let mut before = path.len();
        for (slot, &c) in self.latest.iter_mut().zip(q).rev() {
            before = (0..before).rfind(|&i| folded(i) == c)?;
            *slot = before;
        }
        let in_name = self.latest[0] >= name;
        let mut best = self.walk(path, name, in_name, false)?;
        if in_name
            && self.literal.is_none()
            && best.has_adjacent
            && let Some(other) = self.walk(path, name, true, true)
            && other.score > best.score
        {
            best = other;
        }
        Some((best.score - penalty, best.ranges))
    }

    /// Both walks use the same viable suffixes. The caller deducts path length.
    fn walk<T: Copy + Into<char>>(
        &self,
        path: &[T],
        name: usize,
        in_name: bool,
        jump: bool,
    ) -> Option<Walk> {
        let q = &self.compact.chars;
        let folded = |i: usize| fold(path[i].into(), self.sensitive);
        let mut jumps = 0;
        let mut has_adjacent = false;
        let mut at = if in_name { name } else { 0 };
        let mut ranges: Vec<(u32, u32)> = Vec::new();
        let mut score = 200 * i64::from(in_name);
        let mut interior_skips = 0;
        let mut start = 0;
        for (index, (&c, &last)) in q.iter().zip(&self.latest).enumerate() {
            let first = (at..=last).find(|&i| folded(i) == c)?;
            let adjacent = index > 0 && first == at;
            let next = if adjacent && !jump {
                first
            } else {
                (first..=last.min(first + WORD_LOOKAHEAD))
                    .find(|&i| folded(i) == c && word_start(path, i))
                    .unwrap_or(first)
            };
            // Give back the bonus for a word start bought by breaking a run.
            jumps += usize::from(adjacent && next != first);
            let boundary = word_start(path, next);
            if index == 0 {
                start = next;
                score += 80 * i64::from(next == name);
            } else if in_name && !boundary {
                // Allow one omitted letter per gap. Longer jumps into a word
                // are weaker evidence than jumping to another initial.
                interior_skips += (next - at).saturating_sub(1);
            }
            score += WORD_START_BONUS * i64::from(boundary) + 10 * i64::from(next >= name);
            if index > 0 && at == next {
                has_adjacent = true;
                if let Some((_, end)) = ranges.last_mut()
                    && *end == next as u32
                {
                    *end += 1;
                }
            } else {
                score -= 5;
                if ranges.len() < MAX_RANGES {
                    ranges.push((next as u32, (next + 1) as u32));
                }
            }
            at = next + 1;
        }
        let gaps = at - start - q.len();
        let cap = if self.literal.is_some() { 4 } else { 7 };
        let gap_penalty =
            2 * gaps as i64 + WORD_START_BONUS * (jumps + interior_skips.min(cap)) as i64;
        Some(Walk {
            score: score.min(900) - gap_penalty,
            ranges,
            has_adjacent,
        })
    }
}

/// Higher scores favor substrings, basename prefixes and compact word matches.
/// The returned half-open ranges count UTF-16 code units.
pub fn score(query: &str, path: &str, case_sensitive: bool) -> Option<(i64, Vec<(u32, u32)>)> {
    FileScorer::new(query, case_sensitive).score(path)
}

#[cfg(test)]
mod tests {
    use super::{FileScorer, fold, score};

    #[test]
    fn keeping_the_adjacent_letter_wins_a_tie() {
        let name = "CodeEditor.tsx";
        let mut scorer = FileScorer::new("ded", false);
        let (_, marks) = scorer.score(name).expect("match");
        let first = scorer.walk(name.as_bytes(), 0, true, false).expect("first");
        let second = scorer.walk(name.as_bytes(), 0, true, true).expect("second");
        assert_eq!(first.score, second.score);
        assert_eq!(second.ranges, [(2, 3), (4, 6)]);
        assert_eq!(marks, [(2, 4), (5, 6)]);
    }

    #[test]
    fn folding_matches_unicode_for_every_scalar_including_hangul() {
        for c in '\0'..=char::MAX {
            assert_eq!(
                fold(c, false),
                c.to_lowercase().next().unwrap_or(c),
                "{c:?}"
            );
            assert_eq!(fold(c, true), c, "{c:?}");
        }
    }

    #[test]
    fn mixed_hangul_names_keep_case_accents_and_utf16_ranges() {
        let path = "📦/가É Σ𐐀힣.ts";
        let exact = score("가É Σ𐐀힣", path, true).expect("literal");
        assert_eq!(exact.1, [(3, 10)]);
        assert_eq!(score("가é σ𐐨힣", path, false), Some(exact));
        assert_eq!(score("가é σ𐐨힣", path, true), None);
        assert_eq!(score("가e σ𐐨힣", path, false), None);
    }
}
