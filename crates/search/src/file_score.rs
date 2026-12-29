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

fn bonus(path_len: usize, name: usize, start: usize, len: usize, boundary: bool) -> i64 {
    100 * i64::from(boundary)
        + 200 * i64::from(start >= name)
        + 80 * i64::from(start == name)
        + 120 * i64::from(start == name && start + len == path_len)
}

fn direct<const MARK: bool>(score: i64, start: usize, len: usize) -> (i64, Vec<(u32, u32)>) {
    (
        score,
        if MARK {
            vec![(start as u32, (start + len) as u32)]
        } else {
            Vec::new()
        },
    )
}

// An eight-byte hint per cached name. There is no second string or per-file
// allocation. A non-ASCII path always takes the full Unicode scoring path.
#[derive(Clone, Copy, Debug)]
pub(crate) struct NameHint {
    letters: u32,
    name: u16,
    starts: u16,
}

// ASCII letters in either case share the same low five bits. Punctuation
// can set an extra bit, but this filter only rejects impossible matches.
fn letter(byte: u8) -> u32 {
    1 << (byte & 31)
}

fn letters(text: &[u8]) -> u32 {
    text.iter().fold(0, |set, &c| set | letter(c))
}

impl NameHint {
    pub(crate) fn new(path: &str) -> Self {
        if !path.is_ascii() || path.len() >= u16::MAX as usize {
            return Self {
                letters: 0,
                name: u16::MAX,
                starts: 0,
            };
        }
        let name = path.rfind('/').map_or(0, |i| i + 1);
        let text = path.as_bytes();
        let mut starts = 0;
        for i in 0..16.min(text.len() - name) {
            if word_start(text, name + i) {
                starts |= 1 << i;
            }
        }
        Self {
            letters: letters(text),
            name: name as u16,
            starts,
        }
    }

    fn boundary(self, index: usize) -> Option<bool> {
        let offset = index.checked_sub(self.name as usize)?;
        (offset < 16).then(|| self.starts & (1 << offset) != 0)
    }
}

/// A short ASCII word fits in a single register. Keep its last bytes
/// directly, with no hashing or allocation. Other queries use KMP.
#[derive(Clone, Copy)]
struct ShortWord {
    value: u64,
    mask: u64,
    letters: u32,
    len: usize,
    fold: u8,
}

struct Scan {
    literal: Option<(i64, usize)>,
    can_match_name: bool,
    can_match_path: bool,
}

impl ShortWord {
    fn new(text: &str, case: bool) -> Option<Self> {
        let bytes = text.trim().as_bytes();
        if !(1..=8).contains(&bytes.len()) {
            return None;
        }
        // For ASCII letters only, the two cases differ at bit five.
        let fold = if case { 0 } else { 0x20 };
        let mut value = 0u64;
        let mut letters = 0;
        for &c in bytes {
            if !c.is_ascii_alphabetic() {
                return None;
            }
            value = (value << 8) | u64::from(c | fold);
            letters |= letter(c);
        }
        Some(Self {
            value,
            mask: u64::MAX >> (8 * (8 - bytes.len())),
            letters,
            len: bytes.len(),
            fold,
        })
    }

    // Check just the ordered letters, from the end. All short queries are
    // ASCII alphabetic, so the same fold as the literal window is exact.
    fn possible(self, bytes: &[u8]) -> bool {
        self.locate::<false>(bytes, |_, _| {}).is_some()
    }

    // Return the latest viable start. After each reverse match, rest.len()
    // is its index in the original byte slice.
    // When a filename match is required, do not cross the final slash.
    fn locate<const NAME_ONLY: bool>(
        self,
        bytes: &[u8],
        mut record: impl FnMut(usize, usize),
    ) -> Option<usize> {
        let mut rest = bytes.iter().rev();
        let mut last = self.value;
        for index in (0..self.len).rev() {
            let &found =
                rest.find(|&&c| (NAME_ONLY && c == b'/') || c | self.fold == last as u8)?;
            if NAME_ONLY && found == b'/' {
                return None;
            }
            record(index, rest.len());
            last >>= 8;
        }
        Some(rest.len())
    }

    fn scan(self, path: &[u8], name: usize, hint: Option<NameHint>) -> Scan {
        // A basename hit always beats a folder hit. A word boundary wins
        // within either part, otherwise keep the leftmost substring.
        let find = |part: &[u8], offset: usize, seen: &mut u32| {
            let mut window = 0u64;
            let mut earliest = None;
            for (i, &c) in part.iter().enumerate() {
                window = (window << 8) | u64::from(c | self.fold);
                *seen |= letter(c);
                if window & self.mask == self.value {
                    // The leading byte of a word is never zero.
                    let position = offset + i + 1 - self.len;
                    if hint
                        .and_then(|h| h.boundary(position))
                        .unwrap_or_else(|| word_start(path, position))
                    {
                        return Some((position, true));
                    }
                    earliest.get_or_insert((position, false));
                }
            }
            earliest
        };
        // A folder match can compete with initials in the filename. Check
        // that they are possible without walking every basename again.
        let mut seen = 0;
        let start = find(&path[name..], name, &mut seen);
        let can_match_name = self.letters & !seen == 0;
        let start = start.or_else(|| find(&path[..name], 0, &mut seen));
        Scan {
            literal: start.map(|(i, boundary)| {
                (
                    1000 + bonus(path.len(), name, i, self.len, boundary) - path.len() as i64,
                    i,
                )
            }),
            can_match_name,
            can_match_path: self.letters & !seen == 0,
        }
    }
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
                let bonus = bonus(path.len(), name, start, q.len(), word_start(path, start));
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
    // Lower bound for the ordinary ranking and for the diverse first choices.
    // Only applies during selection, never when marking the winners.
    pub(super) floor: i64,
    short: Option<ShortWord>,
    compact: Pattern,
    literal: Option<Pattern>,
    latest: Vec<usize>,
    unicode: Vec<char>,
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
            floor: i64::MIN,
            short: ShortWord::new(text, sensitive),
            compact: Pattern::new(compact),
            literal,
            latest: Vec::new(),
            unicode: Vec::new(),
            sensitive,
        }
    }

    pub(crate) fn score(&mut self, path: &str) -> Option<(i64, Vec<(u32, u32)>)> {
        self.evaluate::<true>(path)
    }

    /// No candidate needs a highlight vector during the selection pass.
    #[cfg(test)]
    pub(crate) fn points(&mut self, path: &str) -> Option<(i64, bool)> {
        self.points_with(path, None)
    }

    pub(crate) fn points_with(
        &mut self,
        path: &str,
        hint: Option<NameHint>,
    ) -> Option<(i64, bool)> {
        let hint = hint.filter(|h| h.name != u16::MAX);
        if let Some(query) = self.short
            && (hint.is_some() || path.is_ascii())
        {
            if hint.is_some_and(|h| query.letters & !h.letters != 0) {
                return None;
            }
            // A folder literal earns at most 1000 + 100 before the length
            // penalty. A fuzzy match earns at most 900. Even below both
            // cutoffs, keep possible name matches for the alternative slots.
            let bytes = path.as_bytes();
            let mut end = bytes.len();
            if 1100 - (bytes.len() as i64) < self.floor {
                if let Some(h) = hint {
                    query.possible(&bytes[h.name as usize..]).then_some(())?;
                } else {
                    end = query.locate::<true>(bytes, |_, _| {})?;
                }
            } else if query.len >= 4 && !query.possible(bytes) {
                return None;
            }
            let name = hint.map_or_else(
                || path[..end].rfind('/').map_or(0, |i| i + 1),
                |h| h.name as usize,
            );
            let scan = query.scan(bytes, name, hint);
            if !scan.can_match_path {
                return None;
            }
            if let Some((points, _)) = scan.literal {
                return Some((points, scan.can_match_name));
            }
            return self
                .fuzzy::<false, _>(path.as_bytes(), name)
                .map(|(points, _)| (points, scan.can_match_name));
        }
        self.evaluate::<false>(path)
            .map(|(points, _)| (points, true))
    }

    fn evaluate<const MARK: bool>(&mut self, path: &str) -> Option<(i64, Vec<(u32, u32)>)> {
        if self.compact.chars.is_empty() || self.compact.chars.len() > path.len() {
            return None;
        }
        if path.is_ascii() {
            return self.match_path::<MARK, _>(path.as_bytes());
        }
        let mut chars = std::mem::take(&mut self.unicode);
        chars.clear();
        chars.extend(path.chars());
        let hit = self.match_path::<MARK, _>(&chars);
        self.unicode = chars;
        let (score, mut ranges) = hit?;
        if MARK {
            utf16(path, &mut ranges);
        }
        Some((score, ranges))
    }

    fn match_path<const MARK: bool, T: Copy + Into<char>>(
        &mut self,
        path: &[T],
    ) -> Option<(i64, Vec<(u32, u32)>)> {
        let q = &self.compact.chars;
        if q.len() > path.len() {
            return None;
        }
        let name = path
            .iter()
            .rposition(|&c| c.into() == '/')
            .map_or(0, |i| i + 1);
        let hit = |start: usize, len: usize, bonus: i64| {
            direct::<MARK>(1000 + bonus - path.len() as i64, start, len)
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

        self.fuzzy::<MARK, _>(path, name)
    }

    fn fuzzy<const MARK: bool, T: Copy + Into<char>>(
        &mut self,
        path: &[T],
        name: usize,
    ) -> Option<(i64, Vec<(u32, u32)>)> {
        let q = &self.compact.chars;
        let folded = |i: usize| fold(path[i].into(), self.sensitive);
        // A backwards pass bounds every choice by the last position that
        // still has a viable suffix. Prefer the basename if it fits there.
        self.latest.resize(q.len(), 0);
        let mut before = path.len();
        for (slot, &c) in self.latest.iter_mut().zip(q).rev() {
            before = (0..before).rfind(|&i| folded(i) == c)?;
            *slot = before;
        }
        self.fuzzy_matcher().score::<MARK, _>(path, name)
    }

    fn fuzzy_matcher(&self) -> Fuzzy<'_> {
        Fuzzy {
            query: &self.compact.chars,
            latest: &self.latest,
            sensitive: self.sensitive,
            literal: self.literal.is_some(),
        }
    }
}

// Both the reusable scorer and the short-word stack arrays supply these
// same folded letters and latest viable positions to the two forward walks.
struct Fuzzy<'a> {
    query: &'a [char],
    latest: &'a [usize],
    sensitive: bool,
    literal: bool,
}

impl Fuzzy<'_> {
    fn score<const MARK: bool, T: Copy + Into<char>>(
        &self,
        path: &[T],
        name: usize,
    ) -> Option<(i64, Vec<(u32, u32)>)> {
        let penalty = path.len() as i64;
        let in_name = self.latest[0] >= name;
        let mut best = self.walk::<MARK, _>(path, name, in_name, false)?;
        if in_name
            && !self.literal
            && best.has_adjacent
            && let Some(other) = self.walk::<MARK, _>(path, name, true, true)
            && other.score > best.score
        {
            best = other;
        }
        Some((best.score - penalty, best.ranges))
    }

    /// Both walks use the same viable suffixes. The caller deducts path length.
    fn walk<const MARK: bool, T: Copy + Into<char>>(
        &self,
        path: &[T],
        name: usize,
        in_name: bool,
        jump: bool,
    ) -> Option<Walk> {
        let q = self.query;
        let folded = |i: usize| fold(path[i].into(), self.sensitive);
        let mut jumps = 0;
        let mut has_adjacent = false;
        let mut at = if in_name { name } else { 0 };
        let mut ranges: Vec<(u32, u32)> = Vec::new();
        let mut score = 200 * i64::from(in_name);
        let mut interior_skips = 0;
        let mut start = 0;
        for (index, (&c, &last)) in q.iter().zip(self.latest).enumerate() {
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
                if MARK
                    && let Some((_, end)) = ranges.last_mut()
                    && *end == next as u32
                {
                    *end += 1;
                }
            } else {
                score -= 5;
                if MARK && ranges.len() < MAX_RANGES {
                    ranges.push((next as u32, (next + 1) as u32));
                }
            }
            at = next + 1;
        }
        let gaps = at - start - q.len();
        let cap = if self.literal { 4 } else { 7 };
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
    if let Some(word) = ShortWord::new(query, case_sensitive)
        && path.is_ascii()
    {
        let name = path.rfind('/').map_or(0, |i| i + 1);
        let scan = word.scan(path.as_bytes(), name, None);
        if !scan.can_match_path {
            return None;
        }
        if let Some((score, start)) = scan.literal {
            return Some(direct::<true>(score, start, word.len));
        }
        // The packed query already contains the folded letters. No prefix
        // table or heap-allocated scratch is needed for the remaining walk.
        let mut latest = [0; 8];
        word.locate::<false>(path.as_bytes(), |i, index| latest[i] = index)?;
        let chars = word.value.to_be_bytes().map(char::from);
        return Fuzzy {
            query: &chars[8 - word.len..],
            latest: &latest[..word.len],
            sensitive: case_sensitive,
            literal: false,
        }
        .score::<true, _>(path.as_bytes(), name);
    }
    FileScorer::new(query, case_sensitive).score(path)
}

#[cfg(test)]
#[path = "file_score_tests.rs"]
mod tests;
