//! Small durable intent/attempt/commit receipts; no response body is stored here.
use crate::response_append::Selection;
use crate::{AppendResponseNote, ResponseNoteAppended};
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const MAX_RECEIPT: u64 = 16 * 1024;
pub(crate) const MAX_COMMITTED_RECEIPTS: usize = 256;
pub(crate) const RECEIPT_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
const ORPHAN_TMP_TTL: Duration = Duration::from_secs(3600);
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub(crate) enum Phase {
    Pending,
    Attempted,
    Committed { result: ResponseNoteAppended },
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Receipt {
    pub version: u32,
    pub request: AppendResponseNote,
    pub target: Selection,
    pub digest: String,
    pub phase: Phase,
}
fn file(dir: &Path, op: &str) -> PathBuf {
    dir.join(format!("{op}.json"))
}
pub(crate) fn read(dir: &Path, op: &str) -> io::Result<Option<Receipt>> {
    let f = match std::fs::OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(file(dir, op))
    {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if !f.metadata()?.is_file() {
        return Err(io::Error::other("append receipt is not a regular file"));
    }
    let mut bytes = Vec::new();
    f.take(MAX_RECEIPT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_RECEIPT {
        return Err(io::Error::other("append receipt too large"));
    }
    let record: Receipt = serde_json::from_slice(&bytes)?;
    if record.version != 1 || record.request.operation_id != op {
        return Err(io::Error::other("append receipt invalid"));
    }
    Ok(Some(record))
}
pub(crate) fn write(dir: &Path, receipt: &Receipt) -> io::Result<()> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    if std::fs::symlink_metadata(dir)?.file_type().is_symlink() {
        return Err(io::Error::other("append receipt directory invalid"));
    }
    let bytes = serde_json::to_vec(receipt)?;
    if bytes.len() as u64 > MAX_RECEIPT {
        return Err(io::Error::other("append receipt too large"));
    }
    let tmp = dir.join(format!(".{}", uuid::Uuid::new_v4().simple()));
    let result = (|| {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, file(dir, &receipt.request.operation_id))?;
        std::fs::File::open(dir)?.sync_all()
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    if result.is_ok() && matches!(receipt.phase, Phase::Committed { .. }) {
        let _ = prune(dir, MAX_COMMITTED_RECEIPTS, RECEIPT_TTL);
    }
    result
}

/// Removes stale orphan temp files and old/excess `Committed` receipts while
/// preserving `Pending`/`Attempted` receipts needed for replay safety.
pub(crate) fn prune(dir: &Path, max_keep: usize, max_age: Duration) -> usize {
    let Ok(dir_meta) = std::fs::symlink_metadata(dir) else {
        return 0;
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let now = SystemTime::now();
    let mut removed = 0;
    let mut committed: Vec<(SystemTime, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_file() {
            continue;
        }
        let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let age = now.duration_since(modified).unwrap_or_default();
        if name_str.starts_with('.') {
            if age >= ORPHAN_TMP_TTL && std::fs::remove_file(&path).is_ok() {
                removed += 1;
            }
            continue;
        }
        let Some(op) = name_str
            .strip_suffix(".json")
            .filter(|op| crate::rename_journal::valid_op_id(op))
        else {
            continue;
        };
        let Ok(Some(receipt)) = read(dir, op) else {
            continue;
        };
        if !matches!(receipt.phase, Phase::Committed { .. }) {
            continue;
        }
        if age >= max_age {
            if std::fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        } else {
            committed.push((modified, path));
        }
    }
    if committed.len() > max_keep {
        committed.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let drop_count = committed.len() - max_keep;
        for (_, path) in committed.into_iter().take(drop_count) {
            if std::fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppendResponseNote, ResponseNoteAppended};
    use devbox_documents::DiskRev;

    fn sample(op: &str, phase: Phase) -> Receipt {
        Receipt {
            version: 1,
            request: AppendResponseNote {
                operation_id: op.into(),
                history_id: "00000000000000000000000000000001".into(),
                selection: "00000000000000000000000000000002".into(),
            },
            target: Selection::test_dummy("a.md"),
            digest: "deadbeef".into(),
            phase,
        }
    }

    fn committed_phase(op: &str) -> Phase {
        Phase::Committed {
            result: ResponseNoteAppended {
                path: "a.md".into(),
                rev: DiskRev {
                    hash: "h".into(),
                    mtime_ns: "0".into(),
                    size: 1,
                    ino: "1".into(),
                },
                operation_id: op.into(),
            },
        }
    }

    #[test]
    fn prune_trims_committed_receipts_and_preserves_pending_and_attempted() {
        let dir = tempfile::tempdir().expect("tempdir");
        let pending = "10000000000000000000000000000001";
        let attempted = "10000000000000000000000000000002";
        write(dir.path(), &sample(pending, Phase::Pending)).expect("pending");
        write(dir.path(), &sample(attempted, Phase::Attempted)).expect("attempted");
        let ops = [
            "20000000000000000000000000000001",
            "20000000000000000000000000000002",
            "20000000000000000000000000000003",
        ];
        for op in ops {
            write(dir.path(), &sample(op, committed_phase(op))).expect("committed");
        }
        let removed = prune(dir.path(), 1, Duration::from_secs(3600));
        assert_eq!(removed, 2);
        assert!(read(dir.path(), pending).expect("read").is_some());
        assert!(read(dir.path(), attempted).expect("read").is_some());
        let kept: usize = ops
            .iter()
            .filter(|op| read(dir.path(), op).expect("read").is_some())
            .count();
        assert_eq!(kept, 1);
    }
}
