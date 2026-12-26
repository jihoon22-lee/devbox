//! Proofs left by a stopped publication, before and after the receipt changes.
use super::*;
use std::fs;
use std::os::unix::fs::MetadataExt;

fn stage_name(name: &str, suffix: &str) -> bool {
    name.strip_prefix(".devbox-backup-")
        .and_then(|s| s.strip_suffix(suffix))
        .and_then(|s| s.split_once('-'))
        .is_some_and(|(pid, sequence)| {
            pid.parse::<u32>().is_ok() && sequence.parse::<u64>().is_ok()
        })
}

pub(super) fn staging_path(dir: &Path) -> Result<PathBuf, CoreError> {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    // A process id can recur. A name alone never authorizes cleanup.
    loop {
        let path = dir.join(format!(
            ".devbox-backup-{}-{}.tmp",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let absent = |p: &Path| match p.symlink_metadata() {
            Ok(_) => Ok(false),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
            Err(e) => Err(crate::io_err("check backup stage")(e)),
        };
        if absent(&path)? && absent(&path.with_extension("receipt"))? {
            return Ok(path);
        }
    }
}

fn identity(path: &Path) -> Option<(u64, u64)> {
    path.symlink_metadata()
        .ok()
        .filter(|m| m.is_file())
        .map(|m| (m.dev(), m.ino()))
}

/// A stop right after the link leaves `name` without its receipt. The staged receipt
/// and the staged copy that is the very same file prove Devbox made it; a file of that
/// name alone proves nothing. Removes all three: the copy may predate work done since,
/// so it is taken again, and the backup before stays until that one is published.
pub(super) fn discard_publication(dir: &Path, name: &str) -> Result<(), CoreError> {
    let Some(target) = identity(&dir.join(name)) else {
        return Ok(());
    };
    for entry in std::fs::read_dir(dir).map_err(crate::io_err("read backups dir"))? {
        let staged = entry.map_err(crate::io_err("read backups dir"))?.path();
        let ours = staged
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| stage_name(n, ".receipt"));
        let temporary = staged.with_extension("tmp");
        if !ours || identity(&temporary) != Some(target) || identity(&staged).is_none() {
            continue;
        }
        let names_target = std::fs::read(&staged)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Receipt>(&bytes).ok())
            .is_some_and(|receipt| receipt.name == name);
        if names_target {
            // The copy goes first: the pair without it is only two leftover files.
            std::fs::remove_file(dir.join(name))
                .map_err(crate::io_err("remove unreceipted backup"))?;
            sync_directory(dir)?;
            let _ = std::fs::remove_file(staged);
            let _ = std::fs::remove_file(temporary);
            return sync_directory(dir);
        }
    }
    Ok(())
}

// The hard link is also the pending-cleanup flag. Once removed, even reusing
// the previous backup's name and inode cannot re-arm this receipt.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Cleanup {
    stage: String,
    previous: Option<Previous>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Previous {
    name: String,
    file: (u64, u64),
    changed: (i64, i64),
}

impl Previous {
    fn read(dir: &Path, name: &str) -> Result<Option<Self>, CoreError> {
        let meta = match dir.join(name).symlink_metadata() {
            Ok(meta) if meta.is_file() => meta,
            Ok(_) => return Ok(None),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(crate::io_err("check previous backup")(e)),
        };
        Ok(Some(Self {
            name: name.to_owned(),
            file: (meta.dev(), meta.ino()),
            changed: (meta.ctime(), meta.ctime_nsec()),
        }))
    }
}

impl Cleanup {
    pub(super) fn new(
        dir: &Path,
        temp: &Path,
        previous: Option<&Receipt>,
        source: Source,
    ) -> Result<Self, CoreError> {
        let stage = temp
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| invalid("invalid backup stage"))?;
        let previous = match previous {
            Some(old) if old.source.is_some_and(|s| s.id == source.id) => {
                Previous::read(dir, &old.name)?
            }
            _ => None,
        };
        Ok(Self {
            stage: stage.to_owned(),
            previous,
        })
    }

    pub(super) fn finish(&self, dir: &Path, name: &str) -> Result<(), CoreError> {
        let temporary = dir.join(&self.stage);
        if !stage_name(&self.stage, ".tmp") {
            return Ok(());
        }
        let Some(staged) = identity(&temporary) else {
            return Ok(());
        };
        if identity(&dir.join(name)) != Some(staged) {
            return Ok(());
        }
        if let Some(old) = &self.previous
            && old.name != name
            && valid_backup(&old.name)
            && let Some(current) = Previous::read(dir, &old.name)?
            && current.file == old.file
            && current.changed == old.changed
        {
            fs::remove_file(dir.join(&old.name))
                .map_err(crate::io_err("remove previous owned backup"))?;
            #[cfg(test)]
            backup_stop_tests::at(Stop::Retain);
            sync_directory(dir)?;
        }
        fs::remove_file(temporary).map_err(crate::io_err("remove backup stage"))?;
        sync_directory(dir)
    }
}
