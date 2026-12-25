//! The contents, under exactly the names used in the folder trust question.

use super::store::SeenFile;
use crate::chat::trust::name;
use devbox_git::checked_out::checked_out;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

const NAMES: usize = 200;
const FILE: usize = 1024 * 1024;
const FILES: usize = 2_000;
const TOTAL: usize = 16 * FILE;

fn bytes(path: &Path, left: usize) -> Option<Vec<u8>> {
    let limit = left.min(FILE);
    let file = fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut data = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut data).ok()?;
    (data.len() <= limit).then_some(data)
}

fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

#[repr(u8)]
enum Kind {
    File = b'f',
    Link = b'l',
}

#[derive(Default)]
struct Directory {
    size: usize,
    entries: BTreeMap<PathBuf, (Kind, String)>,
}

impl Directory {
    fn add(&mut self, path: &Path, kind: Kind, data: &[u8]) -> Option<()> {
        if data.len() > FILE || self.entries.len() >= FILES || data.len() > TOTAL - self.size {
            return None;
        }
        self.size += data.len();
        self.entries.insert(path.to_owned(), (kind, digest(data)));
        Some(())
    }

    fn finish(self) -> String {
        let mut hash = Sha256::new();
        for (path, (kind, contents)) in self.entries {
            hash.update([kind as u8]);
            hash.update(path.as_os_str().as_bytes());
            hash.update([0]);
            hash.update(contents);
        }
        format!("{:x}", hash.finalize())
    }
}

fn of_name(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if meta.is_file() {
        return Some(digest(&bytes(path, FILE)?));
    }
    if !meta.is_dir() {
        return None;
    }
    let mut directory = Directory::default();
    let mut pending = vec![fs::read_dir(path).ok()?];
    while let Some(entries) = pending.last_mut() {
        let Some(entry) = entries.next() else {
            pending.pop();
            continue;
        };
        let entry = entry.ok()?;
        let kind = entry.file_type().ok()?;
        let full = entry.path();
        let relative = full.strip_prefix(path).ok()?;
        if kind.is_dir() {
            pending.push(fs::read_dir(full).ok()?);
        } else if kind.is_symlink() {
            directory.add(
                relative,
                Kind::Link,
                fs::read_link(full.as_path()).ok()?.as_os_str().as_bytes(),
            )?;
        } else if kind.is_file() {
            directory.add(relative, Kind::File, &bytes(&full, TOTAL - directory.size)?)?;
        } else {
            return None;
        }
    }
    Some(directory.finish())
}

pub(crate) fn of_folder(files: &[(String, PathBuf)]) -> Option<Vec<SeenFile>> {
    if files.len() > NAMES {
        return None;
    }
    let mut seen = Vec::with_capacity(files.len());
    for (name, path) in files {
        seen.push(SeenFile {
            name: name.clone(),
            branch: false,
            hash: of_name(path)?,
        });
    }
    seen.sort_by(|a, b| a.name.cmp(&b.name));
    Some(seen)
}

/// Use for the final check of a linked worktree. The main checkout and the worktree
/// can contribute the same trust name. Only the latter can supply a branch copy.
pub(crate) fn of_worktree(work: &Path, project: &Path, shown: &[PathBuf]) -> Option<Vec<SeenFile>> {
    if shown.len() > NAMES {
        return None;
    }
    shown
        .iter()
        .map(|path| {
            let branch = path.starts_with(work);
            // A branch entry is relative to its own checkout, even inside the project.
            let root = if branch { work } else { project };
            Some(SeenFile {
                name: name(path, root, root)?,
                branch,
                hash: of_name(path)?,
            })
        })
        .collect()
}

pub(crate) async fn at_branch(
    project: &Path,
    base: &str,
    files: &[(String, PathBuf)],
) -> Option<Vec<SeenFile>> {
    let owned = files.to_owned();
    let mut seen = tokio::task::spawn_blocking(move || of_folder(&owned))
        .await
        .ok()??;
    let commit = devbox_git::run::resolve(project, base).await.ok()?;
    // An absolute name is outside the project. It can only have a folder copy.
    for (name, _) in files
        .iter()
        .filter(|(name, _)| !Path::new(name).is_absolute())
    {
        let contents = checked_out(project, &commit, name, FILES, TOTAL, FILE)
            .await
            .ok()?;
        let hash = match contents.as_slice() {
            [] => continue,
            [file] if file.path == *name => digest(&file.bytes),
            _ => {
                let mut directory = Directory::default();
                for file in contents {
                    let relative = Path::new(&file.path).strip_prefix(name).ok()?;
                    directory.add(relative, Kind::File, &file.bytes)?;
                }
                directory.finish()
            }
        };
        seen.push(SeenFile {
            name: name.clone(),
            branch: true,
            hash,
        });
    }
    seen.sort_by(|a, b| a.name.cmp(&b.name));
    Some(seen)
}

/// An uncommitted file may be absent. A file the branch brings must be present as confirmed.
pub(crate) fn still(seen: &[SeenFile], found: &[SeenFile]) -> Result<(), String> {
    for file in found {
        if !seen.contains(file) {
            return Err(file.name.clone());
        }
    }
    for file in seen {
        if file.branch && !found.contains(file) {
            return Err(file.name.clone());
        }
    }
    Ok(())
}
