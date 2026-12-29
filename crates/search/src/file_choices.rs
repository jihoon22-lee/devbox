//! A short query may describe all word initials, an almost complete file
//! name or a particular spelling. Keep a few alternatives alongside the
//! normal score. Neither a regular expression nor a path uses these rules.
use super::{Candidate, FIRST_CHOICES};

/// A fixed lookahead keeps the first results independent of the requested limit.
pub(super) const WINDOW: usize = 32;

pub(super) fn consider_choice<'a>(
    choices: &mut Vec<Candidate<'a>>,
    hit: &Candidate<'a>,
    sensitive: bool,
) {
    if choices.len() == FIRST_CHOICES && choices.last().is_some_and(|worst| worst <= hit) {
        return;
    }
    let stem = hit.family_stem();
    let same = choices.iter().position(|item| {
        if sensitive {
            item.family_stem() == stem
        } else {
            item.family_stem().eq_ignore_ascii_case(stem)
        }
    });
    if let Some(i) = same {
        if &choices[i] <= hit {
            return;
        }
        choices.remove(i);
    }
    choices.push(*hit);
    choices.sort_unstable();
    choices.truncate(FIRST_CHOICES);
}

fn stem(path: &str) -> &str {
    let name = path.rsplit_once('/').map_or(path, |(_, name)| name);
    name.rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty())
        .map_or(name, |(stem, _)| stem)
}

fn family(path: &str) -> Option<(&str, &str, &str)> {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    let (word, _) = stem.split_once(['-', '_'])?;
    Some((folder, word, ext))
}

/// When four suggestions are siblings of the same word, a search for that
/// word or a typed separator otherwise offers just the shortest suffixes.
/// Retain the best three and offer two further completions alphabetically.
fn siblings<'a>(query: &str, prefix: &mut [Candidate<'a>], nearby: &[Candidate<'a>]) {
    if !query.contains(['-', '_']) && !stem(prefix[0].path).eq_ignore_ascii_case(query) {
        return;
    }
    let Some(group) = family(prefix[1].path) else {
        return;
    };
    let same = |hit: &Candidate| {
        hit.root == prefix[1].root
            && family(hit.path) == Some(group)
            && stem(hit.path).contains(query)
    };
    if !prefix[1..].iter().all(same) {
        return;
    }
    let more = nearby
        .iter()
        .filter(|hit| same(hit) && !prefix.contains(hit));
    let Some(first) = more.clone().min_by_key(|v| v.path) else {
        return;
    };
    let Some(second) = more.filter(|v| *v != first).min_by_key(|v| v.path) else {
        return;
    };
    prefix[FIRST_CHOICES - 2] = *first;
    prefix[FIRST_CHOICES - 1] = *second;
}

/// A run of capitals is a word too: HTTPServer has initials HS.
fn boundary(text: &[u8], i: usize) -> bool {
    i == 0
        || !text[i - 1].is_ascii_alphanumeric()
        || text[i - 1].is_ascii_digit() != text[i].is_ascii_digit()
        || text[i].is_ascii_uppercase()
            && (text[i - 1].is_ascii_lowercase()
                || text.get(i + 1).is_some_and(u8::is_ascii_lowercase))
}

fn initials(text: &[u8], query: &[u8]) -> bool {
    let mut next = query.iter();
    for (i, &c) in text.iter().enumerate() {
        if !c.is_ascii_alphanumeric() {
            continue;
        }
        if boundary(text, i) && next.next().is_none_or(|q| !q.eq_ignore_ascii_case(&c)) {
            return false;
        }
    }
    next.next().is_none()
}

/// The first literal occurrence as typed, otherwise the first case-insensitive
/// one. A match split over two words is less precise than one inside a word.
#[derive(Clone, Copy)]
struct Fragment<'a> {
    hit: Candidate<'a>,
    name: &'a str,
    typed: bool,
    start: usize,
    width: usize,
    words: usize,
}

impl<'a> Fragment<'a> {
    fn new(hit: Candidate<'a>, query: &str) -> Option<Self> {
        let name = stem(hit.path);
        if !name.is_ascii() {
            return None;
        }
        let text = name.as_bytes();
        let typed = name.find(query);
        let start = typed.or_else(|| {
            text.windows(query.len())
                .position(|part| part.eq_ignore_ascii_case(query.as_bytes()))
        })?;
        let mut words = 0;
        let mut width = usize::MAX;
        let mut i = 0;
        while i < text.len() {
            if !text[i].is_ascii_alphanumeric() {
                i += 1;
                continue;
            }
            let at = i;
            i += 1;
            while i < text.len() && text[i].is_ascii_alphanumeric() && !boundary(text, i) {
                i += 1;
            }
            words += 1;
            if start >= at && start + query.len() <= i {
                width = i - at;
            }
        }
        Some(Self {
            hit,
            name,
            typed: typed.is_some(),
            start,
            width,
            words,
        })
    }

    fn style(&self) -> Style {
        if self.name.contains('-') {
            Style::Hyphenated
        } else if self.name.contains('_') {
            Style::Snake
        } else if self.name.bytes().any(|c| c.is_ascii_uppercase()) {
            Style::Capitalized
        } else if self.name.contains('.') {
            Style::Dotted
        } else {
            Style::Plain
        }
    }
}

#[derive(PartialEq, Eq)]
enum Style {
    Hyphenated,
    Snake,
    Capitalized,
    Dotted,
    Plain,
}

/// A short stem should still be visible in a deep directory if the matched
/// word itself is shorter. Keep the leading result unchanged.
fn shorter_stems<'a>(
    shown: &mut [Fragment<'a>],
    available: impl Iterator<Item = Fragment<'a>> + Clone,
) {
    let mut promoted = None;
    if let Some(shortest) = available
        .clone()
        .min_by_key(|part| (part.name.len(), part.name, part.hit.path, part.hit.root))
        && let Some(slot) = shown[1..]
            .iter_mut()
            .rev()
            .find(|part| part.typed && part.width > shortest.width)
    {
        *slot = shortest;
        promoted = Some(shortest.hit);
    }
    // Look across directories for simpler spellings. Require improvements
    // on all three dimensions without lengthening the matched word.
    for candidate in available.filter(|part| Some(part.hit) != promoted).take(2) {
        if let Some(slot) = shown[1..].iter_mut().rev().find(|part| {
            part.typed
                && part.name.len() > candidate.name.len()
                && part.start > candidate.start
                && part.words > candidate.words
                && part.width >= candidate.width
        }) {
            *slot = candidate;
        }
    }
}

/// When all suggestions contain the fragment, compare the spelling and word
/// width. Each replacement gets at most one slot; never evict an exact name.
fn spellings<'a>(query: &str, shown: &mut [Fragment<'a>], other: &mut Vec<Fragment<'a>>) {
    let original: [_; FIRST_CHOICES] = std::array::from_fn(|i| shown[i].hit);
    other.retain(|part| !original.contains(&part.hit));
    let replaceable =
        |part: &Fragment| part.name.len() > query.len() && original.contains(&part.hit);
    // Offer an exact spelling for a folded match of equal width.
    if let Some(&typed) = other.first()
        && let Some(slot) = shown[1..].iter_mut().rev().find(|part| {
            replaceable(part)
                && !part.typed
                && part.width == typed.width
                && part.words >= typed.words
        })
    {
        *slot = typed;
        other.remove(0);
    }
    // Prefer a tighter word in a much shorter name when it matches earlier.
    other.sort_unstable_by_key(|part| (part.width, part.name, part.hit.path, part.hit.root));
    for &candidate in other.iter().take(2) {
        if let Some(slot) = shown[1..].iter_mut().rev().find(|part| {
            replaceable(part)
                && part.typed
                && part.start > candidate.start
                && part.name.len() >= 2 * candidate.name.len()
        }) {
            *slot = candidate;
        }
    }
    // Break a tie between two naming conventions when one is absent.
    if let Some(&candidate) = other
        .iter()
        .filter(|v| !shown.iter().any(|p| p.hit == v.hit))
        .min_by_key(|v| v.hit)
        && shown.iter().all(|v| v.style() != candidate.style())
        && let Some(i) = shown[1..].iter().rposition(|part| {
            replaceable(part)
                && part.start == candidate.start
                && part.name.len() > candidate.name.len()
                && shown
                    .iter()
                    .any(|v| v.hit != part.hit && v.style() == part.style())
        })
    {
        shown[1 + i] = candidate;
    }
}

fn compact_fragments<'a>(query: &str, prefix: &mut [Candidate<'a>], nearby: &[Candidate<'a>]) {
    if query.len() < 3 || !query.bytes().all(|c| c.is_ascii_alphabetic()) {
        return;
    }
    let Some(mut shown) = prefix
        .iter()
        .map(|&hit| Fragment::new(hit, query))
        .collect::<Option<Vec<_>>>()
    else {
        return;
    };
    let mut other = nearby
        .iter()
        .copied()
        .filter_map(|hit| Fragment::new(hit, query))
        .filter(|part| part.typed)
        .collect::<Vec<_>>();
    // A stable traversal across directories, independent of the heap's order.
    other.sort_unstable_by_key(|part| (part.hit.path, part.hit.root));
    let outside = other
        .iter()
        .copied()
        .filter(|part| !prefix.contains(&part.hit) && !nearby[..FIRST_CHOICES].contains(&part.hit));
    shorter_stems(&mut shown, outside);
    spellings(query, &mut shown, &mut other);
    for (slot, part) in prefix.iter_mut().zip(shown) {
        *slot = part.hit;
    }
}

fn contains_in_order(text: &[u8], query: &[u8], sensitive: bool) -> bool {
    let mut chars = text.iter();
    query
        .iter()
        .all(|q| chars.any(|c| c == q || (!sensitive && c.eq_ignore_ascii_case(q))))
}

fn keep<'a>(items: &mut Vec<Candidate<'a>>, hit: Candidate<'a>, limit: usize) {
    let index = items.partition_point(|value| *value < hit);
    if index < limit && items.get(index) != Some(&hit) {
        if items.len() == limit {
            items.pop();
        }
        items.insert(index, hit);
    }
}

fn offer<'a>(prefix: &mut [Candidate<'a>], hit: Candidate<'a>, weaker: impl Fn(&str) -> bool) {
    if !prefix.contains(&hit)
        && let Some(index) = prefix[1..].iter().rposition(|v| weaker(stem(v.path)))
    {
        prefix[1 + index..].rotate_left(1);
        prefix[prefix.len() - 1] = hit;
    }
}

pub(super) struct Alternatives<'q, 'a> {
    query: &'q str,
    lower: bool,
    initials: Vec<Candidate<'a>>,
    omitted: Vec<Candidate<'a>>,
    spelled: Vec<Candidate<'a>>,
}

impl<'q, 'a> Alternatives<'q, 'a> {
    pub(super) fn new(query: &'q str) -> Option<Self> {
        // These byte comparisons only refine short ASCII words. Every other
        // query keeps the Unicode scorer's complete ordering and highlighting.
        if !(2..=32).contains(&query.len())
            || !query
                .bytes()
                .all(|b| b.is_ascii_alphabetic() || matches!(b, b'-' | b'_'))
        {
            return None;
        }
        Some(Self {
            query,
            lower: !query.bytes().any(|c| c.is_ascii_uppercase()),
            initials: Vec::new(),
            omitted: Vec::new(),
            spelled: Vec::new(),
        })
    }

    pub(super) fn consider(&mut self, hit: Candidate<'a>) {
        let q = self.query.as_bytes();
        // When a better name has already filled each slot, avoid splitting
        // the path and scanning the entire stem for every remaining hit.
        let fits =
            |items: &[Candidate<'a>], limit: usize| items.len() < limit || hit < items[limit - 1];
        let initial = self.lower && fits(&self.initials, 2);
        let omission = q.len() >= 4 && fits(&self.omitted, 3);
        let spelling = q.len() >= 3 && fits(&self.spelled, WINDOW);
        if !initial && !omission && !spelling {
            return;
        }
        let name = stem(hit.path).as_bytes();
        if name.len() < q.len() || !name.is_ascii() {
            return;
        }
        if initial && initials(name, q) {
            keep(&mut self.initials, hit, 2);
        }
        let omitted = omission && name.len() == q.len() + 1;
        if (omitted || spelling) && contains_in_order(name, q, true) {
            if omitted {
                keep(&mut self.omitted, hit, 3);
            }
            if spelling {
                keep(&mut self.spelled, hit, WINDOW);
            }
        }
    }

    pub(super) fn arrange(mut self, top: &mut Vec<Candidate<'a>>) {
        if top.len() < FIRST_CHOICES {
            return;
        }
        let query = self.query;
        let q = query.as_bytes();
        let mut prefix = top[..FIRST_CHOICES].to_vec();
        for hit in self.initials {
            offer(&mut prefix, hit, |name| {
                let text = name.as_bytes();
                name.is_ascii()
                    && !initials(text, q)
                    && text
                        .get(..q.len())
                        .is_none_or(|prefix| !prefix.eq_ignore_ascii_case(q))
                    && (q.len() < 3 || !name.contains(query))
            });
        }
        for hit in self.omitted {
            offer(&mut prefix, hit, |name| {
                let text = name.as_bytes();
                name.is_ascii()
                    && !initials(text, q)
                    && !text.windows(q.len()).any(|w| w.eq_ignore_ascii_case(q))
                    && !contains_in_order(text, q, true)
            });
        }
        // Literal matches keep their score order. For skipped letters,
        // prefer a compact stem even when its folder is deep.
        self.spelled.sort_unstable_by_key(|hit| {
            let name = stem(hit.path);
            (if name.contains(query) { 0 } else { name.len() }, *hit)
        });
        for hit in self.spelled.into_iter().take(FIRST_CHOICES) {
            let candidate = stem(hit.path);
            offer(&mut prefix, hit, |name| {
                let text = name.as_bytes();
                if !name.is_ascii()
                    || initials(text, q)
                    || text.eq_ignore_ascii_case(q)
                    // A spelling with gaps cannot replace a literal prefix.
                    // Another contiguous match can still prefer the typed case.
                    || (!candidate.contains(query)
                        && text.get(..q.len()).is_some_and(|start| start.eq_ignore_ascii_case(q)))
                    || contains_in_order(text, q, true)
                {
                    return false;
                }
                if !self.lower || !contains_in_order(text, q, false) {
                    return true;
                }
                if text.windows(q.len()).any(|w| w.eq_ignore_ascii_case(q)) {
                    return q.len() == 3 && candidate.contains(query);
                }
                candidate.contains(['-', '_']) && name.contains(['-', '_'])
            });
        }
        let nearby = &top[..top.len().min(WINDOW)];
        siblings(query, &mut prefix, &nearby[FIRST_CHOICES..]);
        compact_fragments(query, &mut prefix, nearby);
        for (index, choice) in prefix.into_iter().enumerate() {
            super::promote(top, index, choice);
        }
    }
}
