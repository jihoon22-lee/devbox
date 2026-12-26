//! The `index.db` `search` domain: note full text. Rebuildable from the vault;
//! holds no user data of its own (saved searches live in `devbox.db`).
use crate::model::NoteHit;
use crate::snippet::{MAX_RANGES, excerpt, find_all};
use devbox_core::{CoreError, IndexDb};
use grep_matcher::Matcher;
use grep_regex::RegexMatcher;
use regex_syntax::is_word_character;
use rusqlite::{OptionalExtension, Transaction, params};
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::ops::Range;
use tokio_util::sync::CancellationToken;

/// Keep the source text once for display and literal/regex scans. Only the
/// contentless FTS index sees synthetic word breaks and Hangul bigrams.
/// Commit the pending feed with the schema, before any note can be sent.
pub const SEARCH_SCHEMA: &str = "
CREATE TABLE search_vault(id BLOB NOT NULL);
CREATE TABLE search_replay(id INTEGER PRIMARY KEY CHECK(id = 1));
INSERT INTO search_replay VALUES (1);
CREATE TABLE search_docs(id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, hash TEXT NOT NULL,
                         title TEXT NOT NULL, body TEXT NOT NULL);
CREATE VIRTUAL TABLE search_notes USING fts5(title, body, grams, tokenize='unicode61',
                                             content='', contentless_delete=1);";
pub(crate) const SCHEMA_VERSION: u32 = 3;
/// Note excerpt characters, and characters shown before the first match.
const NOTE_SNIPPET: usize = 160;
const NOTE_LEAD: usize = 40;
/// Title characters in a hit.
const MAX_TITLE_CHARS: usize = 256;

/// One note as the notes index read it (vault-relative path, index title, text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedNote {
    pub path: String,
    pub title: String,
    pub body: String,
}

fn hangul(c: char) -> bool {
    ('\u{AC00}'..='\u{D7A3}').contains(&c)
}

fn prefix_char(c: char) -> bool {
    !hangul(c) && c.is_alphanumeric()
}

/// unicode61 joins 서버API into one token. Start a new word where the query's
/// non-Hangul prefix begins. The reverse direction already matches by prefix.
pub fn indexed_text(text: &str) -> Cow<'_, str> {
    if text.is_ascii() {
        return Cow::Borrowed(text);
    }
    let mut out = String::new();
    let mut start = 0;
    let mut after_hangul = false;
    for (i, c) in text.char_indices() {
        if after_hangul && prefix_char(c) {
            out.push_str(&text[start..i]);
            out.push(' ');
            start = i;
        }
        after_hangul = hangul(c);
    }
    if start == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(&text[start..]);
    Cow::Owned(out)
}

/// Check the word boundary in the source so a prefix after Hangul can match
/// without shifting any byte offsets. Hangul runs still match substrings.
pub fn fts_matches(marks: &RegexMatcher, body: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut offset = 0;
    while let Ok(Some(m)) = marks.find_at(body.as_bytes(), offset) {
        let Some(first) = body[m.start()..m.end()].chars().next() else {
            break;
        };
        // unicode61 splits at underscores. Also allow the break
        // immediately after a Hangul syllable.
        let prev = body[..m.start()].chars().next_back();
        let word = is_word_character(first);
        if prefix_char(first)
            && prev != Some('_')
            && !prev.is_some_and(hangul)
            && prev.is_some_and(is_word_character) == word
        {
            // No prefix can start until the next boundary or change of run.
            let Some(next) =
                body[m.start()..].find(|c| !prefix_char(c) || is_word_character(c) != word)
            else {
                break;
            };
            offset = m.start() + next;
            continue;
        }
        found.push(m.start()..m.end());
        if found.len() == MAX_RANGES {
            break;
        }
        offset = m.end();
    }
    found
}

/// Bigrams of each Hangul syllable run plus the run's last syllable, which also
/// separates runs: `데몬재시작` → `데몬 몬재 재시 시작 작`. A phrase of bigrams then
/// matches exactly a substring of one run.
pub fn grams(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut run: Vec<char> = Vec::new();
    let mut flush = |run: &mut Vec<char>| {
        out.extend(run.windows(2).map(|w| w.iter().collect::<String>()));
        if let Some(last) = run.last() {
            out.push(last.to_string());
        }
        run.clear();
    };
    for c in text.chars() {
        if hangul(c) {
            run.push(c);
        } else {
            flush(&mut run);
        }
    }
    flush(&mut run);
    out.join(" ")
}

/// v0.9.0 `crates/search` `build_fts_query`: every whitespace token quoted
/// (`"` doubled) and prefix-matched.
pub(crate) fn build_fts_query(input: &str) -> String {
    input
        .split_whitespace()
        .map(|tok| format!("\"{}\"*", tok.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A MATCH expression and the highlight pattern for its terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FtsQuery {
    pub expr: String,
    pub highlight: String,
}
/// Each whitespace term is split into Hangul and other runs. A Hangul run of two
/// or more syllables is a `grams` phrase (substring match), one syllable a
/// `grams` prefix; other runs are quoted prefix terms of `title`/`body`
/// ([`build_fts_query`]). User text never reaches MATCH unquoted. `None` when no
/// run has a letter or digit (the caller scans instead).
pub fn fts_query(text: &str) -> Option<FtsQuery> {
    let (mut exprs, mut highlights) = (Vec::new(), Vec::new());
    for term in text.split_whitespace() {
        let mut runs: Vec<(bool, String)> = Vec::new();
        for c in term.chars() {
            match runs.last_mut() {
                Some((h, run)) if *h == hangul(c) => run.push(c),
                _ => runs.push((hangul(c), c.to_string())),
            }
        }
        for (is_hangul, run) in runs {
            if is_hangul {
                let g = grams(&run);
                let g = g
                    .rsplit_once(' ')
                    .map_or(g.as_str(), |(bigrams, _)| bigrams);
                exprs.push(if run.chars().count() == 1 {
                    format!("grams : \"{run}\"*")
                } else {
                    format!("grams : \"{g}\"")
                });
            } else if run.chars().any(char::is_alphanumeric) {
                exprs.push(format!("{{title body}} : {}", build_fts_query(&run)));
            } else {
                continue;
            }
            highlights.push(regex_syntax::escape(&run));
        }
    }
    if exprs.is_empty() {
        return None;
    }
    highlights.sort_by_key(|h| std::cmp::Reverse(h.len()));
    Some(FtsQuery {
        expr: exprs.join(" AND "),
        highlight: highlights.join("|"),
    })
}

pub(crate) enum Mode {
    /// MATCH expression and the matcher that highlights its terms.
    Fts(String, RegexMatcher),
    /// Stored titles and bodies run through the matcher (regex or case-sensitive).
    Scan(RegexMatcher),
}

/// Hidden (dot) components, `.trash`, `.devbox-tmp-*` and `.git` are never indexed (CV-F06).
fn indexable(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\0')
        && path
            .split('/')
            .all(|c| !c.is_empty() && c != ".." && !c.starts_with('.'))
        && !devbox_documents::is_internal(path)
}

fn hash(title: &str, body: &str) -> String {
    let mut h = Sha256::new();
    h.update(title.as_bytes());
    h.update([0]);
    h.update(body.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn upsert_one(tx: &Transaction<'_>, n: &IndexedNote) -> rusqlite::Result<bool> {
    let body = n.body.strip_prefix('\u{feff}').unwrap_or(&n.body);
    let digest = hash(&n.title, body);
    let known: Option<(i64, String)> = tx
        .query_row(
            "SELECT id, hash FROM search_docs WHERE path = ?1",
            [&n.path],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let id = match known {
        Some((_, old)) if old == digest => return Ok(false),
        Some((id, _)) => {
            tx.execute(
                "UPDATE search_docs SET hash = ?2, title = ?3, body = ?4 WHERE id = ?1",
                params![id, digest, n.title, body],
            )?;
            tx.execute("DELETE FROM search_notes WHERE rowid = ?1", [id])?;
            id
        }
        None => {
            tx.execute(
                "INSERT INTO search_docs(path, hash, title, body) VALUES (?1, ?2, ?3, ?4)",
                params![n.path, digest, n.title, body],
            )?;
            tx.last_insert_rowid()
        }
    };
    let grams = format!("{} {}", grams(&n.title), grams(body));
    tx.execute(
        "INSERT INTO search_notes(rowid, title, body, grams) VALUES (?1, ?2, ?3, ?4)",
        params![id, indexed_text(&n.title), indexed_text(body), grams],
    )?;
    Ok(true)
}

fn hit(
    path: String,
    title: &str,
    body: &str,
    found: &[Range<usize>],
    title_marks: &[Range<usize>],
) -> NoteHit {
    let (snippet, ranges_utf16) = excerpt(body, found, NOTE_SNIPPET, NOTE_LEAD);
    let title_ranges_utf16 = title_marks
        .iter()
        .map(|m| {
            (
                crate::matcher::utf16_at(title, m.start),
                crate::matcher::utf16_at(title, m.end),
            )
        })
        .collect();
    NoteHit {
        path,
        title: title.to_owned(),
        snippet,
        ranges_utf16,
        title_ranges_utf16,
        found: crate::snippet::note_found(body, found),
    }
}

fn display_title(title: &str) -> &str {
    title
        .char_indices()
        .nth(MAX_TITLE_CHARS)
        .map_or(title, |(end, _)| &title[..end])
}

#[derive(Clone)]
pub(crate) struct NoteIndex {
    db: IndexDb,
    vault: Option<std::path::PathBuf>,
    bound: std::sync::Arc<tokio::sync::Mutex<Option<Vec<u8>>>>,
}
impl NoteIndex {
    /// New and interrupted rebuilds both need a full feed.
    pub fn open(
        db: IndexDb,
        version: u32,
        vault: Option<std::path::PathBuf>,
    ) -> Result<(Self, bool), CoreError> {
        let rebuilt = db.ensure_domain_with_replay("search", version, SEARCH_SCHEMA, |tx| {
            tx.query_row("SELECT EXISTS(SELECT 1 FROM search_replay)", [], |r| {
                r.get(0)
            })
        })?;
        Ok((
            Self {
                db,
                vault,
                bound: Default::default(),
            },
            rebuilt,
        ))
    }

    /// Search can answer before notes starts its first scan. Do not depend on
    /// receiving removals for paths the new vault's index has already forgotten.
    async fn bound_db(&self) -> Result<&IndexDb, CoreError> {
        let Some(vault) = &self.vault else {
            return Ok(&self.db);
        };
        let mut bound = self.bound.lock().await;
        let id = devbox_documents::vault_identity(vault);
        if bound.as_ref() != Some(&id) {
            let current = self.db.write(move |tx| {
                let same: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM search_vault WHERE id=?1)", [&id], |row| row.get(0)
                )?;
                if !same {
                    tx.execute_batch(
                        "DELETE FROM search_notes; DELETE FROM search_docs; DELETE FROM search_vault;
                         INSERT OR IGNORE INTO search_replay VALUES (1);"
                    )?;
                    tx.execute("INSERT INTO search_vault(id) VALUES (?1)", [&id])?;
                }
                Ok(id)
            }).await?;
            *bound = Some(current);
        }
        Ok(&self.db)
    }
    /// `true` when any stored content changed. A leading BOM is not indexed.
    pub async fn upsert(
        &self,
        source: Vec<u8>,
        notes: Vec<IndexedNote>,
    ) -> Result<bool, CoreError> {
        let bound = self.vault.is_some();
        self.bound_db()
            .await?
            .write(move |tx| {
                // A lookup can rebind search while this batch is waiting for its write.
                // Compare inside the insertion transaction, not against the in-memory ID.
                if bound
                    && !tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM search_vault WHERE id=?1)",
                        [&source],
                        |row| row.get::<_, bool>(0),
                    )?
                {
                    return Ok(false);
                }
                let mut changed = false;
                for n in notes.iter().filter(|n| indexable(&n.path)) {
                    changed |= upsert_one(tx, n)?;
                }
                Ok(changed)
            })
            .await
    }
    /// Removes the notes at `paths` and below them; `true` when any existed.
    pub async fn remove(&self, paths: Vec<String>) -> Result<bool, CoreError> {
        self.bound_db().await?
            .write(move |tx| {
                let mut changed = false;
                for path in &paths {
                    let ids: Vec<i64> = tx
                        .prepare(
                            "SELECT id FROM search_docs WHERE path = ?1 OR substr(path, 1, length(?1) + 1) = ?1 || '/'",
                        )?
                        .query_map([path], |r| r.get(0))?
                        .collect::<rusqlite::Result<_>>()?;
                    for id in ids {
                        tx.execute("DELETE FROM search_notes WHERE rowid = ?1", [id])?;
                        tx.execute("DELETE FROM search_docs WHERE id = ?1", [id])?;
                        changed = true;
                    }
                }
                Ok(changed)
            })
            .await
    }
    /// Prune and persist the feed status in one transaction. Only changes
    /// to notes count towards the search revision.
    pub async fn retain(&self, paths: Vec<String>, complete: bool) -> Result<bool, CoreError> {
        self.bound_db()
            .await?
            .write(move |tx| {
                let mut keep: std::collections::HashSet<String> =
                    paths.into_iter().filter(|p| indexable(p)).collect();
                let all: Vec<(i64, String)> = tx
                    .prepare("SELECT id, path FROM search_docs")?
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<rusqlite::Result<_>>()?;
                let mut changed = false;
                for (id, path) in all {
                    if keep.remove(&path) {
                        continue;
                    }
                    tx.execute("DELETE FROM search_notes WHERE rowid = ?1", [id])?;
                    tx.execute("DELETE FROM search_docs WHERE id = ?1", [id])?;
                    changed = true;
                }
                // A promised row is missing. Roll back pruning and let the
                // service record a failed write, just like a failed batch.
                if !keep.is_empty() {
                    return Err(rusqlite::Error::QueryReturnedNoRows);
                }
                if complete {
                    tx.execute("DELETE FROM search_replay", [])?;
                } else {
                    // A failed incremental write may have left only a file marker.
                    tx.execute("INSERT OR IGNORE INTO search_replay VALUES (1)", [])?;
                }
                Ok(changed)
            })
            .await
    }
    /// At most `limit` hits (best first for FTS, by path for a scan) and whether more matched.
    pub async fn search(
        &self,
        mode: Mode,
        limit: usize,
        cancel: CancellationToken,
    ) -> Result<(Vec<NoteHit>, bool), CoreError> {
        self.bound_db().await?
            .read(move |tx| {
                let mut out = Vec::new();
                match mode {
                    Mode::Fts(expr, marks) => {
                        let mut st = tx.prepare(
                            "SELECT d.path, d.title, d.body FROM (SELECT rowid AS id, bm25(search_notes, 4.0, 1.0, 1.0) AS score
                               FROM search_notes WHERE search_notes MATCH ?1 ORDER BY score LIMIT ?2) m
                             JOIN search_docs d ON d.id = m.id
                             ORDER BY m.score, d.path",
                        )?;
                        let mut rows = st.query(params![expr, limit as i64 + 1])?;
                        while let Some(r) = rows.next()? {
                            if cancel.is_cancelled() || out.len() > limit {
                                break;
                            }
                            let body: String = r.get(2)?;
                            let found = fts_matches(&marks, &body);
                            let title: String = r.get(1)?;
                            let shown = display_title(&title);
                            let title_marks = fts_matches(&marks, shown);
                            out.push(hit(r.get(0)?, shown, &body, &found, &title_marks));
                        }
                    }
                    Mode::Scan(m) => {
                        let mut st = tx.prepare(
                            "SELECT path, title, body FROM search_docs ORDER BY path",
                        )?;
                        let mut rows = st.query([])?;
                        while let Some(r) = rows.next()? {
                            if cancel.is_cancelled() || out.len() > limit {
                                break;
                            }
                            let (title, body): (String, String) = (r.get(1)?, r.get(2)?);
                            let found = find_all(&m, &body, MAX_RANGES);
                            let shown = display_title(&title);
                            let title_marks = find_all(&m, shown, MAX_RANGES);
                            if found.is_empty() {
                                // Clipping can hide a hit or create a new regex end anchor.
                                let missed = if shown.len() == title.len() {
                                    title_marks.is_empty()
                                } else {
                                    find_all(&m, &title, 1).is_empty()
                                };
                                if missed {
                                    continue;
                                }
                            }
                            out.push(hit(r.get(0)?, shown, &body, &found, &title_marks));
                        }
                    }
                }
                let truncated = out.len() > limit;
                out.truncate(limit);
                Ok((out, truncated))
            })
            .await
    }
    /// Every indexed vault path.
    pub async fn paths(&self) -> Result<Vec<String>, CoreError> {
        self.bound_db()
            .await?
            .read(|tx| {
                let mut st = tx.prepare("SELECT path FROM search_docs ORDER BY path")?;
                st.query_map([], |r| r.get(0))?.collect()
            })
            .await
    }
}
