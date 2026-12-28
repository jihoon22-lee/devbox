//! File-name search: each project's `git ls-files -z` (cached 30 s and dropped
//! then, fsmonitor off, time and size bounded) plus the indexed vault paths,
//! ranked by a fuzzy score that favours substrings and word starts.
use crate::model::SearchHit;
use crate::snippet::{MAX_RANGES, find_all};
use grep_regex::RegexMatcher;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[path = "file_git.rs"]
mod git;
pub use git::{GitConfig, Listed, ls_files};

#[derive(Debug, Clone, Default)]
pub(crate) struct Listing {
    pub names: Arc<Vec<String>>,
    pub hints: Arc<Vec<scoring::NameHint>>,
    pub truncated: bool,
    /// A timeout or unreadable directory can leave results incomplete even below the cap.
    pub failed: bool,
}

impl Listing {
    pub(crate) fn paths<'a>(&'a self, root: &'a str) -> impl Iterator<Item = FileName<'a>> {
        self.names
            .iter()
            .enumerate()
            .map(move |(i, path)| FileName {
                root,
                path,
                hint: self.hints.get(i).copied(),
            })
    }

    fn failure() -> Self {
        Self {
            failed: true,
            ..Self::default()
        }
    }
}

/// Like the code walk, which prunes an excluded folder: the name itself and
/// every parent folder are checked (`dist/`, `dist` and `**/dist/**` all exclude
/// `web/dist/a.js`).
fn excluded(name: &str, exclude: &ignore::overrides::Override) -> bool {
    exclude.matched(name, false).is_ignore()
        || name
            .match_indices('/')
            .any(|(i, _)| exclude.matched(&name[..i], true).is_ignore())
}

pub(crate) struct FileNames {
    pub git: GitConfig,
    cache: Arc<Mutex<HashMap<PathBuf, Cached>>>,
    sequence: AtomicU64,
}

struct Cached {
    at: Instant,
    order: u64,
    exclude: Vec<String>,
    private: Vec<PathBuf>,
    listing: Listing,
}

enum Batch {
    Names(Vec<String>),
    Done { truncated: bool },
}

// The producer retains the only sender. Dropping it without Done (e.g. on
// cancellation) must discard all work, even when the queue contains names.
fn prepare_git(
    mut batches: mpsc::Receiver<Batch>,
    capacity: usize,
    root: &Path,
    exclude: &[String],
    private: &[PathBuf],
    cancel: &CancellationToken,
) -> Listing {
    let mut overrides = ignore::overrides::OverrideBuilder::new(root);
    for glob in exclude {
        if overrides.add(&format!("!{glob}")).is_err() {
            return Listing::failure();
        }
    }
    let Ok(overrides) = overrides.build() else {
        return Listing::failure();
    };
    // A private ancestor covers the whole root. Only descendants can
    // match a valid relative Git name, so strip the root once per rule.
    let skip_all = private.iter().any(|p| root.starts_with(p));
    let private: Vec<_> = private
        .iter()
        .filter_map(|p| p.strip_prefix(root).ok())
        .collect();
    let mut names = Vec::with_capacity(capacity);
    let mut hints = Vec::with_capacity(capacity);
    let truncated = loop {
        let batch = match batches.blocking_recv() {
            Some(Batch::Names(batch)) => batch,
            Some(Batch::Done { truncated }) => break truncated,
            None => return Listing::failure(),
        };
        for (i, name) in batch.into_iter().enumerate() {
            if i.is_multiple_of(64) && cancel.is_cancelled() {
                return Listing::failure();
            }
            if !skip_all
                && devbox_documents::has_only_visible_components(&name)
                && (overrides.is_empty() || !excluded(&name, &overrides))
                && !private.iter().any(|p| Path::new(&name).starts_with(p))
            {
                hints.push(scoring::NameHint::new(&name));
                names.push(name);
            }
        }
    };
    // Cached lists may be much smaller than Git's output after filtering.
    names.shrink_to_fit();
    hints.shrink_to_fit();
    Listing {
        names: Arc::new(names),
        hints: Arc::new(hints),
        truncated,
        failed: false,
    }
}

fn walk_listing(
    root: &Path,
    exclude: &[String],
    private: &[PathBuf],
    max: usize,
    cancel: &CancellationToken,
) -> Listing {
    // Git also exits 128 for a corrupt index. The walk can miss large
    // files, so only trust it if no ancestor has a .git file or folder.
    let plain = root.canonicalize().is_ok_and(|path| {
        path.ancestors().all(|dir| {
            dir.join(".git")
                .symlink_metadata()
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        })
    });
    let (names, outcome) = crate::code::list(root, exclude, private, max, cancel);
    let mut hints = Vec::with_capacity(names.len());
    for (i, path) in names.iter().enumerate() {
        if i.is_multiple_of(64) && cancel.is_cancelled() {
            return Listing::failure();
        }
        hints.push(scoring::NameHint::new(path));
    }
    Listing {
        hints: Arc::new(hints),
        names: Arc::new(names),
        truncated: outcome.truncated,
        failed: outcome.incomplete || !plain,
    }
}

async fn read_listing(
    git: &GitConfig,
    root: &Path,
    exclude: &[String],
    private: &[PathBuf],
    cancel: &CancellationToken,
) -> Listing {
    let output = git::read(git, root).await;
    let (path, skips, hidden, stop) = (
        root.to_owned(),
        exclude.to_owned(),
        private.to_owned(),
        cancel.clone(),
    );
    let max = git.max_files;
    let worker = match output {
        Err(git::Failure::TimedOut) => return Listing::failure(),
        Err(git::Failure::NotRepo) => {
            tokio::task::spawn_blocking(move || walk_listing(&path, &skips, &hidden, max, &stop))
        }
        Ok(output) => {
            // One worker preserves Git order while the producer parses the
            // next batch. Do not occupy a blocking thread while Git runs.
            let capacity = output.capacity();
            let (tx, rx) = mpsc::channel(2);
            let worker = tokio::task::spawn_blocking(move || {
                prepare_git(rx, capacity, &path, &skips, &hidden, &stop)
            });
            let send = |names| {
                let tx = &tx;
                async move { tx.send(Batch::Names(names)).await.is_ok() }
            };
            if let Some(truncated) = output.parse(send).await {
                let _ = tx.send(Batch::Done { truncated }).await;
            }
            worker
        }
    };
    worker.await.unwrap_or_else(|_| Listing::failure())
}

impl FileNames {
    pub fn new(git: GitConfig) -> Self {
        Self {
            git,
            cache: Arc::default(),
            sequence: AtomicU64::new(0),
        }
    }
    #[cfg(test)]
    pub async fn list(&self, root: &Path, exclude: &[String], private: &[PathBuf]) -> Listing {
        self.list_cancellable(root, exclude, private, &CancellationToken::new())
            .await
            .expect("active listing")
    }

    /// Cache visible names for `ttl`. Outside a Git work tree use the code
    /// walker. A cancelled search drops its Git process and publishes nothing.
    pub async fn list_cancellable(
        &self,
        root: &Path,
        exclude: &[String],
        private: &[PathBuf],
        cancel: &CancellationToken,
    ) -> Option<Listing> {
        if cancel.is_cancelled() {
            return None;
        }
        if let Some(cached) = self.cache.lock().expect("file name cache").get(root)
            && cached.at.elapsed() < self.git.ttl
            && cached.exclude == exclude
            && cached.private == private
        {
            return Some(cached.listing.clone());
        }
        let order = self.sequence.fetch_add(1, Ordering::Relaxed);
        let started = Instant::now();
        let listing = tokio::select! {
            biased;
            _ = cancel.cancelled() => return None,
            listing = read_listing(&self.git, root, exclude, private, cancel) => listing,
        };
        if cancel.is_cancelled() {
            return None;
        }
        if listing.failed {
            return Some(listing);
        }
        {
            let mut cache = self.cache.lock().expect("file name cache");
            if cancel.is_cancelled() {
                return None;
            }
            // Another window may have finished a newer walk while this one
            // was still reading. Never rewind its names or its exclusions.
            // If the competing entry has already expired, this earlier walk
            // is stale too. An uncontended walk gets its full TTL on arrival.
            if cache.get(root).is_some_and(|new| new.order > order)
                || (self.sequence.load(Ordering::Relaxed) != order.wrapping_add(1)
                    && started.elapsed() >= self.git.ttl)
            {
                return Some(listing);
            }
            cache.insert(
                root.to_path_buf(),
                Cached {
                    at: Instant::now(),
                    order,
                    exclude: exclude.to_owned(),
                    private: private.to_owned(),
                    listing: listing.clone(),
                },
            );
        }
        // A listing older than `ttl` is never served again, so it is dropped then instead of
        // staying in memory until the next search (which may never come).
        let (cache, root, ttl) = (self.cache.clone(), root.to_path_buf(), self.git.ttl);
        tokio::spawn(async move {
            tokio::time::sleep(ttl).await;
            let mut cache = cache.lock().expect("file name cache");
            // A newer listing of the same root has its own timer.
            if cache.get(&root).is_some_and(|cached| cached.order == order) {
                cache.remove(&root);
            }
        });
        Some(listing)
    }
}

#[path = "file_score.rs"]
mod scoring;
pub use scoring::score;

pub(crate) struct FileName<'a> {
    root: &'a str,
    path: &'a str,
    hint: Option<scoring::NameHint>,
}

impl<'a> From<(&'a str, &'a str)> for FileName<'a> {
    fn from((root, path): (&'a str, &'a str)) -> Self {
        Self {
            root,
            path,
            hint: None,
        }
    }
}

#[path = "file_choices.rs"]
mod choices;

// The heap's maximum is the worst retained candidate. Break ties by path and
// root, independent of the order in which projects completed their listings.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct Candidate<'a> {
    score: std::cmp::Reverse<i64>,
    path: &'a str,
    root: &'a str,
}

impl Candidate<'_> {
    fn family_stem(&self) -> &str {
        let name = self.path.rsplit('/').next().unwrap_or(self.path);
        // View.tsx, View.test.tsx and View.module.css are one related family.
        name.split_once('.')
            .filter(|(stem, _)| !stem.is_empty())
            .map_or(name, |(stem, _)| stem)
    }

    fn into_hit(self, ranges: Vec<(u32, u32)>) -> SearchHit {
        SearchHit {
            root: self.root.to_owned(),
            snippet: self.path.to_owned(),
            path: self.path.to_owned(),
            title: None,
            line: None,
            ranges_utf16: ranges,
            title_ranges_utf16: Vec::new(),
            found: None,
            column_utf16: None,
        }
    }
}

const FIRST_CHOICES: usize = 5;
// Less than the basename-prefix bonus. Do not push strong direct hits behind
// weak matches for the sake of diversity.
const NEAR_TIE: i64 = 40;

fn regex_score(matcher: &RegexMatcher, path: &str) -> Option<i64> {
    use grep_matcher::Matcher;
    let mut first = None;
    let _ = matcher.find_iter(path.as_bytes(), |found| {
        if found.start() < found.end() {
            first = Some(found.start());
            return false;
        }
        true
    });
    Some(-(path.len() as i64) - first? as i64)
}

fn regex_ranges(matcher: &RegexMatcher, path: &str) -> Vec<(u32, u32)> {
    let mut previous = 0;
    let mut units = 0;
    let mut at = |boundary| {
        units += path[previous..boundary].encode_utf16().count() as u32;
        previous = boundary;
        units
    };
    find_all(matcher, path, MAX_RANGES)
        .into_iter()
        .map(|span| (at(span.start), at(span.end)))
        .collect()
}

/// Move the choice into place once, preserving the order of other hits. A
/// choice outside the retained window displaces only the last candidate.
fn promote<'a>(top: &mut Vec<Candidate<'a>>, index: usize, choice: Candidate<'a>) {
    if let Some(pos) = top[index..].iter().position(|item| *item == choice) {
        top[index..=index + pos].rotate_right(1);
    } else {
        top.pop();
        top.insert(index, choice);
    }
}

fn spread_choices<'a>(top: &mut Vec<Candidate<'a>>, choices: Vec<Candidate<'a>>) {
    for (index, choice) in choices.into_iter().take(top.len()).enumerate() {
        if top[index].score.0 - choice.score.0 > NEAR_TIE {
            break;
        }
        promote(top, index, choice);
    }
}

/// Return a bounded, deterministic prefix. Only final hits own copies of the
/// names in the project listings; regex and explicit path queries keep strict order.
pub(crate) fn rank<'a>(
    query: &str,
    matcher: Option<&RegexMatcher>,
    candidates: impl IntoIterator<Item = impl Into<FileName<'a>>>,
    case_sensitive: bool,
    limit: usize,
    cancel: &CancellationToken,
) -> (Vec<SearchHit>, bool) {
    if cancel.is_cancelled() {
        return (Vec::new(), false);
    }
    let query = if matcher.is_none() {
        query.trim()
    } else {
        query
    };
    let mut scorer = scoring::FileScorer::new(query, case_sensitive);
    let mut top = std::collections::BinaryHeap::<Candidate>::new();
    let diversify = matcher.is_none() && !query.contains(['/', '\\', '.']);
    let mut alternatives = (diversify && !case_sensitive)
        .then(|| choices::Alternatives::new(query))
        .flatten();
    let keep = if alternatives.is_some() {
        limit.max(choices::WINDOW)
    } else {
        limit
    };
    let mut choices = Vec::<Candidate>::new();
    let mut total = 0usize;
    for (i, entry) in candidates.into_iter().enumerate() {
        if i.is_multiple_of(64) {
            if cancel.is_cancelled() {
                return (Vec::new(), false);
            }
            // No pruning before truncation is certain. Both cutoffs can
            // only rise, so a stale bound merely costs some extra scans.
            if total > limit
                && top.len() == keep
                && choices.len() == FIRST_CHOICES
                && let (Some(heap), Some(choice)) = (top.peek(), choices.last())
            {
                scorer.floor = heap.score.0.min(choice.score.0);
            }
        }
        let FileName { root, path, hint } = entry.into();
        let points = match matcher {
            Some(m) => regex_score(m, path).map(|score| (score, false)),
            None => scorer.points_with(path, hint),
        };
        let Some((score, check_name)) = points else {
            continue;
        };
        total += 1;
        let hit = Candidate {
            score: std::cmp::Reverse(score),
            path,
            root,
        };
        if check_name && let Some(alternatives) = alternatives.as_mut() {
            alternatives.consider(hit);
        }
        if diversify {
            choices::consider_choice(&mut choices, &hit, case_sensitive);
        }
        if top.len() < keep {
            top.push(hit);
        } else if let Some(mut worst) = top.peek_mut()
            && hit < *worst
        {
            *worst = hit;
        }
    }
    if cancel.is_cancelled() {
        return (Vec::new(), false);
    }
    let mut top = top.into_sorted_vec();
    spread_choices(&mut top, choices);
    if let Some(alternatives) = alternatives {
        alternatives.arrange(&mut top);
    }
    let mut hits = Vec::with_capacity(limit.min(top.len()));
    for candidate in top.into_iter().take(limit) {
        if cancel.is_cancelled() {
            return (Vec::new(), false);
        }
        // Only returned names need a vector of UTF-16 highlights.
        let ranges = match matcher {
            Some(m) => regex_ranges(m, candidate.path),
            None => scorer.score(candidate.path).expect("scored candidate").1,
        };
        hits.push(candidate.into_hit(ranges));
    }
    (hits, total > limit)
}

#[cfg(test)]
#[test]
fn interrupted_git_batches_discard_prepared_names_and_hints() {
    let (tx, rx) = mpsc::channel(1);
    assert!(
        tx.try_send(Batch::Names(vec!["src/first.rs".into()]))
            .is_ok()
    );
    drop(tx);
    let listing = prepare_git(
        rx,
        1,
        Path::new("repo"),
        &[],
        &[],
        &CancellationToken::new(),
    );
    assert!(listing.failed && !listing.truncated);
    assert!(listing.names.is_empty() && listing.hints.is_empty());
}
