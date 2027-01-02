//! Bounded task reviews. The two reads use the restricted Git view and independently
//! re-discover the worktree, index, effective base and current file versions.
use super::{UntrustedFolder, command::View, relative};
use crate::{ChangeStatus, GitError, hunks::digest, run::PATCH_DIFF, verification::root_identity};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::File,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Semaphore, SemaphorePermit};

#[path = "compare/listing.rs"]
mod listing;
#[path = "compare/patch.rs"]
mod patch;
#[path = "compare/physical.rs"]
mod physical;
#[cfg(test)]
#[path = "compare/tests.rs"]
mod tests;
pub use patch::{Edit, hunks};

const MAX_FILES: usize = 128;
const MAX_EDITS: usize = 256;
const MAX_NAMES: usize = 16 * 1024;
const MAX_PATCH: usize = 3 * 1024 * 1024;
/// Byte cap for each side of a semantic source read.
pub const MAX_SOURCE: usize = 512 * 1024;
const DEADLINE: Duration = Duration::from_secs(8);
static READERS: Semaphore = Semaphore::const_new(2);

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Issue {
    Unavailable,
    Changed,
    TooLarge,
    Unsupported,
    Binary,
    MissingBase,
}

type Result<T> = std::result::Result<T, Issue>;

impl From<GitError> for Issue {
    fn from(error: GitError) -> Self {
        match error {
            GitError::LimitExceeded => Self::TooLarge,
            GitError::InvalidEncoding => Self::Unsupported,
            _ => Self::Unavailable,
        }
    }
}

#[derive(Clone, Copy)]
pub enum Basis<'a> {
    Live(&'a str),
    /// The exact pair witnessed when the review was frozen.
    Closed {
        base: &'a str,
        head: &'a str,
    },
}

pub struct Snapshot {
    pub repository: String,
    pub worktree: Option<String>,
    pub base: String,
    pub head: String,
    pub expect: String,
    pub prefix: String,
    pub dirty: Option<bool>,
    pub files: BTreeMap<String, Change>,
    pub selected: Option<Contents>,
}

pub struct Change {
    pub status: ChangeStatus,
    pub old_path: Option<String>,
    pub revision: Option<String>,
    pub staged: bool,
    pub unstaged: bool,
    pub untracked: bool,
    pub conflicted: bool,
    pub issue: Option<Issue>,
    pub edits: Vec<Edit>,
    before: Option<String>,
}

impl Change {
    fn new(status: ChangeStatus) -> Self {
        Self {
            status,
            old_path: None,
            revision: None,
            staged: false,
            unstaged: false,
            untracked: false,
            conflicted: false,
            issue: None,
            edits: vec![],
            before: None,
        }
    }
}

/// Only requested by a daemon-internal service after resolving a task's owner. Never wire data.
pub struct Contents {
    pub root: PathBuf,
    pub before: Option<String>,
    pub current: Option<String>,
}

fn oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn plain(path: &str) -> bool {
    relative(path)
        && path.len() < super::MAX_NAME_BYTES
        && !path.contains(['\\', ':', '"'])
        && !path.chars().any(char::is_control)
        && !path
            .split('/')
            .any(|part| part.eq_ignore_ascii_case(".git"))
}

struct Reader {
    until: Instant,
    limit: Arc<SemaphorePermit<'static>>,
}

impl Reader {
    async fn blocking<T: Send + 'static>(
        &self,
        read: impl FnOnce(Instant) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let permit = self.limit.clone();
        let until = self.until;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            if Instant::now() >= until {
                return Err(Issue::Unavailable);
            }
            read(until)
        })
        .await
        .map_err(|_| Issue::Unavailable)?
    }
}

/// Warnings (for example inaccessible untracked folders) make an empty list ambiguous.
async fn complete(view: &View, args: &[&str]) -> Result<Vec<u8>> {
    let (code, bytes, err) = view.run(args, None).await?;
    if code != 0 || !err.is_empty() {
        return Err(Issue::Unavailable);
    }
    Ok(bytes)
}

async fn one(view: &View, args: &[&str]) -> Result<String> {
    let bytes = complete(view, args).await?;
    let value = std::str::from_utf8(&bytes).map_err(|_| Issue::Unsupported)?;
    let line = value.strip_suffix('\n').ok_or(Issue::Unavailable)?;
    if line.is_empty() || line.contains(['\r', '\n', '\0']) {
        return Err(Issue::Unsupported);
    }
    Ok(line.to_owned())
}

struct Checkout {
    dir: File,
    view: View,
    head: String,
    prefix: String,
    root: PathBuf,
    repository: String,
}

async fn open(dir: &File) -> Result<UntrustedFolder> {
    let copy = dir.try_clone().map_err(|_| Issue::Unavailable)?;
    UntrustedFolder::open(copy)
        .await
        .map_err(|_| Issue::Unavailable)?
        .ok_or(Issue::Unavailable)
}

async fn checkout(reader: &Reader, cwd: &Path) -> Result<Checkout> {
    let path = cwd.to_owned();
    let mut dir = reader.blocking(move |_| physical::directory(&path)).await?;
    let mut folder = open(&dir).await?;
    let prefix = String::from_utf8(folder.prefix.clone()).map_err(|_| Issue::Unsupported)?;
    let mut root = cwd.to_owned();
    if !prefix.is_empty() {
        let rel = prefix
            .strip_suffix('/')
            .filter(|s| plain(s))
            .ok_or(Issue::Unsupported)?;
        for _ in rel.split('/') {
            if !root.pop() {
                return Err(Issue::Unsupported);
            }
        }
        if root.join(rel) != cwd {
            return Err(Issue::Changed);
        }
        let path = root.clone();
        dir = reader.blocking(move |_| physical::directory(&path)).await?;
        folder = open(&dir).await?;
        if !folder.prefix.is_empty() {
            return Err(Issue::Changed);
        }
    }
    let view = folder.view;
    let common = one(
        &view,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .await?;
    let repository = reader
        .blocking(move |_| {
            let path = std::fs::canonicalize(common).map_err(|_| Issue::Unavailable)?;
            let meta = physical::directory(&path)?
                .metadata()
                .map_err(|_| Issue::Unavailable)?;
            let mut key = Sha256::new();
            key.update(meta.dev().to_le_bytes());
            key.update(meta.ino().to_le_bytes());
            key.update(path.as_os_str().as_encoded_bytes());
            Ok(format!("{:x}", key.finalize()))
        })
        .await?;
    Ok(Checkout {
        dir,
        view,
        head: folder.base,
        prefix,
        root,
        repository,
    })
}

async fn revisions(tree: &Checkout, basis: Basis<'_>) -> Result<(String, String, String)> {
    let (tip, head) = match basis {
        Basis::Live(branch) => {
            if branch.is_empty() || branch.starts_with('-') || branch.contains('\0') {
                return Err(Issue::MissingBase);
            }
            let tip = one(
                &tree.view,
                &[
                    "--no-replace-objects",
                    "rev-parse",
                    "--verify",
                    "--end-of-options",
                    &format!("{branch}^{{commit}}"),
                ],
            )
            .await
            .map_err(|_| Issue::MissingBase)?;
            (tip, tree.head.clone())
        }
        Basis::Closed { base, head } => (base.into(), head.into()),
    };
    if !oid(&tip) || !oid(&head) {
        return Err(Issue::MissingBase);
    }
    let base = one(
        &tree.view,
        &["--no-replace-objects", "merge-base", "--all", &tip, &head],
    )
    .await
    .map_err(|_| Issue::MissingBase)?;
    if !oid(&base) {
        return Err(Issue::MissingBase);
    }
    Ok((tip, head, base))
}

async fn index_and_status(view: &View) -> Result<(String, Vec<u8>)> {
    let index = complete(view, &["ls-files", "--stage", "-v", "-z"]).await?;
    listing::index(&index)?;
    let flags = [
        "-c",
        "core.untrackedCache=false",
        "-c",
        "core.trustctime=true",
        "-c",
        "core.fileMode=true",
        "status",
        "--porcelain=v2",
        "--no-renames",
        "-z",
        "--untracked-files=all",
        "--ignore-submodules=dirty",
        "--",
        ".",
    ];
    Ok((digest(&index), complete(view, &flags).await?))
}

async fn read(
    reader: &Reader,
    cwd: &Path,
    basis: Basis<'_>,
    selected: Option<&str>,
) -> Result<Snapshot> {
    let live = matches!(basis, Basis::Live(_));
    let tree = checkout(reader, cwd).await?;
    let worktree = if live {
        Some(root_identity(cwd).await.ok_or(Issue::Unavailable)?)
    } else {
        None
    };
    let (tip, head, base) = revisions(&tree, basis).await?;
    let (index, status) = if live {
        index_and_status(&tree.view).await?
    } else {
        (String::new(), vec![])
    };
    let exclusions = listing::exclusions(&status)?;
    let mut args = vec!["--no-replace-objects"];
    if !exclusions.is_empty() {
        args.push("--no-literal-pathspecs");
    }
    args.extend(PATCH_DIFF);
    args.extend([
        "--patch-with-raw",
        "-z",
        "--no-abbrev",
        "--find-renames",
        "-l256",
        "--no-color",
        "--no-relative",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        "--ignore-submodules=dirty",
        "--submodule=short",
        "--unified=0",
        "--inter-hunk-context=0",
        &base,
    ]);
    if !live {
        args.push(&head);
    }
    args.push("--");
    args.extend(exclusions.iter().map(String::as_str));
    let bytes = tree.view.bytes(&args, MAX_PATCH).await?;
    let mut key = Sha256::new();
    for part in [
        tree.repository.as_str(),
        worktree.as_deref().unwrap_or(""),
        &tree.prefix,
        &tip,
        &head,
        &base,
        &index,
        &digest(&status),
        &digest(&bytes),
    ] {
        key.update(part.as_bytes());
        key.update([0]);
    }
    let mut files = listing::parse(&bytes)?;
    listing::statuses(&mut files, &status)?;
    let names = files
        .iter()
        .map(|(path, c)| path.len() + c.old_path.as_ref().map_or(0, String::len))
        .sum::<usize>();
    if files.len() > MAX_FILES || names > MAX_NAMES {
        return Err(Issue::TooLarge);
    }
    let mut contents = None;
    if live {
        if let Some(path) = selected {
            let file = files.get(path).ok_or(Issue::Unavailable)?;
            let old = file.old_path.as_deref().unwrap_or(path);
            if file.issue.is_some()
                || !path.starts_with(&tree.prefix)
                || !old.starts_with(&tree.prefix)
            {
                return Err(Issue::Unsupported);
            }
        }
        let wanted = selected.map(str::to_owned);
        let dir = tree.dir;
        let (observed, current) = reader
            .blocking(move |until| physical::versions(&dir, files, wanted.as_deref(), until))
            .await?;
        files = observed;
        if let Some(path) = selected {
            let file = files.get(path).ok_or(Issue::Unavailable)?;
            if file.issue.is_some() {
                return Err(Issue::Unsupported);
            }
            let before = if let Some(blob) = &file.before {
                let data = tree
                    .view
                    .bytes(
                        &["--no-replace-objects", "cat-file", "blob", blob],
                        MAX_SOURCE,
                    )
                    .await?;
                Some(physical::text(data)?)
            } else if file.status == ChangeStatus::Added {
                None
            } else {
                return Err(Issue::Unavailable);
            };
            if current.is_none() && file.status != ChangeStatus::Deleted {
                return Err(Issue::Changed);
            }
            contents = Some(Contents {
                root: tree.root,
                before,
                current,
            });
        }
    }
    for (path, c) in &files {
        key.update(path.as_bytes());
        key.update([0]);
        key.update(c.revision.as_deref().unwrap_or("").as_bytes());
        key.update([0]);
    }
    if files.values().map(|c| c.edits.len()).sum::<usize>() > MAX_EDITS {
        return Err(Issue::TooLarge);
    }
    Ok(Snapshot {
        repository: tree.repository,
        worktree,
        base,
        head,
        expect: format!("{:x}", key.finalize()),
        prefix: tree.prefix,
        dirty: live.then_some(!status.is_empty()),
        files,
        selected: contents,
    })
}

pub async fn inspect(cwd: &Path, basis: Basis<'_>, selected: Option<&str>) -> Result<Snapshot> {
    inspect_between(cwd, basis, selected, || {}).await
}

async fn inspect_between(
    cwd: &Path,
    basis: Basis<'_>,
    selected: Option<&str>,
    between: impl FnOnce(),
) -> Result<Snapshot> {
    if selected.is_some_and(|path| !plain(path) || matches!(basis, Basis::Closed { .. })) {
        return Err(Issue::Unsupported);
    }
    let until = Instant::now() + DEADLINE;
    tokio::time::timeout(DEADLINE, async {
        let limit = Arc::new(READERS.acquire().await.map_err(|_| Issue::Unavailable)?);
        let reader = Reader { until, limit };
        let first = read(&reader, cwd, basis, selected).await?;
        between();
        let after = read(&reader, cwd, basis, None)
            .await
            .map_err(|_| Issue::Changed)?;
        if first.expect != after.expect {
            return Err(Issue::Changed);
        }
        Ok(first)
    })
    .await
    .map_err(|_| Issue::Unavailable)?
}
