//! The contentless index cannot return highlight() text. SQLite also exposes
//! unicode61 as a table of folded words and their original byte offsets.
use super::{MAX_RANGES, RegexMatcher, fts_matches, hangul, indexed_text, prefix_char};
use rusqlite::{Connection, Result};
use std::{collections::VecDeque, ops::Range};

pub(super) struct Tokens<'a> {
    runs: Vec<&'a str>,
    plain: bool,
    prepared: Option<(Connection, Vec<Vec<String>>)>,
}

impl<'a> Tokens<'a> {
    pub(super) fn new(input: &'a str) -> Self {
        let runs: Vec<_> = input
            .split_whitespace()
            .flat_map(|word| word.split(hangul))
            .filter(|run| run.chars().any(char::is_alphanumeric))
            .collect();
        let plain = runs
            .iter()
            .all(|s| s.bytes().all(|b| b.is_ascii_alphanumeric()));
        Self {
            runs,
            plain,
            prepared: None,
        }
    }

    fn prepare(&self) -> Result<(Connection, Vec<Vec<String>>)> {
        // No writes to the read-only index and no second copy of the notes on disk.
        let db = Connection::open_in_memory()?;
        db.execute_batch("CREATE VIRTUAL TABLE words USING fts3tokenize(unicode61)")?;
        let mut phrases = Vec::new();
        for &run in &self.runs {
            let tokens = db
                .prepare_cached("SELECT token FROM words WHERE input=?")?
                .query_map([run], |r| r.get(0))?
                .collect::<Result<Vec<String>>>()?;
            if !tokens.is_empty() {
                phrases.push(tokens);
            }
        }
        phrases.sort_by_key(|p| std::cmp::Reverse(p.len()));
        Ok((db, phrases))
    }

    pub(super) fn marks(
        &mut self,
        matcher: &RegexMatcher,
        text: &str,
    ) -> Result<Vec<Range<usize>>> {
        let mut marks = fts_matches(matcher, text);
        if self.runs.is_empty() || text.is_empty() || (self.plain && text.is_ascii()) {
            return Ok(marks);
        }
        if self.prepared.is_none() {
            self.prepared = Some(self.prepare()?);
        }
        let Some((db, phrases)) = &self.prepared else {
            return Ok(marks);
        };
        let Some(longest) = phrases.first() else {
            return Ok(marks);
        };
        let indexed = indexed_text(text);
        let mut statement =
            db.prepare_cached("SELECT token, start, end FROM words WHERE input=?")?;
        let mut rows = statement.query([indexed.as_ref()])?;
        let mut window = VecDeque::with_capacity(longest.len());
        let mut extra = 0;
        let mut breaks = text
            .char_indices()
            .scan(false, |after, (at, c)| {
                let split = *after && prefix_char(c);
                *after = hangul(c);
                Some(split.then_some(at))
            })
            .flatten()
            .peekable();
        let mut found = Vec::new();
        while let Some(row) = rows.next()? {
            let start: usize = row.get(1)?;
            let end: usize = row.get(2)?;
            // Synthetic spaces precede whole tokens, never a byte within one.
            while breaks.peek().is_some_and(|at| at + extra < start) {
                breaks.next();
                extra += 1;
            }
            if window.len() == longest.len() {
                window.pop_front();
            }
            window.push_back((start - extra, row.get::<_, String>(0)?));
            for phrase in phrases {
                let Some(i) = window.len().checked_sub(phrase.len()) else {
                    continue;
                };
                let (last, exact) = phrase.split_last().expect("nonempty phrase");
                if !window[window.len() - 1].1.starts_with(last)
                    || !window
                        .iter()
                        .skip(i)
                        .zip(exact)
                        .all(|((_, word), term)| word == term)
                {
                    continue;
                }
                let range = window[i].0..end - extra;
                // Keep the precise literal prefix and adjacent Hangul marks when available.
                if !marks.iter().any(|m| m.start == range.start) {
                    found.push(range);
                }
                break;
            }
            if found.len() == MAX_RANGES {
                break;
            }
        }
        marks.extend(found);
        marks.sort_by_key(|r| (r.start, std::cmp::Reverse(r.end)));
        let mut end = 0;
        marks.retain(|r| {
            let keep = r.start >= end;
            if keep {
                end = r.end;
            }
            keep
        });
        marks.truncate(MAX_RANGES);
        Ok(marks)
    }
}
