//! The contents, under exactly the names used in the folder trust question.

use crate::adapter::{self, Family, FolderSettings, Place};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fmt, fs,
    io::{self, Read},
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// The only thing that says that a folder is still the same one. The number of a removed folder is
/// given to the next one, and the number of its device may change with a restart.
#[derive(Debug, PartialEq, Eq)]
pub struct FolderId {
    pub inode: u64,
    pub created: Option<SystemTime>,
}

impl FolderId {
    pub fn of(folder: &Path) -> io::Result<Self> {
        let meta = fs::metadata(folder)?;
        Ok(Self {
            inode: meta.ino(),
            created: meta.created().ok(),
        })
    }
}

impl fmt::Display for FolderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.inode)?;
        let created = self
            .created
            .and_then(|at| at.duration_since(UNIX_EPOCH).ok());
        match created {
            Some(at) => write!(f, "-{}.{:09}", at.as_secs(), at.subsec_nanos()),
            None => Ok(()),
        }
    }
}

/// `file` as seen from the folder it is in, so that a work folder's file has the name of the
/// project's. A folder within the owner keeps its own name in front: what one task was allowed
/// does not count for the next one.
pub fn name(file: &Path, work: &Path, owner: &Path) -> Option<String> {
    let from = if work.starts_with(owner) { owner } else { work };
    let inside = file.strip_prefix(from).or(file.strip_prefix(owner));
    file.to_str()?;
    inside.unwrap_or(file).to_str().map(str::to_owned)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeenFile {
    pub name: String,
    pub branch: bool,
    pub hash: String,
}

const NAMES: usize = 200;
pub const FILE: usize = 1024 * 1024;
pub const FILES: usize = 2_000;
pub const TOTAL: usize = 16 * FILE;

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

pub fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

#[repr(u8)]
pub enum Kind {
    File = b'f',
    Link = b'l',
}

#[derive(Default)]
pub struct Directory {
    size: usize,
    entries: BTreeMap<PathBuf, (Kind, String)>,
}

impl Directory {
    pub fn add(&mut self, path: &Path, kind: Kind, data: &[u8]) -> Option<()> {
        if data.len() > FILE || self.entries.len() >= FILES || data.len() > TOTAL - self.size {
            return None;
        }
        self.size += data.len();
        self.entries.insert(path.to_owned(), (kind, digest(data)));
        Some(())
    }

    pub fn finish(self) -> String {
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

pub fn of_folder(files: &[(String, PathBuf)]) -> Option<Vec<SeenFile>> {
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

/// Distinguish a file in a linked checkout from its namesake in the project.
pub fn of_worktree(
    work: &Path,
    project: &Path,
    shown: &[PathBuf],
) -> Result<Vec<SeenFile>, String> {
    if shown.len() > NAMES {
        return Err("설정 파일".into());
    }
    shown
        .iter()
        .map(|path| {
            let branch = work != project && path.starts_with(work);
            let root = if branch { work } else { project };
            let name = name(path, root, root).ok_or_else(|| "설정 파일".to_owned())?;
            let hash = of_name(path).ok_or_else(|| name.clone())?;
            Ok(SeenFile { name, branch, hash })
        })
        .collect()
}

/// An uncommitted file may be absent. A file the branch brings must be present as confirmed.
pub fn still(seen: &[SeenFile], found: &[SeenFile]) -> Result<(), String> {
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

/// The daemon checks these values before creating the start file. A host that runs
/// setup checks them again before starting the tool, including newly visible files.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FolderCheck {
    pub family: Family,
    pub command: String,
    pub home: PathBuf,
    pub owner: PathBuf,
    pub folder_id: String,
    pub work: PathBuf,
    pub work_id: String,
    pub settings: FolderSettings,
    pub shown: Vec<PathBuf>,
    pub expected: Vec<SeenFile>,
    pub programs: Vec<crate::launcher::Launcher>,
}

pub const CHANGED_FOLDER: &str = "맡긴 폴더가 확인한 때와 다릅니다. 시작하지 않았습니다.";
pub const CHANGED_WORK: &str =
    "작업 폴더가 바뀌어 시작하지 않았습니다. 원래 폴더를 복원하거나 새 작업을 시작하세요.";

pub fn changed_settings(file: &str) -> String {
    let file = crate::model::text::visible(file);
    format!("맡긴 폴더의 도구 설정이 확인한 때와 다릅니다: {file}. 시작하지 않았습니다.")
}

pub fn same_folder(folder: &Path, id: &str) -> bool {
    fs::canonicalize(folder).ok().as_deref() == Some(folder)
        && FolderId::of(folder).is_ok_and(|current| current.to_string() == id)
}

impl FolderCheck {
    pub fn unreadable(&self) -> String {
        changed_settings(self.expected.first().map_or("설정 파일", |file| &file.name))
    }

    pub fn verify(&self, work: &Path) -> Result<(), String> {
        if work != self.work || !same_folder(work, &self.work_id) {
            return Err(CHANGED_WORK.into());
        }
        if !same_folder(&self.owner, &self.folder_id) {
            return Err(CHANGED_FOLDER.into());
        }
        self.verify_settings(work)?;
        // Setup may have redirected the launcher or an env prefix.
        if self.programs.is_empty()
            || !self
                .programs
                .iter()
                .all(crate::launcher::Launcher::unchanged)
        {
            return Err(crate::launcher::CHANGED_TOOL.into());
        }
        Ok(())
    }

    fn verify_settings(&self, work: &Path) -> Result<(), String> {
        let looked = adapter::tool(self.family)
            .trust_files(&Place {
                folder: work,
                home: &self.home,
                command: &self.command,
                var: &|key| std::env::var_os(key),
            })
            .map_err(|_| self.unreadable())?;
        if self.settings == FolderSettings::Without {
            return if looked.without {
                Ok(())
            } else {
                Err(self.unreadable())
            };
        }
        if self.settings == FolderSettings::NotAsked && looked.asks && looked.files.is_empty() {
            return Err(self.unreadable());
        }
        let relative = |path: &Path| {
            let root = if path.starts_with(work) {
                work
            } else {
                &self.owner
            };
            name(path, root, root).unwrap_or_else(|| "설정 파일".into())
        };
        let changed = |path: &Path| changed_settings(&relative(path));
        if looked.files.len() > NAMES {
            return Err(changed(&looked.files[0]));
        }
        if let Some(new) = looked.files.iter().find(|path| !self.shown.contains(path)) {
            return Err(changed(new));
        }
        if let Some(gone) = self.shown.iter().find(|path| !looked.files.contains(path)) {
            return Err(changed(gone));
        }
        let found = of_worktree(work, &self.owner, &looked.files)
            .map_err(|file| changed_settings(&file))?;
        still(&self.expected, &found).map_err(|name| changed_settings(&name))?;
        if work == self.owner
            && let Some(gone) = self.expected.iter().find(|file| !found.contains(file))
        {
            return Err(changed_settings(&gone.name));
        }
        Ok(())
    }
}
