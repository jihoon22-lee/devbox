//! An executable selected for a delegated tool, including any env prefix.
//! Replacing a program or changing its resolution matters. Its bytes are never read.
use serde::{Deserialize, Serialize};
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

pub const CHANGED_TOOL: &str = "맡긴 도구가 확인한 때와 다릅니다. 시작하지 않았습니다.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Launcher {
    path: PathBuf,
    real: PathBuf,
    device: u64,
    inode: u64,
    // A setup command can add a program earlier on PATH.
    before: Vec<PathBuf>,
}

fn executable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|meta| meta.is_file())
        && rustix::fs::access(path, rustix::fs::Access::EXEC_OK).is_ok()
}

impl Launcher {
    pub fn at(path: &Path) -> Option<Self> {
        if !path.is_absolute() || !executable(path) {
            return None;
        }
        let real = fs::canonicalize(path).ok()?;
        let meta = fs::metadata(&real).ok()?;
        Some(Self {
            path: path.into(),
            real,
            device: meta.dev(),
            inode: meta.ino(),
            before: Vec::new(),
        })
    }

    pub fn search(program: &str, path: &std::ffi::OsStr) -> Option<Self> {
        let mut before = Vec::new();
        for dir in std::env::split_paths(path) {
            if !dir.is_absolute() {
                return None;
            }
            let file = dir.join(program);
            if executable(&file) {
                let mut launcher = Self::at(&file)?;
                launcher.before = before;
                return Some(launcher);
            }
            before.push(file);
        }
        None
    }

    pub fn unchanged(&self) -> bool {
        !self.before.iter().any(|file| executable(file))
            && Self::at(&self.path).is_some_and(|now| {
                now.real == self.real && now.device == self.device && now.inode == self.inode
            })
    }
}
