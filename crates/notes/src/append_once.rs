//! The write-once path shared by everything that puts text into a note: a
//! receipt per operation ID, a mark in the note that proves a lost answer, and
//! the guard that moves the receipt through its phases around the write.
use crate::rename_journal::valid_op_id;
use crate::response_append::{Responses, Selection};
use crate::response_journal::{self, Phase, Receipt, RetryProof};
use crate::service::docs_fail;
use crate::*;
use devbox_documents::{DiskRev, DocKind};
use devbox_protocol::{Fail, Internal};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::{Arc, Mutex, Weak};

/// A request that writes once however often it is repeated. It becomes the
/// `request` of the receipt file, which holds at most 16 KiB, so it never
/// carries the text to write: that is kept only as a digest.
pub(crate) trait Intent:
    Clone + PartialEq + Serialize + DeserializeOwned + Send + Sync + 'static
{
    /// Names the mark left in the note: `<!-- devbox:<MARK>:<operationId>:<digest> -->`
    const MARK: &'static str;
    /// The receipts' folder under `<data>/notes-rename/`.
    const FOLDER: &'static str;
    /// Keep the result after the full receipt expires.
    const KEEP_RESULT: bool = false;
    fn operation_id(&self) -> &str;
    /// Whether the rest of the request is well formed. The operation ID is checked for every intent.
    fn valid(&self) -> bool;
    /// Whether the note as it is now is the one that was agreed to. Asked right before every write.
    fn agreed(&self, _now: Option<&DiskRev>) -> bool {
        true
    }
    /// Saves a write that surely did not happen. `notes` is `<data>/notes-rename`
    /// and `withdrawn` is what `start_write` took back. Only a response mints a
    /// retry proof of its own; anything else just puts the withdrawn one back.
    fn save_failed(
        notes: &Path,
        receipt: Receipt<Self>,
        withdrawn: Option<RetryProof>,
    ) -> io::Result<()> {
        response_journal::restore_retry(notes, &receipt, withdrawn)
    }
}

impl Intent for AppendResponseNote {
    const MARK: &'static str = "api-response";
    const FOLDER: &'static str = "response-appends";
    fn operation_id(&self) -> &str {
        &self.operation_id
    }
    fn valid(&self) -> bool {
        valid_op_id(&self.operation_id)
            && valid_op_id(&self.history_id)
            && valid_op_id(&self.selection)
    }
    fn save_failed(
        notes: &Path,
        receipt: Receipt,
        withdrawn: Option<RetryProof>,
    ) -> io::Result<()> {
        response_journal::failed_write(&notes.join(Self::FOLDER), receipt, withdrawn)
    }
}

/// How far an earlier attempt got.
pub(crate) enum Settled {
    /// There is no receipt.
    New,
    /// Surely not written yet, so it may be tried again.
    Pending,
    Done(ResponseNoteAppended),
}

/// The operation ID becomes a file name.
fn check<I: Intent>(intent: &I) -> R<()> {
    if valid_op_id(intent.operation_id()) && intent.valid() {
        return Ok(());
    }
    Err(NotesError::InvalidInput.into())
}

/// Held in the order operation, then path. An unused entry is dropped once the
/// map grows.
fn keyed_lock(
    map: &Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>,
    key: &str,
) -> Arc<tokio::sync::Mutex<()>> {
    let mut locks = map.lock().expect("append locks");
    if locks.len() > 64 {
        locks.retain(|_, w| w.strong_count() > 0);
    }
    if let Some(lock) = locks.get(key).and_then(Weak::upgrade) {
        return lock;
    }
    let lock = Arc::new(tokio::sync::Mutex::new(()));
    locks.insert(key.to_owned(), Arc::downgrade(&lock));
    lock
}
impl Responses {
    pub(crate) fn op_lock(&self, op_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        keyed_lock(&self.op_locks, op_id)
    }
    pub(crate) fn path_lock(&self, path: &str) -> Arc<tokio::sync::Mutex<()>> {
        keyed_lock(&self.path_locks, path)
    }
}

pub(crate) fn changed<T>() -> R<T> {
    Err(NotesError::ResponseTargetChanged.into())
}
/// The proof of where to write, checked right before every write.
impl Selection {
    // Both target types share the same vault and path proof.
    pub(crate) fn retry_key(&self) -> String {
        let mut hash = Sha256::new();
        hash.update(self.dev.to_le_bytes());
        hash.update(self.ino.to_le_bytes());
        hash.update(self.root.as_os_str().as_encoded_bytes());
        hash.update([0]);
        hash.update(self.path.as_bytes());
        format!("daily-{:x}.retry", hash.finalize())
    }
    pub(crate) fn same_path(&self, other: &Self) -> bool {
        self.path == other.path
            && self.root == other.root
            && self.dev == other.dev
            && self.ino == other.ino
    }
    fn validate_at(&self, vault: &Path, rev: Option<&DiskRev>, exact_file: bool) -> R<()> {
        let root = std::fs::canonicalize(vault)
            .map_err(|_| Fail::from(NotesError::ResponseTargetChanged))?;
        let meta =
            std::fs::metadata(&root).map_err(|_| Fail::from(NotesError::ResponseTargetChanged))?;
        if root != self.root || meta.dev() != self.dev || meta.ino() != self.ino {
            return changed();
        }
        let file = root.join(&self.path);
        if let Ok(real) = std::fs::canonicalize(&file) {
            if real != file {
                return changed();
            }
        } else if matches!(self.target, ResponseNoteTarget::Existing { .. }) {
            return changed();
        }
        if exact_file {
            if matches!(self.target, ResponseNoteTarget::Existing { .. }) && rev.is_none() {
                return changed();
            }
            if let Some(ino) = &self.file_ino
                && (rev.is_none_or(|rev| &rev.ino != ino)
                    || std::fs::symlink_metadata(&file)
                        .ok()
                        .is_none_or(|meta| meta.ino().to_string() != *ino || !meta.is_file()))
            {
                return changed();
            }
        }
        Ok(())
    }
    pub(crate) async fn validate(
        &self,
        svc: &NotesService,
        rev: Option<DiskRev>,
        exact_file: bool,
    ) -> R<()> {
        let (selection, vault) = (self.clone(), svc.vault().to_path_buf());
        tokio::task::spawn_blocking(move || selection.validate_at(&vault, rev.as_ref(), exact_file))
            .await
            .internal("validate note target")?
    }
}

pub(crate) fn digest(parts: &[&str]) -> String {
    let mut hash = Sha256::new();
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            hash.update([0]);
        }
        hash.update(part.as_bytes());
    }
    format!("{:x}", hash.finalize())
}
pub(crate) fn marker<I: Intent>(receipt: &Receipt<I>) -> String {
    format!(
        "<!-- devbox:{}:{}:{} -->",
        I::MARK,
        receipt.request.operation_id(),
        receipt.digest
    )
}

/// Held by the runtime-owned worker until actual mutation/ACK processing ends.
pub(crate) struct AppendGuard<I: Intent> {
    svc: NotesService,
    receipt: Mutex<Receipt<I>>,
}
impl<I: Intent> AppendGuard<I> {
    pub(crate) fn new(svc: NotesService, receipt: Receipt<I>) -> Self {
        Self {
            svc,
            receipt: Mutex::new(receipt),
        }
    }
    pub(crate) async fn validate(&self, rev: Option<&DiskRev>) -> R<()> {
        let target = {
            let receipt = self.receipt.lock().expect("receipt");
            if !receipt.request.agreed(rev) {
                return changed();
            }
            receipt.target.clone()
        };
        target.validate(&self.svc, rev.cloned(), true).await
    }
    fn set_phase(&self, phase: Phase) -> Receipt<I> {
        let mut receipt = self.receipt.lock().expect("receipt");
        receipt.phase = phase;
        receipt.clone()
    }
    async fn phase(&self, phase: Phase) -> R<()> {
        self.svc.store_receipt(self.set_phase(phase)).await
    }
    pub(crate) async fn start_write(&self) -> R<Option<RetryProof>> {
        self.phase(Phase::Attempted).await?;
        let key = self.receipt.lock().expect("receipt").target.retry_key();
        response_journal::suspend_retries(self.svc.response_dir(), key, None).await
    }
    pub(crate) async fn failed_write(&self, previous: Option<RetryProof>) -> R<()> {
        let next = self.set_phase(Phase::Pending);
        let notes = self.svc.s.rename_dir.clone();
        tokio::task::spawn_blocking(move || I::save_failed(&notes, next, previous))
            .await
            .internal("save pending append")?
            .internal("save pending append")
    }
    pub(crate) fn retire_selections(&self, direct: Option<&DiskRev>) {
        let now = (self.svc.s.clock)();
        let receipt = self.receipt.lock().expect("receipt");
        self.svc.s.responses.retire(&receipt.target, direct, now);
    }
    pub(crate) async fn committed(&self, rev: DiskRev) -> R<()> {
        let r = self.receipt.lock().expect("receipt").clone();
        self.phase(Phase::Committed {
            result: ResponseNoteAppended {
                path: r.target.path,
                rev,
                operation_id: r.request.operation_id().to_owned(),
            },
        })
        .await
    }
}

impl NotesService {
    /// The saved receipt of this very intent; another one under its ID is refused.
    pub(crate) async fn receipt_of<I: Intent>(&self, intent: &I) -> R<Option<Receipt<I>>> {
        check(intent)?;
        let (dir, op) = (
            self.s.rename_dir.join(I::FOLDER),
            intent.operation_id().to_owned(),
        );
        let receipt = tokio::task::spawn_blocking(move || response_journal::read_as(&dir, &op))
            .await
            .internal("read append receipt")?
            .internal("read append receipt")?;
        if receipt.as_ref().is_some_and(|r| r.request != *intent) {
            return Err(NotesError::AppendOperationMismatch.into());
        }
        Ok(receipt)
    }
    pub(crate) async fn store_receipt<I: Intent>(&self, receipt: Receipt<I>) -> R<()> {
        let dir = self.s.rename_dir.join(I::FOLDER);
        tokio::task::spawn_blocking(move || response_journal::write_as(&dir, &receipt))
            .await
            .internal("save append receipt")?
            .internal("save append receipt")
    }
    /// The earlier outcome of this operation ID. An attempted write is confirmed
    /// by its mark in the note, and is `append_uncertain` without one.
    pub(crate) async fn settled<I: Intent>(&self, intent: &I) -> R<Settled> {
        check(intent)?;
        let op_lock = self.s.responses.op_lock(intent.operation_id());
        let _lock = op_lock.lock_owned().await;
        self.settled_locked(intent).await
    }
    /// [`Self::settled`] for a caller that holds the lock of this operation.
    pub(crate) async fn settled_locked<I: Intent>(&self, intent: &I) -> R<Settled> {
        let Some(mut receipt) = self.receipt_of(intent).await? else {
            return Ok(Settled::New);
        };
        match &receipt.phase {
            Phase::Committed { result } => return Ok(Settled::Done(result.clone())),
            Phase::Pending => return Ok(Settled::Pending),
            Phase::Attempted => {}
        }
        // Order is operation, then path, just as when writing.
        let target = &receipt.target;
        let _path_lock = self.s.responses.path_lock(&target.path).lock_owned().await;
        target.validate(self, None, false).await?;
        let disk = self
            .s
            .docs
            .read_disk(&self.key(&target.path), DocKind::Note)
            .await
            .map_err(docs_fail)?;
        if disk
            .text
            .as_ref()
            .is_some_and(|text| text.contains(&marker(&receipt)))
            && let Some(rev) = disk.rev
        {
            if let Some(old) = &target.file_ino
                && old != &rev.ino
            {
                // Only requests bound to the old file predate this confirmed
                // replacement. Never advance them from a marker alone.
                response_journal::suspend_retries(
                    self.response_dir(),
                    target.retry_key(),
                    Some(old.clone()),
                )
                .await?;
                self.s.responses.drop_replaced(target);
            }
            let result = ResponseNoteAppended {
                path: target.path.clone(),
                rev,
                operation_id: intent.operation_id().to_owned(),
            };
            receipt.phase = Phase::Committed {
                result: result.clone(),
            };
            self.store_receipt(receipt).await?;
            return Ok(Settled::Done(result));
        }
        // A failed/timed-out ACK may still save later. Never dispatch another edit for this intent.
        Err(NotesError::AppendUncertain.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::response_journal::{self, Phase};
    use serde::{Deserialize, Serialize};

    /// Three receipts as version 1.0.5 wrote them, one for each phase.
    const WRITTEN_BY_1_0_5: [(&str, &str); 3] = [
        (
            "10000000000000000000000000000001",
            r#"{"version":1,"request":{"historyId":"00000000000000000000000000000001","selection":"00000000000000000000000000000002","operationId":"10000000000000000000000000000001"},"target":{"path":"daily/2026-10-22.md","target":{"kind":"daily"},"root":"/home/u/vault","dev":2080,"ino":131,"file_ino":"132","date":"2026-10-22","expires":1761100600000},"digest":"deadbeef","phase":{"state":"pending"},"daily_retry":"20000000000000000000000000000001"}"#,
        ),
        (
            "10000000000000000000000000000002",
            r#"{"version":1,"request":{"historyId":"00000000000000000000000000000001","selection":"00000000000000000000000000000002","operationId":"10000000000000000000000000000002"},"target":{"path":"a.md","target":{"kind":"existing","path":"a.md"},"root":"/home/u/vault","dev":2080,"ino":131,"file_ino":"132","date":null,"expires":1761100600000},"digest":"deadbeef","phase":{"state":"attempted"}}"#,
        ),
        (
            "10000000000000000000000000000003",
            r#"{"version":1,"request":{"historyId":"00000000000000000000000000000001","selection":"00000000000000000000000000000002","operationId":"10000000000000000000000000000003"},"target":{"path":"a.md","target":{"kind":"existing","path":"a.md"},"root":"/home/u/vault","dev":2080,"ino":131,"file_ino":null,"date":null,"expires":1761100600000},"digest":"deadbeef","phase":{"state":"committed","result":{"path":"a.md","rev":{"hash":"h","size":1,"mtimeNs":"1761100000000000000","ino":"133"},"operationId":"10000000000000000000000000000003"}}}"#,
        ),
    ];

    #[test]
    fn a_receipt_written_by_1_0_5_is_still_read() {
        let dir = tempfile::tempdir().expect("owned journal");
        for (op, json) in WRITTEN_BY_1_0_5 {
            let file = dir.path().join(format!("{op}.json"));
            std::fs::write(&file, json).expect("old receipt");
            let receipt = response_journal::read(dir.path(), op)
                .expect("read")
                .expect("receipt");
            std::fs::remove_file(&file).expect("remove before rewrite");
            response_journal::write(dir.path(), &receipt).expect("write");
            assert_eq!(std::fs::read_to_string(&file).expect("rewritten"), json);
        }
    }

    #[test]
    fn the_same_text_gives_the_same_digest() {
        assert_eq!(
            digest(&["history", "text"]),
            "7dfded34c874c25be2a4883ed28ead84d0f11546e290f8d2c0d521dc583df2b5"
        );
    }

    #[derive(Clone, PartialEq, Serialize, Deserialize)]
    struct Other(String);
    impl Intent for Other {
        const MARK: &'static str = "other";
        const FOLDER: &'static str = "others";
        fn operation_id(&self) -> &str {
            &self.0
        }
        fn valid(&self) -> bool {
            true
        }
    }

    #[tokio::test]
    async fn another_intent_that_surely_wrote_nothing_puts_the_retry_back() {
        let n = crate::fixture::fixture(&[("a.md", "keep\n")]).await;
        let target = Selection::test_dummy("a.md");
        let token = "20000000000000000000000000000001";
        let proof = n.svc.response_dir().join(target.retry_key());
        std::fs::create_dir_all(n.svc.response_dir()).expect("journal");
        std::fs::write(&proof, token).expect("a response's retry proof");
        let op = "10000000000000000000000000000001";
        let guard = AppendGuard::new(
            n.svc.clone(),
            Receipt {
                version: 1,
                request: Other(op.into()),
                target,
                digest: "deadbeef".into(),
                phase: Phase::Pending,
                retry_token: None,
            },
        );
        let withdrawn = guard.start_write().await.expect("start");
        assert!(!proof.exists());
        guard.failed_write(withdrawn).await.expect("failed");
        assert!(response_journal::can_retry(&proof, token, "1").expect("restored"));
        // Nothing was withdrawn: what is there by now belongs to a response and stays.
        guard.failed_write(None).await.expect("failed again");
        assert!(response_journal::can_retry(&proof, token, "1").expect("kept"));
        let dir = n.svc.response_dir().with_file_name(Other::FOLDER);
        let saved = response_journal::read_as::<Other>(&dir, op)
            .expect("read")
            .expect("saved in its own folder");
        assert!(matches!(saved.phase, Phase::Pending));
        assert_eq!(saved.retry_token, None);
    }

    #[tokio::test]
    async fn an_operation_id_that_is_no_file_name_is_refused_for_every_intent() {
        let n = crate::fixture::fixture(&[]).await;
        let folder = n.svc.response_dir().with_file_name(Other::FOLDER);
        std::fs::create_dir_all(&folder).expect("receipts");
        std::fs::write(folder.with_file_name("up.json"), "{}").expect("a file outside");
        for op in ["../up", "", "A0000000000000000000000000000001"] {
            let intent = Other(op.into());
            for refused in [
                n.svc.receipt_of(&intent).await.map(|_| ()),
                n.svc.settled(&intent).await.map(|_| ()),
            ] {
                assert_eq!(
                    crate::fixture::domain(refused),
                    NotesError::InvalidInput,
                    "{op:?}"
                );
            }
        }
    }
}
