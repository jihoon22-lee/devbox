//! Read-only evidence for a check. The caller only receives opaque identities and the
//! commit object ID. No diagnostics, names or file contents cross the boundary.

use super::{MAX_NAME_BYTES, UntrustedFolder, command::View, relative};
use crate::hunks::digest;
use rustix::fs::{self, AtFlags, CWD, FileType, Mode, OFlags, ResolveFlags};
use rustix::io::Errno;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{File, Metadata},
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Component, Path},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Semaphore, SemaphorePermit};

#[cfg(test)]
#[path = "verification/tests.rs"]
mod tests;

const MAX_CHANGED: usize = 256;
const MAX_TRACKED: usize = 32 * 1024;
const MAX_PATH_BYTES: usize = 256 * 1024;
const MAX_FILE: u64 = crate::run::MAX_OUTPUT as u64;
const MAX_TOTAL: u64 = 32 * 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeSnapshot {
    pub worktree: String,
    pub head: String,
    pub index: String,
    pub changes: String,
}

// If a filesystem stops responding, the worker can outlive the caller's timeout.
// Keep its permit until the last blocking call actually returns, including on cancellation.
static READER: Semaphore = Semaphore::const_new(1);

struct Lease {
    slot: Arc<SemaphorePermit<'static>>,
    until: Instant,
}

fn in_time(until: Instant) -> Option<()> {
    (Instant::now() < until).then_some(())
}

impl Lease {
    fn new(permit: SemaphorePermit<'static>, until: Instant) -> Self {
        Self {
            slot: Arc::new(permit),
            until,
        }
    }

    async fn blocking<T: Send + 'static>(
        &self,
        read: impl FnOnce(Instant) -> Option<T> + Send + 'static,
    ) -> Option<T> {
        let until = self.until;
        in_time(until)?;
        let permit = self.slot.clone();
        tokio::task::spawn_blocking(move || {
            let _held = permit;
            in_time(until)?;
            let value = read(until)?;
            in_time(until)?;
            Some(value)
        })
        .await
        .ok()?
    }
}

/// A missing observation is never evidence of a clean worktree. Unmodified index entries
/// also carry a physical file stamp in the changes digest: normalization can hide different
/// executable bytes. A touch or replacement can therefore require a new verification.
pub async fn capture(cwd: &Path) -> Option<WorktreeSnapshot> {
    capture_between(cwd, || {}).await
}

/// Identify the actual enclosing worktree when a check ran under a project subfolder.
pub async fn root_identity(cwd: &Path) -> Option<String> {
    let until = Instant::now() + DEADLINE;
    tokio::time::timeout(DEADLINE, async {
        let lease = Lease::new(READER.acquire().await.ok()?, until);
        let path = cwd.to_owned();
        lease
            .blocking(move |until| Some(Root::open(&path, until)?.identity))
            .await
    })
    .await
    .ok()?
}

async fn capture_between(cwd: &Path, between: impl FnOnce()) -> Option<WorktreeSnapshot> {
    let until = Instant::now() + DEADLINE;
    tokio::time::timeout(DEADLINE, async {
        let lease = Lease::new(READER.acquire().await.ok()?, until);
        let path = cwd.to_owned();
        let root = lease
            .blocking(move |until| Root::open(&path, until))
            .await?;
        let before = Listing::read(&lease, &root.dir).await?;
        let dir = root.dir.try_clone().ok()?;
        let files = before.paths.clone();
        let clean = before.clean;
        let (changes, observed) = lease
            .blocking(move |until| hash_files(&dir, &files, clean, until))
            .await?;
        between();
        // Status alone cannot distinguish two edits of the same dirty file. Verify that
        // each name still denotes the file version that supplied its bytes, or is
        // still absent for a deletion (even when Git ignores a replacement).
        if Listing::read(&lease, &root.dir).await? != before {
            return None;
        }
        let path = cwd.to_owned();
        lease
            .blocking(move |until| {
                for (name, stamp) in observed {
                    in_time(until)?;
                    if stamp_at(&root.dir, &name)? != stamp {
                        return None;
                    }
                }
                root.still_at(&path, until).then_some(WorktreeSnapshot {
                    worktree: root.identity,
                    head: before.head,
                    index: before.index,
                    changes,
                })
            })
            .await
    })
    .await
    .ok()?
}

struct Root {
    dir: File,
    identity: String,
    // Hold the starting directory too so a replaced directory cannot reuse its inode.
    cwd: File,
}

fn no_links() -> ResolveFlags {
    ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_MAGICLINKS
}

fn directory(path: &Path) -> Option<File> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    Some(
        fs::openat2(CWD, path, flags, Mode::empty(), no_links())
            .ok()?
            .into(),
    )
}

fn id(file: &File) -> Option<(u64, u64)> {
    let meta = file.metadata().ok()?;
    Some((meta.dev(), meta.ino()))
}

impl Root {
    fn open(cwd: &Path, until: Instant) -> Option<Self> {
        // Match Git discovery up to the filesystem boundary, including linked worktrees.
        // A start inside the Git directory itself is not a checkout.
        if !cwd.is_absolute()
            || cwd.to_str().is_none()
            || cwd
                .components()
                .any(|part| matches!(part, Component::ParentDir) || part.as_os_str() == ".git")
        {
            return None;
        }
        let held = directory(cwd)?;
        let (device, _) = id(&held)?;
        for path in cwd.ancestors() {
            in_time(until)?;
            let dir = directory(path)?;
            let (dev, ino) = id(&dir)?;
            if dev != device {
                return None;
            }
            let git = match fs::statat(&dir, ".git", AtFlags::SYMLINK_NOFOLLOW) {
                Ok(meta) => meta,
                Err(Errno::NOENT) => continue,
                Err(_) => return None,
            };
            if !matches!(
                FileType::from_raw_mode(git.st_mode),
                FileType::Directory | FileType::RegularFile
            ) {
                return None;
            }
            let mut key = Sha256::new();
            key.update(dev.to_le_bytes());
            key.update(ino.to_le_bytes());
            key.update(path.as_os_str().as_encoded_bytes());
            let identity = format!("{:x}", key.finalize());
            return Some(Self {
                dir,
                identity,
                cwd: held,
            });
        }
        None
    }

    fn still_at(&self, cwd: &Path, until: Instant) -> bool {
        Self::open(cwd, until).is_some_and(|now| {
            now.identity == self.identity
                && id(&self.cwd).is_some_and(|old| Some(old) == id(&now.cwd))
        })
    }
}

/// The logical index excludes Git's stat cache,
/// which can be rewritten without any corresponding change in the tested code.
#[derive(PartialEq, Eq)]
struct Listing {
    head: String,
    index: String,
    clean: [u8; 32],
    paths: Vec<(String, String)>,
}

impl Listing {
    async fn read(lease: &Lease, dir: &File) -> Option<Self> {
        let folder = UntrustedFolder::open(dir.try_clone().ok()?).await.ok()??;
        if !folder.prefix.is_empty() {
            return None;
        }
        let (code, bytes, err) = folder
            .view
            .run(&["ls-files", "--stage", "-v", "-z"], None)
            .await
            .ok()?;
        if code != 0 || !err.is_empty() || !bytes.is_empty() && !bytes.ends_with(&[0]) {
            return None;
        }
        let status = status(&folder.view).await?;
        let head = folder.base;
        let dir = dir.try_clone().ok()?;
        lease
            .blocking(move |until| {
                let paths = changed(&head, &status, until)?;
                let clean = tracked(&dir, &bytes, &paths, until)?;
                let index = digest(&bytes);
                Some(Self {
                    head,
                    index,
                    clean,
                    paths,
                })
            })
            .await
    }
}

fn plain(path: &str) -> bool {
    relative(path)
        && path.len() < MAX_NAME_BYTES
        && !path
            .split('/')
            .any(|part| part.eq_ignore_ascii_case(".git"))
}

/// Only inspect metadata for clean entries. Both attrs and the index's stat cache can
/// conceal byte changes from Git. These paths are opened with O_PATH, never read.
fn tracked(
    dir: &File,
    bytes: &[u8],
    paths: &[(String, String)],
    until: Instant,
) -> Option<[u8; 32]> {
    let mut dirty: HashMap<_, _> = paths
        .iter()
        .map(|(path, xy)| (path.as_str(), xy.as_str()))
        .collect();
    // A staged removal plus an untracked replacement is not an absent file.
    if dirty.len() != paths.len() {
        return None;
    }
    let mut hash = Sha256::new();
    for (at, row) in std::str::from_utf8(bytes)
        .ok()?
        .split_terminator('\0')
        .enumerate()
    {
        in_time(until)?;
        if at >= MAX_TRACKED {
            return None;
        }
        // Reject hidden changes (skip-worktree / assume-unchanged), conflicts and gitlinks.
        let (metadata, path) = row.split_once('\t')?;
        let mut fields = metadata.split(' ');
        if fields.next()? != "H"
            || !matches!(fields.next()?, "100644" | "100755")
            || !oid(fields.next()?)
            || fields.next()? != "0"
            || fields.next().is_some()
            || !plain(path)
        {
            return None;
        }
        match dirty.remove(path) {
            Some("D." | "?") => return None,
            Some(_) => continue,
            None => {}
        }
        let Entry::Regular(stamp) = stamp_at(dir, path)? else {
            return None;
        };
        field(&mut hash, path.as_bytes());
        hash.update(stamp.mode.to_le_bytes());
        for number in [stamp.dev, stamp.inode, stamp.size] {
            hash.update(number.to_le_bytes());
        }
        for time in [stamp.modified, stamp.changed] {
            hash.update(time.0.to_le_bytes());
            hash.update(time.1.to_le_bytes());
        }
    }
    // An unstaged deletion still has to be present in the index.
    if dirty.values().any(|&xy| !matches!(xy, "D." | "?")) {
        return None;
    }
    Some(hash.finalize().into())
}

fn oid(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

// Porcelain v2 gives modes for HEAD, index and working tree respectively.
// A staged removal deletes the HEAD file. An unstaged one deletes the index
// file, which may itself be a staged edit or addition.
fn valid_modes(xy: &str, head: &str, index: &str, work: &str) -> bool {
    let regular = |mode: &str| matches!(mode, "100644" | "100755");
    match xy {
        "D." => regular(head) && index == "000000" && work == "000000",
        ".D" => regular(head) && index == head && work == "000000",
        "MD" => regular(head) && regular(index) && work == "000000",
        "AD" => head == "000000" && regular(index) && work == "000000",
        _ => !xy.contains('D') && regular(work),
    }
}

/// The ordinary change preview coalesces index edits, intent-to-add and replacements.
/// Here the exact XY pair matters. Keep the same restricted Git environment and reject
/// partial output (including warnings about unreadable directories).
async fn status(view: &View) -> Option<Vec<u8>> {
    let args = [
        "-c",
        "core.untrackedCache=false",
        "-c",
        "core.trustctime=true",
        "-c",
        "core.checkStat=default",
        "-c",
        "core.fileMode=true",
        "status",
        "--porcelain=v2",
        "--branch",
        "--no-ahead-behind",
        "-z",
        "--untracked-files=all",
        "--no-renames",
        "--ignore-submodules=all",
        "--",
        ".",
    ];
    let (code, bytes, err) = view.run(&args, None).await.ok()?;
    if code != 0 || !err.is_empty() || !bytes.ends_with(&[0]) {
        return None;
    }
    Some(bytes)
}

fn changed(expected_head: &str, bytes: &[u8], until: Instant) -> Option<Vec<(String, String)>> {
    let mut seen_head = false;
    let mut paths = Vec::new();
    let mut left = MAX_PATH_BYTES;
    for row in std::str::from_utf8(bytes).ok()?.split_terminator('\0') {
        in_time(until)?;
        if let Some(head) = row.strip_prefix("# branch.oid ") {
            if !oid(head) || head != expected_head {
                return None;
            }
            seen_head = true;
            continue;
        }
        if row.starts_with("# ") {
            continue;
        }
        let (status, path) = if let Some(path) = row.strip_prefix("? ") {
            ("?", path)
        } else {
            let mut fields = row.strip_prefix("1 ")?.splitn(8, ' ');
            let xy = fields.next()?;
            if xy.len() != 2 || fields.next()? != "N..." {
                return None;
            }
            if !valid_modes(xy, fields.next()?, fields.next()?, fields.next()?)
                || !oid(fields.next()?)
                || !oid(fields.next()?)
            {
                return None;
            }
            (xy, fields.next()?)
        };
        if paths.len() >= MAX_CHANGED || !plain(path) {
            return None;
        }
        left = left.checked_sub(path.len())?;
        paths.push((path.to_owned(), status.to_owned()));
    }
    paths.sort_unstable();
    seen_head.then_some(paths)
}

#[derive(PartialEq, Eq)]
struct Stamp {
    dev: u64,
    inode: u64,
    mode: u32,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl Stamp {
    fn of(meta: Metadata) -> Option<Self> {
        if !meta.is_file() || meta.nlink() != 1 {
            return None;
        }
        Some(Self {
            dev: meta.dev(),
            inode: meta.ino(),
            mode: meta.mode(),
            size: meta.len(),
            modified: (meta.mtime(), meta.mtime_nsec()),
            changed: (meta.ctime(), meta.ctime_nsec()),
        })
    }
}

fn stamp_of(file: &File) -> Option<Stamp> {
    Stamp::of(file.metadata().ok()?)
}

#[derive(PartialEq, Eq)]
enum Entry {
    Regular(Stamp),
    Missing,
}

fn stamp_at(dir: &File, path: &str) -> Option<Entry> {
    match file_at(dir, path, OFlags::PATH) {
        Ok(file) => stamp_of(&file).map(Entry::Regular),
        Err(Errno::NOENT) => Some(Entry::Missing),
        Err(_) => None,
    }
}

fn file_at(dir: &File, path: &str, access: OFlags) -> Result<File, Errno> {
    let flags = access | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let resolve = no_links() | ResolveFlags::BENEATH | ResolveFlags::NO_XDEV;
    Ok(fs::openat2(dir, path, flags, Mode::empty(), resolve)?.into())
}

fn field(hash: &mut Sha256, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
}

type Observed = Vec<(String, Entry)>;

fn hash_files(
    dir: &File,
    paths: &[(String, String)],
    clean: [u8; 32],
    until: Instant,
) -> Option<(String, Observed)> {
    let mut budget = MAX_TOTAL;
    let mut hash = Sha256::new();
    hash.update(clean);
    let mut observed = Vec::new();
    let mut bytes = Vec::new();
    let mut buf = [0u8; 32 * 1024];
    for (path, status) in paths {
        in_time(until)?;
        let entry = stamp_at(dir, path)?;
        field(&mut hash, path.as_bytes());
        field(&mut hash, status.as_bytes());
        if status.contains('D') {
            if entry != Entry::Missing {
                return None;
            }
            observed.push((path.clone(), entry));
            continue;
        }
        let Entry::Regular(stamp) = entry else {
            return None;
        };
        if stamp.size > MAX_FILE {
            return None;
        }
        budget = budget.checked_sub(stamp.size)?;
        let file = file_at(dir, path, OFlags::RDONLY | OFlags::NONBLOCK).ok()?;
        if stamp_of(&file)? != stamp {
            return None;
        }
        bytes.clear();
        let mut limited = (&file).take(stamp.size + 1);
        loop {
            in_time(until)?;
            let n = limited.read(&mut buf).ok()?;
            if n == 0 {
                break;
            }
            bytes.extend_from_slice(&buf[..n]);
        }
        if bytes.len() as u64 != stamp.size || stamp_of(&file)? != stamp {
            return None;
        }
        hash.update(stamp.mode.to_le_bytes());
        field(&mut hash, &bytes);
        observed.push((path.clone(), Entry::Regular(stamp)));
    }
    Some((format!("{:x}", hash.finalize()), observed))
}
