//! File-name search: each project's `git ls-files -z` (cached 30 s and dropped
//! then, fsmonitor off, time and size bounded) plus the indexed vault paths,
//! ranked by a fuzzy score that favours substrings and word starts.
use crate::model::SearchHit;
use crate::snippet::{MAX_RANGES, find_all};
use grep_regex::RegexMatcher;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;

#[derive(Debug, Clone)]
pub struct GitConfig {
    /// `git` (tests point it at a script).
    pub program: PathBuf,
    pub timeout: Duration,
    /// Names kept per project; more set `truncated`.
    pub max_files: usize,
    /// `ls-files` stdout bytes read at most.
    pub max_output: usize,
    pub ttl: Duration,
}
impl Default for GitConfig {
    fn default() -> Self {
        Self {
            program: "git".into(),
            timeout: Duration::from_secs(3),
            max_files: 100_000,
            max_output: 16 << 20,
            ttl: Duration::from_secs(30),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Listed {
    /// Paths as `ls-files` printed them, and whether a cap cut them.
    Files(Vec<String>, bool),
    /// Not a Git work tree (or `ls-files` failed).
    NotRepo,
    TimedOut,
}

/// Kills the command's own process group (helpers that inherited its pipes too).
struct Group(Option<rustix::process::Pid>);
impl Drop for Group {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
        }
    }
}

/// Runs `git ls-files -z` in `root`. Repository configuration cannot run a
/// command here: `core.fsmonitor` is forced off (it is a hook path otherwise),
/// no optional index lock is taken, and the caller's `GIT_*` location variables
/// are removed. Output and time are bounded; the process group is killed on exit.
pub async fn ls_files(git: &GitConfig, root: &Path) -> Listed {
    let mut command = tokio::process::Command::new(&git.program);
    command
        .arg("--literal-pathspecs")
        .arg("-C")
        .arg(root)
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.quotepath=false",
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .kill_on_drop(true);
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_NAMESPACE",
        "GIT_CEILING_DIRECTORIES",
        "GIT_DISCOVERY_ACROSS_FILESYSTEM",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
    ] {
        command.env_remove(key);
    }
    let Ok(mut child) = command.spawn() else {
        return Listed::NotRepo;
    };
    let _group = Group(
        child
            .id()
            .and_then(|id| rustix::process::Pid::from_raw(id as i32)),
    );
    let Some(stdout) = child.stdout.take() else {
        return Listed::NotRepo;
    };
    let mut out = Vec::new();
    let run = async {
        stdout
            .take(git.max_output as u64 + 1)
            .read_to_end(&mut out)
            .await?;
        if out.len() > git.max_output {
            return Ok(None);
        }
        child.wait().await.map(Some)
    };
    let status = match tokio::time::timeout(git.timeout, run).await {
        Err(_) => return Listed::TimedOut,
        Ok(Err(_)) => return Listed::NotRepo,
        Ok(Ok(status)) => status,
    };
    let mut truncated = status.is_none();
    if status.is_some_and(|s| !s.success()) {
        return Listed::NotRepo;
    }
    if truncated {
        // Drop the name cut by the byte cap.
        let keep = out[..git.max_output]
            .iter()
            .rposition(|b| *b == 0)
            .map_or(0, |i| i + 1);
        out.truncate(keep);
    }
    let mut names = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for name in out.split(|b| *b == 0).filter(|n| !n.is_empty()) {
        let Ok(name) = std::str::from_utf8(name) else {
            continue;
        };
        if !seen.insert(name) {
            continue;
        }
        if names.len() == git.max_files {
            truncated = true;
            break;
        }
        names.push(name.to_owned());
    }
    Listed::Files(names, truncated)
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Listing {
    pub names: Arc<Vec<String>>,
    pub truncated: bool,
}

/// Names a search may show: no hidden or internal component, not excluded, not private.
fn visible(
    root: &Path,
    name: &str,
    exclude: &ignore::overrides::Override,
    private: &[PathBuf],
) -> bool {
    name.split('/').all(|c| !c.starts_with('.'))
        && !devbox_documents::is_internal(name)
        && !excluded(name, exclude)
        && !private.iter().any(|p| root.join(name).starts_with(p))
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
    cache: Arc<Mutex<HashMap<PathBuf, (Instant, Listing)>>>,
}
impl FileNames {
    pub fn new(git: GitConfig) -> Self {
        Self {
            git,
            cache: Arc::default(),
        }
    }
    /// Visible, non-excluded names below `root` (cached for `ttl`). Outside a Git
    /// work tree the folder is walked like a code search; a timeout lists nothing.
    pub async fn list(&self, root: &Path, exclude: &[String], private: &[PathBuf]) -> Listing {
        if let Some((at, listing)) = self.cache.lock().expect("file name cache").get(root)
            && at.elapsed() < self.git.ttl
        {
            return listing.clone();
        }
        let listing = match ls_files(&self.git, root).await {
            Listed::Files(names, truncated) => {
                let mut overrides = ignore::overrides::OverrideBuilder::new(root);
                for glob in exclude {
                    let _ = overrides.add(&format!("!{glob}"));
                }
                let overrides = overrides
                    .build()
                    .unwrap_or_else(|_| ignore::overrides::Override::empty());
                let names = names
                    .into_iter()
                    .filter(|n| visible(root, n, &overrides, private))
                    .collect();
                Listing {
                    names: Arc::new(names),
                    truncated,
                }
            }
            Listed::NotRepo => {
                let (root, exclude, private) =
                    (root.to_path_buf(), exclude.to_vec(), private.to_vec());
                let max = self.git.max_files;
                let walked = tokio::task::spawn_blocking(move || {
                    crate::code::list(&root, &exclude, &private, max)
                })
                .await;
                let (names, truncated) = walked.unwrap_or_default();
                Listing {
                    names: Arc::new(names),
                    truncated,
                }
            }
            Listed::TimedOut => {
                return Listing {
                    names: Arc::default(),
                    truncated: true,
                };
            }
        };
        let at = Instant::now();
        self.cache
            .lock()
            .expect("file name cache")
            .insert(root.to_path_buf(), (at, listing.clone()));
        // A listing older than `ttl` is never served again, so it is dropped then instead of
        // staying in memory until the next search (which may never come).
        let (cache, root, ttl) = (self.cache.clone(), root.to_path_buf(), self.git.ttl);
        tokio::spawn(async move {
            tokio::time::sleep(ttl).await;
            let mut cache = cache.lock().expect("file name cache");
            // A newer listing of the same root has its own timer.
            if cache.get(&root).is_some_and(|(newer, _)| *newer == at) {
                cache.remove(&root);
            }
        });
        listing
    }
}

#[path = "file_score.rs"]
mod scoring;
pub use scoring::score;

// The heap's maximum is the worst retained candidate. Break ties by path and
// root, independent of the order in which projects completed their listings.
#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
struct Candidate<'a> {
    score: std::cmp::Reverse<i64>,
    path: &'a str,
    root: &'a str,
    ranges: Vec<(u32, u32)>,
}

impl Candidate<'_> {
    fn stem(&self) -> &str {
        let name = self.path.rsplit('/').next().unwrap_or(self.path);
        // View.tsx, View.test.tsx and View.module.css are one related family.
        name.split_once('.')
            .filter(|(stem, _)| !stem.is_empty())
            .map_or(name, |(stem, _)| stem)
    }

    fn into_hit(self) -> SearchHit {
        SearchHit {
            root: self.root.to_owned(),
            snippet: self.path.to_owned(),
            path: self.path.to_owned(),
            title: None,
            line: None,
            ranges_utf16: self.ranges,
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

fn consider_choice<'a>(choices: &mut Vec<Candidate<'a>>, hit: &Candidate<'a>, sensitive: bool) {
    if choices.len() == FIRST_CHOICES && choices.last().is_some_and(|worst| worst <= hit) {
        return;
    }
    let stem = hit.stem();
    let same = choices.iter().position(|item| {
        if sensitive {
            item.stem() == stem
        } else {
            item.stem().eq_ignore_ascii_case(stem)
        }
    });
    if let Some(i) = same {
        if &choices[i] <= hit {
            return;
        }
        choices.remove(i);
    }
    choices.push(hit.clone());
    choices.sort_unstable();
    choices.truncate(FIRST_CHOICES);
}

fn spread_choices<'a>(top: &mut Vec<Candidate<'a>>, choices: Vec<Candidate<'a>>) {
    for (index, choice) in choices.into_iter().take(top.len()).enumerate() {
        if top[index].score.0 - choice.score.0 > NEAR_TIE {
            break;
        }
        if let Some(pos) = top[index..].iter().position(|hit| hit == &choice) {
            top[index..=index + pos].rotate_right(1);
        } else {
            top.pop();
            top.insert(index, choice);
        }
    }
}

/// Return a bounded, deterministic prefix. Only final hits own copies of the
/// names in the project listings; regex and explicit path queries keep strict order.
pub(crate) fn rank<'a>(
    query: &str,
    matcher: Option<&RegexMatcher>,
    candidates: impl IntoIterator<Item = (&'a str, &'a str)>,
    case_sensitive: bool,
    limit: usize,
    cancel: &tokio_util::sync::CancellationToken,
) -> (Vec<SearchHit>, bool) {
    let mut scorer = scoring::FileScorer::new(query, case_sensitive);
    let mut top = std::collections::BinaryHeap::new();
    let diversify = matcher.is_none() && !query.contains(['/', '\\', '.']);
    let mut choices = Vec::new();
    let mut total = 0usize;
    for (i, (root, path)) in candidates.into_iter().enumerate() {
        if i % 256 == 0 && cancel.is_cancelled() {
            return (Vec::new(), false);
        }
        let (score, ranges) = match matcher {
            Some(m) => {
                let found = find_all(m, path, MAX_RANGES);
                let Some(first) = found.first() else { continue };
                let unit = |b: usize| path[..b].encode_utf16().count() as u32;
                let ranges = found.iter().map(|r| (unit(r.start), unit(r.end))).collect();
                (-(path.len() as i64) - first.start as i64, ranges)
            }
            None => {
                let Some(hit) = scorer.score(path) else {
                    continue;
                };
                hit
            }
        };
        total += 1;
        let hit = Candidate {
            score: std::cmp::Reverse(score),
            path,
            root,
            ranges,
        };
        if diversify {
            consider_choice(&mut choices, &hit, case_sensitive);
        }
        if top.len() < limit {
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
    (
        top.into_iter().map(Candidate::into_hit).collect(),
        total > limit,
    )
}
