//! Small durable intent/attempt/commit receipts; no response body is stored here.
use crate::append_once::Intent;
use crate::response_append::Selection;
use crate::{AppendResponseNote, R, ResponseNoteAppended};
use devbox_protocol::Internal;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const MAX_RECEIPT: u64 = 16 * 1024;
pub(crate) const MAX_COMMITTED_RECEIPTS: usize = 256;
pub(crate) const RECEIPT_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
const ORPHAN_TMP_TTL: Duration = Duration::from_secs(3600);
// Pruning must not unlink a new proof published at the same path during the
// receipt scan. Only the final rename and orphan removal take this lock.
static RETRY_PUBLISH: std::sync::Mutex<()> = std::sync::Mutex::new(());
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub(crate) enum Phase {
    Pending,
    Attempted,
    Committed { result: ResponseNoteAppended },
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Receipt<I = AppendResponseNote> {
    pub version: u32,
    pub request: I,
    pub target: Selection,
    pub digest: String,
    pub phase: Phase,
    /// Proof that a definitively failed response edit can be retried after
    /// its live selection expires. Older receipts have no such proof.
    #[serde(
        default,
        rename = "daily_retry",
        skip_serializing_if = "Option::is_none"
    )]
    pub retry_token: Option<String>,
}
fn file(dir: &Path, op: &str) -> PathBuf {
    dir.join(format!("{op}.json"))
}
fn read_bytes(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let f = match std::fs::OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(path)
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
    Ok(Some(bytes))
}
#[cfg(test)]
pub(crate) fn read(dir: &Path, op: &str) -> io::Result<Option<Receipt>> {
    read_as(dir, op)
}
pub(crate) fn read_as<I: Intent>(dir: &Path, op: &str) -> io::Result<Option<Receipt<I>>> {
    let Some(bytes) = read_bytes(&file(dir, op))? else {
        return Ok(None);
    };
    let record: Receipt<I> = serde_json::from_slice(&bytes)?;
    if record.version != 1 || record.request.operation_id() != op {
        return Err(io::Error::other("append receipt invalid"));
    }
    Ok(Some(record))
}
fn write_bytes(dir: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    if std::fs::symlink_metadata(dir)?.file_type().is_symlink() {
        return Err(io::Error::other("append receipt directory invalid"));
    }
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
        f.write_all(bytes)?;
        f.sync_all()?;
        {
            let _publish = (path.extension().is_some_and(|ext| ext == "retry"))
                .then(|| RETRY_PUBLISH.lock().expect("response retry publication"));
            std::fs::rename(&tmp, path)?;
        }
        std::fs::File::open(dir)?.sync_all()
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}
pub(crate) fn write(dir: &Path, receipt: &Receipt) -> io::Result<()> {
    write_as(dir, receipt)
}
pub(crate) fn write_as<I: Intent>(dir: &Path, receipt: &Receipt<I>) -> io::Result<()> {
    write_bytes(
        dir,
        &file(dir, receipt.request.operation_id()),
        &serde_json::to_vec(receipt)?,
    )?;
    if matches!(receipt.phase, Phase::Committed { .. }) {
        let _ = prune_as::<I>(dir, MAX_COMMITTED_RECEIPTS, RECEIPT_TTL);
    }
    Ok(())
}

/// A late editor save can make two selections at this path refer to
/// different files. Only failures on the same file share a token.
#[derive(Serialize, Deserialize)]
pub(crate) struct RetryProof {
    file_ino: Option<String>,
    token: String,
}

fn read_proof(path: &Path) -> io::Result<Option<RetryProof>> {
    let Some(bytes) = read_bytes(path)? else {
        return Ok(None);
    };
    // An older bare token remains readable, but cannot identify a replacement.
    let proof = match std::str::from_utf8(&bytes) {
        Ok(token) if crate::rename_journal::valid_op_id(token) => RetryProof {
            file_ino: None,
            token: token.to_owned(),
        },
        _ => serde_json::from_slice(&bytes)?,
    };
    if !crate::rename_journal::valid_op_id(&proof.token) {
        return Err(io::Error::other("invalid response retry record"));
    }
    Ok(Some(proof))
}

pub(crate) fn can_retry(path: &Path, expected: &str, ino: &str) -> io::Result<bool> {
    Ok(read_proof(path)?.is_some_and(|proof| {
        proof.token == expected && proof.file_ino.as_deref().is_none_or(|bound| bound == ino)
    }))
}

/// Suspend all retries before a write. During late confirmation, withdraw
/// only the replaced file's proof, retaining any proof issued for the new file.
pub(crate) async fn suspend_retries(
    dir: PathBuf,
    key: String,
    replaced: Option<String>,
) -> R<Option<RetryProof>> {
    tokio::task::spawn_blocking(move || -> io::Result<_> {
        let path = dir.join(key);
        let Some(proof) = read_proof(&path)? else {
            return Ok(None);
        };
        if let (Some(old), Some(current)) = (replaced, &proof.file_ino)
            && &old != current
        {
            return Ok(None);
        }
        match std::fs::remove_file(path) {
            Ok(()) => std::fs::File::open(dir)?.sync_all()?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        }
        Ok(Some(proof))
    })
    .await
    .internal("suspend response retries")?
    .internal("suspend response retries")
}

/// Only a definite failure can restore the previous proof.
pub(crate) fn failed_write(
    dir: &Path,
    mut receipt: Receipt,
    previous: Option<RetryProof>,
) -> io::Result<()> {
    let path = dir.join(receipt.target.retry_key());
    let previous = match previous {
        Some(proof) => Some(proof),
        None => read_proof(&path)?,
    };
    let proof = previous
        .filter(|proof| proof.file_ino == receipt.target.file_ino)
        .unwrap_or_else(|| RetryProof {
            file_ino: receipt.target.file_ino.clone(),
            token: uuid::Uuid::new_v4().simple().to_string(),
        });
    receipt.retry_token = Some(proof.token.clone());
    write(dir, &receipt)?;
    // Republish even an adopted token: a preceding orphan scan must not
    // be able to delete the record just referenced by this Pending.
    write_bytes(dir, &path, &serde_json::to_vec(&proof)?)
}

/// For an intent that mints no proof: saves its `Pending` receipt in its own
/// folder and puts back the response's proof that its write withdrew.
pub(crate) fn restore_retry<I: Intent>(
    notes: &Path,
    receipt: &Receipt<I>,
    withdrawn: Option<RetryProof>,
) -> io::Result<()> {
    write_as(&notes.join(I::FOLDER), receipt)?;
    let Some(proof) = withdrawn else {
        return Ok(());
    };
    let dir = notes.join(AppendResponseNote::FOLDER);
    let path = dir.join(receipt.target.retry_key());
    write_bytes(&dir, &path, &serde_json::to_vec(&proof)?)
}

/// No title, template, source text or selection. The result holds the ID, actual
/// path and revision so a retry can receive exactly its original answer.
#[derive(Serialize, Deserialize)]
struct Finished {
    digest: String,
    result: ResponseNoteAppended,
}

pub(crate) fn finished(dir: &Path, op: &str) -> io::Result<Option<(String, ResponseNoteAppended)>> {
    let Some(bytes) = read_bytes(&file(&dir.join("finished"), op))? else {
        return Ok(None);
    };
    let saved: Finished = serde_json::from_slice(&bytes)?;
    if saved.result.operation_id != op {
        return Err(io::Error::other("invalid insert result"));
    }
    Ok(Some((saved.digest, saved.result)))
}

/// Publish and sync the small proof before removing a full receipt. A reader
/// checks the full receipt first, so it cannot miss both in the transition.
fn retire<I: Intent>(dir: &Path, path: &Path) -> io::Result<()> {
    if I::KEEP_RESULT {
        let op = path
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(|| io::Error::other("invalid receipt name"))?;
        let Some(receipt) = read_as::<I>(dir, op)? else {
            return Ok(());
        };
        let Phase::Committed { result } = receipt.phase else {
            return Err(io::Error::other("unsettled receipt"));
        };
        let saved = Finished {
            digest: receipt.digest,
            result,
        };
        let folder = dir.join("finished");
        write_bytes(&folder, &file(&folder, op), &serde_json::to_vec(&saved)?)?;
        std::fs::File::open(dir)?.sync_all()?;
    }
    std::fs::remove_file(path)
}

/// Removes stale orphan temp files and old/excess `Committed` receipts while
/// preserving `Pending`/`Attempted` receipts needed for replay safety.
pub(crate) fn prune(dir: &Path, max_keep: usize, max_age: Duration) -> usize {
    prune_as::<AppendResponseNote>(dir, max_keep, max_age)
}
pub(crate) fn prune_as<I: Intent>(dir: &Path, max_keep: usize, max_age: Duration) -> usize {
    prune_after_scan_as::<I>(dir, max_keep, max_age, || {})
}
#[cfg(test)]
fn prune_after_scan(
    dir: &Path,
    max_keep: usize,
    max_age: Duration,
    after_scan: impl FnOnce(),
) -> usize {
    prune_after_scan_as::<AppendResponseNote>(dir, max_keep, max_age, after_scan)
}
fn prune_after_scan_as<I: Intent>(
    dir: &Path,
    max_keep: usize,
    max_age: Duration,
    after_scan: impl FnOnce(),
) -> usize {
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
    let mut referenced = HashSet::new();
    let mut stale_retries = Vec::new();
    let mut complete = true;
    for entry in entries {
        let Ok(entry) = entry else {
            complete = false;
            continue;
        };
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            complete = false;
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
        if name_str
            .strip_prefix("daily-")
            .and_then(|s| s.strip_suffix(".retry"))
            .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            if age >= max_age
                && let Ok(Some(proof)) = read_proof(&path)
            {
                stale_retries.push((path, meta.ino(), modified, proof.token));
            }
            continue;
        }
        let Some(op) = name_str
            .strip_suffix(".json")
            .filter(|op| crate::rename_journal::valid_op_id(op))
        else {
            continue;
        };
        let Ok(Some(receipt)) = read_as::<I>(dir, op) else {
            complete = false;
            continue;
        };
        if !matches!(receipt.phase, Phase::Committed { .. }) {
            if let Some(token) = receipt.retry_token {
                referenced.insert(token);
            }
            continue;
        }
        if age >= max_age {
            if retire::<I>(dir, &path).is_ok() {
                removed += 1;
            }
        } else {
            committed.push((modified, path));
        }
    }
    after_scan();
    for (path, ino, modified, token) in stale_retries {
        if !complete || referenced.contains(&token) {
            continue;
        }
        let _publish = RETRY_PUBLISH.lock().expect("response retry publication");
        if let Ok(meta) = std::fs::symlink_metadata(&path)
            && meta.is_file()
            && meta.ino() == ino
            && meta.modified().ok() == Some(modified)
            && std::fs::remove_file(path).is_ok()
        {
            removed += 1;
        }
    }
    if committed.len() > max_keep {
        committed.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let drop_count = committed.len() - max_keep;
        for (_, path) in committed.into_iter().take(drop_count) {
            if retire::<I>(dir, &path).is_ok() {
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
            retry_token: None,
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

    #[test]
    fn pruning_keeps_referenced_daily_retry_records_and_drops_orphans() {
        let dir = tempfile::tempdir().expect("owned journal");
        let op = "10000000000000000000000000000001";
        let token = "20000000000000000000000000000001";
        let proof = dir.path().join(format!("daily-{}.retry", "a".repeat(64)));
        write_bytes(dir.path(), &proof, token.as_bytes()).expect("write retry proof");
        let mut item = sample(op, Phase::Pending);
        item.retry_token = Some(token.into());
        for phase in [Phase::Pending, Phase::Attempted] {
            item.phase = phase;
            write(dir.path(), &item).expect("receipt");
            prune(dir.path(), 0, Duration::ZERO);
            assert!(can_retry(&proof, token, "1").expect("proof"));
        }
        item.phase = committed_phase(op);
        write(dir.path(), &item).expect("holder committed");
        prune(dir.path(), 0, Duration::ZERO);
        assert!(!proof.exists());
    }

    #[test]
    fn incomplete_receipt_scan_does_not_remove_daily_retry_proofs() {
        let dir = tempfile::tempdir().expect("owned journal");
        let op = "10000000000000000000000000000001";
        let token = "20000000000000000000000000000001";
        let proof = dir.path().join(format!("daily-{}.retry", "a".repeat(64)));
        write_bytes(dir.path(), &proof, token.as_bytes()).expect("write retry proof");
        std::fs::write(file(dir.path(), op), b"{").expect("incomplete fixture receipt");
        prune(dir.path(), 0, Duration::ZERO);
        assert!(can_retry(&proof, token, "1").expect("unknown references preserved"));
    }

    #[tokio::test]
    async fn pruning_cannot_remove_a_retry_proof_adopted_after_the_scan() {
        let n = crate::fixture::fixture(&[("daily/2026-10-22.md", "keep\n")]).await;
        let daily = n
            .svc
            .select_response_target(crate::SelectResponseNote {
                target: crate::ResponseNoteTarget::Daily,
            })
            .await
            .expect("daily selection");
        let mut request = sample("10000000000000000000000000000001", Phase::Pending).request;
        request.selection = daily.selection;
        n.write(
            &daily.path,
            "x".repeat(devbox_documents::NOTE_LIMIT as usize + 1),
        );
        assert!(matches!(
            crate::fixture::domain(
                n.svc
                    .append_response(request.clone(), "response".into())
                    .await
            ),
            crate::NotesError::TooLarge { .. }
        ));
        let dir = n.svc.response_dir();
        let mut item = read(&dir, &request.operation_id)
            .expect("read")
            .expect("receipt");
        std::fs::remove_file(file(&dir, &request.operation_id)).expect("controlled orphan");
        let proof = dir.join(item.target.retry_key());
        let token = item.retry_token.take().expect("prior proof");
        prune_after_scan(&dir, 0, Duration::ZERO, || {
            failed_write(&dir, item, None).expect("re-adopt the proof");
        });
        let saved = read(&dir, &request.operation_id)
            .expect("read")
            .expect("pending");
        assert_eq!(saved.retry_token.as_ref(), Some(&token));
        let ino = saved.target.file_ino.as_deref().expect("bound file");
        assert!(can_retry(&proof, &token, ino).expect("re-adopted proof remains usable"));
        assert!(!can_retry(&proof, &token, &format!("{ino}0")).expect("different file"));
    }
}
