use super::{Change, ChangeStatus, Issue, MAX_SOURCE, Result, digest, patch};
use rustix::fs::{self, CWD, Mode, OFlags, ResolveFlags};
use std::{
    collections::BTreeMap, fs::File, io::Read, os::unix::fs::MetadataExt, path::Path, time::Instant,
};

const NO_LINKS: ResolveFlags = ResolveFlags::NO_SYMLINKS.union(ResolveFlags::NO_MAGICLINKS);
const FILE_BYTES: u64 = 4 << 20;
const TOTAL_BYTES: u64 = 16 << 20;

pub(super) fn directory(path: &Path) -> Result<File> {
    if !path.is_absolute() || path.components().any(|p| p.as_os_str() == "..") {
        return Err(Issue::Unsupported);
    }
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    fs::openat2(CWD, path, flags, Mode::empty(), NO_LINKS)
        .map(File::from)
        .map_err(|_| Issue::Unavailable)
}

fn open(dir: &File, path: &str, access: OFlags) -> Result<File> {
    let flags = access | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let resolve = NO_LINKS | ResolveFlags::BENEATH | ResolveFlags::NO_XDEV;
    fs::openat2(dir, path, flags, Mode::empty(), resolve)
        .map(File::from)
        .map_err(|_| Issue::Unavailable)
}

#[derive(PartialEq)]
struct Stamp {
    device: u64,
    inode: u64,
    size: u64,
    changed: (i64, i64),
    modified: (i64, i64),
}

fn stamp(file: &File) -> Result<Stamp> {
    let meta = file.metadata().map_err(|_| Issue::Unavailable)?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(Issue::Unsupported);
    }
    Ok(Stamp {
        device: meta.dev(),
        inode: meta.ino(),
        size: meta.len(),
        changed: (meta.ctime(), meta.ctime_nsec()),
        modified: (meta.mtime(), meta.mtime_nsec()),
    })
}

fn bytes(dir: &File, path: &str, left: &mut u64, until: Instant) -> Result<Vec<u8>> {
    let start = stamp(&open(dir, path, OFlags::PATH)?)?;
    if start.size > FILE_BYTES {
        return Err(Issue::TooLarge);
    }
    *left = left.checked_sub(start.size).ok_or(Issue::TooLarge)?;
    let file = open(dir, path, OFlags::RDONLY | OFlags::NONBLOCK)?;
    if stamp(&file)? != start {
        return Err(Issue::Changed);
    }
    let mut data = Vec::with_capacity(start.size as usize);
    let mut limited = (&file).take(start.size + 1);
    let mut buffer = [0; 32 * 1024];
    loop {
        if Instant::now() >= until {
            return Err(Issue::Unavailable);
        }
        let count = limited.read(&mut buffer).map_err(|_| Issue::Unavailable)?;
        if count == 0 {
            break;
        }
        data.extend_from_slice(&buffer[..count]);
    }
    if data.len() as u64 != start.size
        || stamp(&file)? != start
        || stamp(&open(dir, path, OFlags::PATH)?)? != start
    {
        return Err(Issue::Changed);
    }
    Ok(data)
}

pub(super) fn text(bytes: Vec<u8>) -> Result<String> {
    if bytes.len() > MAX_SOURCE {
        return Err(Issue::TooLarge);
    }
    if bytes.contains(&0) {
        return Err(Issue::Binary);
    }
    String::from_utf8(bytes).map_err(|_| Issue::Unsupported)
}

type Versions = (BTreeMap<String, Change>, Option<String>);

pub(super) fn versions(
    dir: &File,
    mut files: BTreeMap<String, Change>,
    wanted: Option<&str>,
    until: Instant,
) -> Result<Versions> {
    let mut current = None;
    let mut left = TOTAL_BYTES;
    for (path, change) in &mut files {
        change.revision = None;
        if change.status == ChangeStatus::Deleted {
            continue;
        }
        let data = match bytes(dir, path, &mut left, until) {
            Ok(data) => data,
            // A staged addition deleted on disk has an XY record but no current file
            // or net patch. Its marked, non-readable row must not hide other files.
            Err(Issue::Unavailable) if change.issue == Some(Issue::Unsupported) => continue,
            Err(Issue::Unsupported) => {
                change.issue = Some(Issue::Unsupported);
                change.edits.clear();
                continue;
            }
            Err(error) => return Err(error),
        };
        change.revision = Some(digest(&data));
        if change.issue.is_none() {
            if data.contains(&0) {
                change.issue = Some(Issue::Binary);
                change.edits.clear();
            } else if let Ok(content) = std::str::from_utf8(&data) {
                if change.untracked {
                    change.edits = patch::addition(content);
                }
            } else {
                change.issue = Some(Issue::Unsupported);
                change.edits.clear();
            }
        }
        if wanted == Some(path.as_str()) {
            current = Some(text(data)?);
        }
    }
    Ok((files, current))
}
