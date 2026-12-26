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

pub(super) fn staging_path(dir: &Path) -> PathBuf {
    // Only the leased daemon publishes. Skip stages left by earlier attempts.
    let pid = std::process::id();
    let mut n = 0;
    loop {
        let path = dir.join(format!(".devbox-backup-{pid}-{n}.tmp"));
        n += 1;
        if path.symlink_metadata().is_err()
            && path.with_extension("receipt").symlink_metadata().is_err()
        {
            return path;
        }
    }
}

type Identity = (u64, u64, i64, i64);

// Linking and unlinking the stage change ctime. The completed file's inode,
// length and modification time survive both publication steps.
pub(super) type Published = (u64, u64, u64, i64, i64);

fn published(m: &fs::Metadata) -> Published {
    (m.dev(), m.ino(), m.len(), m.mtime(), m.mtime_nsec())
}

pub(super) fn sync_snapshot(path: &Path) -> Result<Published, CoreError> {
    fs::File::open(path)
        .and_then(|file| {
            file.sync_all()?;
            file.metadata()
        })
        .map(|m| published(&m))
        .map_err(crate::io_err("sync backup"))
}

fn identity(path: &Path) -> Option<Identity> {
    path.symlink_metadata()
        .ok()
        .filter(|m| m.is_file())
        .map(|m| current(&m))
}

fn current(m: &fs::Metadata) -> Identity {
    (m.dev(), m.ino(), m.ctime(), m.ctime_nsec())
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
        let Some(file) = staged.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let temporary = staged.with_extension("tmp");
        if !stage_name(file, ".receipt")
            || identity(&temporary) != Some(target)
            || identity(&staged).is_none()
        {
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
    previous: Option<(String, Identity)>,
}

impl Cleanup {
    pub(super) fn new(dir: &Path, temp: &Path, previous: Option<&Receipt>, source: Source) -> Self {
        let stage = temp
            .file_name()
            .expect("generated stage name")
            .to_string_lossy()
            .into_owned();
        let previous = previous
            .filter(|old| old.source.is_some_and(|s| s.id == source.id))
            .and_then(|old| {
                let m = dir.join(&old.name).symlink_metadata().ok()?;
                if !m.is_file() || old.published? != published(&m) {
                    return None;
                }
                Some((old.name.clone(), current(&m)))
            });
        Self { stage, previous }
    }

    pub(super) fn finish(&self, dir: &Path, name: &str) -> Result<(), CoreError> {
        let temporary = dir.join(&self.stage);
        if !stage_name(&self.stage, ".tmp")
            || identity(&temporary).is_none_or(|id| identity(&dir.join(name)) != Some(id))
        {
            return Ok(());
        }
        if let Some((old, expected)) = &self.previous
            && old != name
            && valid_backup(old)
            && identity(&dir.join(old)) == Some(*expected)
        {
            fs::remove_file(dir.join(old))
                .map_err(crate::io_err("remove previous owned backup"))?;
            #[cfg(test)]
            backup_stop_tests::at(Stop::Retain);
            sync_directory(dir)?;
        }
        fs::remove_file(temporary).map_err(crate::io_err("remove backup stage"))?;
        sync_directory(dir)
    }
}
