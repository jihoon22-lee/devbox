//! The parts a Linux file system reports for an open directory. Its device number
//! may be different after WSL restarts. Changes in which parts are available count too.
use crate::{
    FolderCheck, MergedDefinitions, RunDef, RuntimeError, RuntimeService, personal::stored_folder,
};
use devbox_core::Paths;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

pub(crate) type FolderIds = HashMap<String, String>;

fn identity(at: &Path) -> Option<String> {
    use rustix::fs::{AtFlags, Mode, OFlags, StatxFlags, fstatvfs, open, statx};
    let fd = open(
        at,
        OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW,
        Mode::empty(),
    )
    .ok()?;
    let stat = statx(
        &fd,
        "",
        AtFlags::EMPTY_PATH,
        StatxFlags::INO | StatxFlags::BTIME,
    )
    .ok()?;
    let mask = StatxFlags::from_bits_retain(stat.stx_mask);
    if !mask.contains(StatxFlags::INO) {
        return None;
    }
    let mut parts = format!("i{}", stat.stx_ino);
    if mask.contains(StatxFlags::BTIME) {
        parts.push_str(&format!(
            "-b{}.{}",
            stat.stx_btime.tv_sec, stat.stx_btime.tv_nsec
        ));
    }
    // On Linux rustix packs both words of statfs.f_fsid into this number.
    match fstatvfs(&fd) {
        Ok(fs) if fs.f_fsid != 0 => parts.push_str(&format!("-f{}", fs.f_fsid)),
        Ok(_) | Err(rustix::io::Errno::OPNOTSUPP | rustix::io::Errno::NOSYS) => {}
        Err(_) => return None,
    }
    Some(parts)
}

impl FolderCheck {
    /// Keep every potentially blocking operation, including the private roots, under
    /// the same deadline. For the wrapper, inspect "." itself, even after a rename.
    pub(crate) async fn inspect(
        self,
        paths: &Paths,
        at: &Path,
        identify: bool,
    ) -> Result<(String, Option<String>), RuntimeError> {
        let invalid = || RuntimeError::FolderInvalid {
            path: at.display().to_string(),
        };
        let dir = at.to_owned();
        let paths = paths.clone();
        let check = async move {
            #[cfg(test)]
            if self.silent || crate::personal::SILENT_FOLDER.try_with(|()| ()).is_ok() {
                std::future::pending::<()>().await;
            }
            tokio::task::spawn_blocking(move || {
                let resolved = dir.canonicalize().ok()?;
                let text = resolved
                    .to_str()
                    .filter(|s| !s.chars().any(char::is_control))?;
                // Stat of dir/. needs search permission on the final directory itself.
                if !dir.join(".").metadata().ok()?.is_dir() {
                    return None;
                }
                if paths.is_private(&resolved) {
                    return Some(Err(RuntimeError::FolderPrivate {
                        path: dir.display().to_string(),
                    }));
                }
                let id = if identify {
                    Some(identity(&dir)?)
                } else {
                    None
                };
                Some(Ok((text.to_owned(), id)))
            })
            .await
            .ok()
            .flatten()
        };
        tokio::time::timeout(self.wait, check)
            .await
            .ok()
            .flatten()
            .ok_or_else(invalid)?
    }

    pub(crate) async fn unchanged(
        self,
        paths: &Paths,
        id: &str,
        stored: &str,
        expected: Option<&String>,
    ) -> Result<(), RuntimeError> {
        if let Ok((path, actual)) = self
            .inspect(paths, Path::new(stored), expected.is_some())
            .await
            && path == stored
            && expected == actual.as_ref()
        {
            return Ok(());
        }
        Err(changed(id, stored))
    }

    /// Old units and manual tasks have a plain absolute name. A new unattended
    /// attempt also carries the identity bound to the unit at its first launch.
    pub async fn holds(self, paths: &Paths, at: &Path, saved: &str) -> bool {
        let (expected, path) = match saved.split_once(':') {
            Some((key, path)) if !saved.starts_with('/') => (Some(key), path),
            _ => (None, saved),
        };
        path.starts_with('/')
            && matches!(self.inspect(paths, at, expected.is_some()).await,
            Ok((resolved,actual)) if resolved==path && actual.as_deref()==expected)
    }
}

pub(crate) fn changed(id: &str, path: &str) -> RuntimeError {
    RuntimeError::FolderChanged {
        id: id.into(),
        path: path.into(),
    }
}

impl RuntimeService {
    /// Read each distinct folder just once, and in parallel. A missing answer
    /// invalidates only schedules that use that folder.
    pub(crate) async fn folder_ids<'a>(&self, defs: impl Iterator<Item = &'a RunDef>) -> FolderIds {
        let mut found = FolderIds::new();
        let Some(exec) = &self.execution else {
            return found;
        };
        let folders: HashSet<_> = defs.map(stored_folder).filter(|p| !p.is_empty()).collect();
        let mut reads = tokio::task::JoinSet::new();
        for path in folders {
            let (path, paths, check) = (path.to_owned(), exec.paths.clone(), self.folders);
            reads.spawn(async move {
                let (resolved, id) = check.inspect(&paths, Path::new(&path), true).await.ok()?;
                (path == resolved).then_some((path, id?))
            });
        }
        while let Some(answer) = reads.join_next().await {
            if let Ok(Some((path, id))) = answer {
                found.insert(path, id);
            }
        }
        found
    }

    pub(crate) async fn scheduled_folders(&self, merged: &MergedDefinitions) -> FolderIds {
        let mut needed = HashSet::new();
        for definition in &merged.defs {
            if let RunDef::Schedule(s) = &definition.def {
                needed.extend(merged.order_for(&s.task));
            }
        }
        self.folder_ids(
            merged
                .defs
                .iter()
                .map(|d| &d.def)
                .filter(|d| needed.contains(d.id())),
        )
        .await
    }
}
