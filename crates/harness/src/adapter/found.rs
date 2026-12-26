//! The files a trust search has found. A name that cannot be followed for another process
//! ([`Seen::Unsure`]) is found under its own name and not looked into.

use super::checkout::{Seen, present, seen};
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct Found(BTreeSet<PathBuf>);

impl Found {
    /// Whether to look below `path`.
    pub(super) fn enter(&mut self, path: &Path) -> io::Result<bool> {
        match seen(path)? {
            Seen::Absent => Ok(false),
            Seen::There => Ok(true),
            Seen::Unsure => {
                self.0.insert(path.to_owned());
                Ok(false)
            }
        }
    }

    /// A settings file. A folder of that name is not one.
    pub(super) fn file(&mut self, path: PathBuf) -> io::Result<()> {
        if self.enter(&path)? && !present(fs::metadata(&path))?.is_some_and(|meta| meta.is_dir()) {
            self.0.insert(path);
        }
        Ok(())
    }

    /// Everything directly in `folder`, whatever it is.
    pub(super) fn entries(&mut self, folder: &Path) -> io::Result<()> {
        if !self.enter(folder)? {
            return Ok(());
        }
        if let Some(entries) = present(fs::read_dir(folder))? {
            for entry in entries {
                self.0.insert(entry?.path());
            }
        }
        Ok(())
    }

    /// In path order.
    pub(super) fn into_files(self) -> Vec<PathBuf> {
        self.0.into_iter().collect()
    }
}
