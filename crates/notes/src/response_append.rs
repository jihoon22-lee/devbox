//! Selected vault authority and replay-safe response appends, using the normal CAS/rewrite path.
use crate::response_journal::{self, Phase, Receipt, RetryProof};
use crate::service::docs_fail;
use crate::*;
use devbox_documents::{DiskRev, DocKind};
use devbox_protocol::{Fail, Internal};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

pub(crate) const RESPONSE_LIMIT: usize = 1024 * 1024 + 16 * 1024;
const SELECTION_TTL: u64 = 10 * 60 * 1000;
const MAX_SELECTIONS: usize = 256;
pub(crate) struct Responses {
    selections: Mutex<HashMap<String, Selection>>,
    op_locks: Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>,
    path_locks: Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>,
    slots: Arc<tokio::sync::Semaphore>,
    #[cfg(test)]
    pub(crate) before_write: Option<devbox_documents::Hook>,
    #[cfg(test)]
    pub(crate) rewrite_limit: Option<usize>,
}
impl Default for Responses {
    fn default() -> Self {
        Self {
            selections: Mutex::default(),
            op_locks: Mutex::default(),
            path_locks: Mutex::default(),
            slots: Arc::new(tokio::sync::Semaphore::new(4)),
            #[cfg(test)]
            before_write: None,
            #[cfg(test)]
            rewrite_limit: None,
        }
    }
}
fn keyed_lock(
    map: &Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>,
    key: &str,
) -> Arc<tokio::sync::Mutex<()>> {
    let mut locks = map.lock().expect("response locks");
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
    fn op_lock(&self, op_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        keyed_lock(&self.op_locks, op_id)
    }
    fn path_lock(&self, path: &str) -> Arc<tokio::sync::Mutex<()>> {
        keyed_lock(&self.path_locks, path)
    }
    /// After losing the exclusive create, none of the unbound reservations
    /// for this daily note can identify the winner. Their Pending receipts
    /// remain replay-protected and refresh_selection will require re-selection.
    fn invalidate_unbound_daily(&self, target: &Selection) {
        self.selections
            .lock()
            .expect("selections")
            .retain(|_, s| s.file_ino.is_some() || !s.same_target(target));
    }
    /// Observing or creating a template only binds previously unbound reservations.
    fn bind_daily(&self, target: &Selection, ino: &str) {
        if !target.is_daily() {
            return;
        }
        for s in self.selections.lock().expect("selections").values_mut() {
            if s.file_ino.is_none() && s.same_target(target) {
                s.file_ino = Some(ino.to_owned());
            }
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Selection {
    pub path: String,
    target: ResponseNoteTarget,
    root: PathBuf,
    dev: u64,
    ino: u64,
    pub(super) file_ino: Option<String>,
    date: Option<String>,
    expires: u64,
}
fn changed<T>() -> R<T> {
    Err(NotesError::ResponseTargetChanged.into())
}
fn digest(history: &str, text: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(history.as_bytes());
    hash.update([0]);
    hash.update(text.as_bytes());
    format!("{:x}", hash.finalize())
}
fn marker(receipt: &Receipt) -> String {
    format!(
        "<!-- devbox:api-response:{}:{} -->",
        receipt.request.operation_id, receipt.digest
    )
}
fn valid_request(p: &AppendResponseNote) -> bool {
    crate::rename_journal::valid_op_id(&p.operation_id)
        && crate::rename_journal::valid_op_id(&p.history_id)
        && crate::rename_journal::valid_op_id(&p.selection)
}
impl Selection {
    fn is_daily(&self) -> bool {
        self.target == ResponseNoteTarget::Daily
    }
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
    fn same_target(&self, other: &Self) -> bool {
        self.target == other.target && self.date == other.date && self.same_path(other)
    }
    fn same_path(&self, other: &Self) -> bool {
        self.path == other.path
            && self.root == other.root
            && self.dev == other.dev
            && self.ino == other.ino
    }
    #[cfg(test)]
    pub(crate) fn test_dummy(path: &str) -> Self {
        Self {
            path: path.into(),
            target: ResponseNoteTarget::Existing { path: path.into() },
            root: PathBuf::from("/tmp"),
            dev: 0,
            ino: 0,
            file_ino: None,
            date: None,
            expires: u64::MAX,
        }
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
    async fn validate(&self, svc: &NotesService, rev: Option<DiskRev>, exact_file: bool) -> R<()> {
        let (selection, vault) = (self.clone(), svc.vault().to_path_buf());
        tokio::task::spawn_blocking(move || selection.validate_at(&vault, rev.as_ref(), exact_file))
            .await
            .internal("validate response target")?
    }
}

/// Held by the runtime-owned worker until actual mutation/ACK processing ends.
pub(crate) struct ResponseGuard {
    svc: NotesService,
    receipt: Mutex<Receipt>,
}
impl ResponseGuard {
    pub(crate) async fn validate(&self, rev: Option<&DiskRev>) -> R<()> {
        let target = self.receipt.lock().expect("receipt").target.clone();
        target.validate(&self.svc, rev.cloned(), true).await
    }
    fn set_phase(&self, phase: Phase) -> Receipt {
        let mut receipt = self.receipt.lock().expect("receipt");
        receipt.phase = phase;
        receipt.clone()
    }
    async fn phase(&self, phase: Phase) -> R<()> {
        self.svc.store_response_receipt(self.set_phase(phase)).await
    }
    pub(crate) async fn start_write(&self) -> R<Option<RetryProof>> {
        self.phase(Phase::Attempted).await?;
        let key = self.receipt.lock().expect("receipt").target.retry_key();
        response_journal::suspend_retries(self.svc.response_dir(), key, None).await
    }
    pub(crate) async fn failed_write(&self, previous: Option<RetryProof>) -> R<()> {
        let next = self.set_phase(Phase::Pending);
        let dir = self.svc.response_dir();
        tokio::task::spawn_blocking(move || response_journal::failed_write(&dir, next, previous))
            .await
            .internal("save pending response")?
            .internal("save pending response")
    }
    /// Only a successful daemon CAS proves the inode transition. A marker found
    /// on disk or an editor ACK does not authorize following a replacement.
    pub(crate) fn retire_selections(&self, direct: Option<&DiskRev>) {
        let now = (self.svc.s.clock)();
        let receipt = self.receipt.lock().expect("receipt");
        let target = &receipt.target;
        let mut selections = self.svc.s.responses.selections.lock().expect("selections");
        selections.retain(|_, s| {
            if !s.same_path(target) {
                return true;
            }
            if let Some(after) = direct
                && target.is_daily()
                && s.expires > now
                && s.same_target(target)
                && (s.file_ino.is_none() || s.file_ino == target.file_ino)
            {
                s.file_ino = Some(after.ino.clone());
                return true;
            }
            false
        });
    }
    pub(crate) async fn committed(&self, rev: DiskRev) -> R<()> {
        let r = self.receipt.lock().expect("receipt").clone();
        self.phase(Phase::Committed {
            result: ResponseNoteAppended {
                path: r.target.path,
                rev,
                operation_id: r.request.operation_id,
            },
        })
        .await
    }
}
impl NotesService {
    pub(crate) fn response_dir(&self) -> PathBuf {
        self.s.rename_dir.join("response-appends")
    }
    async fn response_receipt(&self, p: &AppendResponseNote) -> R<Option<Receipt>> {
        if !valid_request(p) {
            return Err(NotesError::InvalidInput.into());
        }
        let (dir, op) = (self.response_dir(), p.operation_id.clone());
        let receipt = tokio::task::spawn_blocking(move || response_journal::read(&dir, &op))
            .await
            .internal("read response append receipt")?
            .internal("read response append receipt")?;
        if receipt.as_ref().is_some_and(|r| r.request != *p) {
            return Err(NotesError::AppendOperationMismatch.into());
        }
        Ok(receipt)
    }
    async fn store_response_receipt(&self, r: Receipt) -> R<()> {
        let dir = self.response_dir();
        tokio::task::spawn_blocking(move || response_journal::write(&dir, &r))
            .await
            .internal("save response append receipt")?
            .internal("save response append receipt")
    }
    /// Only live Daily reservations can inherit a sibling Daily write.
    /// After restart or expiry an inode alone may refer to a different file.
    async fn refresh_selection(&self, receipt: &mut Receipt) -> R<()> {
        let selected = self
            .s
            .responses
            .selections
            .lock()
            .expect("selections")
            .get(&receipt.request.selection)
            .filter(|s| {
                s.same_target(&receipt.target)
                    && s.expires == receipt.target.expires
                    && s.expires > (self.s.clock)()
            })
            .cloned();
        if let Some(selected) = selected {
            if selected.file_ino != receipt.target.file_ino {
                if !selected.is_daily() || selected.file_ino.is_none() {
                    return changed();
                }
                receipt.target.file_ino = selected.file_ino;
                receipt.retry_token = None;
                self.store_response_receipt(receipt.clone()).await?;
            }
            return Ok(());
        }
        let (Some(ino), Some(token)) =
            (receipt.target.file_ino.clone(), receipt.retry_token.clone())
        else {
            return changed();
        };
        let path = self.response_dir().join(receipt.target.retry_key());
        let allowed =
            tokio::task::spawn_blocking(move || response_journal::can_retry(&path, &token, &ino))
                .await
                .internal("check response retry")?
                .internal("check response retry")?;
        if !allowed {
            return changed();
        }
        Ok(())
    }

    pub async fn select_response_target(&self, p: SelectResponseNote) -> R<ResponseNoteSelection> {
        let (path, date) = match &p.target {
            ResponseNoteTarget::Daily => {
                let date = (self.s.today)().0;
                if !crate::templates::valid_date(&date) {
                    return Err(NotesError::InvalidInput.into());
                }
                (
                    crate::daily::daily_path(&self.s.settings.daily_folder, &date),
                    Some(date),
                )
            }
            ResponseNoteTarget::Existing { path } => {
                if !crate::vault::valid_note_path(path) {
                    return changed();
                }
                (path.clone(), None)
            }
        };
        // A selection must observe and register the file on the same side of a write.
        let _path_lock = self.s.responses.path_lock(&path).lock_owned().await;
        let vault = self.vault().to_path_buf();
        let (root, dev, ino) = tokio::task::spawn_blocking(move || -> R<(PathBuf, u64, u64)> {
            let root = std::fs::canonicalize(&vault)
                .map_err(|_| Fail::from(NotesError::ResponseTargetChanged))?;
            let meta = std::fs::metadata(&root)
                .map_err(|_| Fail::from(NotesError::ResponseTargetChanged))?;
            Ok((root, meta.dev(), meta.ino()))
        })
        .await
        .internal("inspect response vault")??;
        let disk = self
            .s
            .docs
            .read_disk(&self.key(&path), DocKind::Note)
            .await
            .map_err(docs_fail)?;
        let selected = Selection {
            path: path.clone(),
            target: p.target.clone(),
            root,
            dev,
            ino,
            file_ino: disk.rev.as_ref().map(|r| r.ino.clone()),
            date,
            expires: (self.s.clock)().saturating_add(SELECTION_TTL),
        };
        selected.validate(self, disk.rev, true).await?;
        if let Some(ino) = &selected.file_ino {
            self.s.responses.bind_daily(&selected, ino);
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        let mut selections = self
            .s
            .responses
            .selections
            .lock()
            .expect("response selections");
        selections.retain(|_, s| s.expires > (self.s.clock)());
        if selections.len() >= MAX_SELECTIONS {
            return Err(NotesError::Busy.into());
        }
        selections.insert(id.clone(), selected);
        Ok(ResponseNoteSelection {
            selection: id,
            path,
            target: p.target,
        })
    }
    /// Before API export: a committed retry remains successful even if history later expires.
    pub async fn response_append_result(
        &self,
        p: &AppendResponseNote,
    ) -> R<Option<ResponseNoteAppended>> {
        if !valid_request(p) {
            return Err(NotesError::InvalidInput.into());
        }
        let _lock = self.s.responses.op_lock(&p.operation_id).lock_owned().await;
        let Some(mut receipt) = self.response_receipt(p).await? else {
            return Ok(None);
        };
        match &receipt.phase {
            Phase::Committed { result } => return Ok(Some(result.clone())),
            Phase::Pending => return Ok(None),
            Phase::Attempted => {}
        }
        // Order is operation, then path, just as in append_response_inner.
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
                self.s
                    .responses
                    .selections
                    .lock()
                    .expect("selections")
                    .retain(|_, s| !s.same_path(target) || s.file_ino != target.file_ino);
            }
            let result = ResponseNoteAppended {
                path: target.path.clone(),
                rev,
                operation_id: p.operation_id.clone(),
            };
            receipt.phase = Phase::Committed {
                result: result.clone(),
            };
            self.store_response_receipt(receipt).await?;
            return Ok(Some(result));
        }
        // A failed/timed-out ACK may still save later. Never dispatch another edit for this intent.
        Err(NotesError::AppendUncertain.into())
    }
    pub async fn append_response(
        &self,
        p: AppendResponseNote,
        markdown: String,
    ) -> R<ResponseNoteAppended> {
        if markdown.is_empty()
            || markdown.len() > RESPONSE_LIMIT
            || markdown.contains('\0')
            || !valid_request(&p)
        {
            return Err(NotesError::InvalidInput.into());
        }
        let slot = self
            .s
            .responses
            .slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| Fail::from(NotesError::Busy))?;
        let svc = self.clone();
        tokio::spawn(async move {
            let _slot = slot;
            svc.append_response_inner(p, markdown).await
        })
        .await
        .internal("response append worker")?
    }
    async fn append_response_inner(
        &self,
        p: AppendResponseNote,
        markdown: String,
    ) -> R<ResponseNoteAppended> {
        if let Some(result) = self.response_append_result(&p).await? {
            return Ok(result);
        }
        let _lock = self.s.responses.op_lock(&p.operation_id).lock_owned().await;
        // Recheck after taking the mutation lock: another identical caller may have completed.
        let mut receipt = match self.response_receipt(&p).await? {
            Some(receipt) => {
                if let Phase::Committed { result } = &receipt.phase {
                    return Ok(result.clone());
                }
                if matches!(receipt.phase, Phase::Attempted) {
                    return Err(NotesError::AppendUncertain.into());
                }
                if receipt.digest != digest(&p.history_id, &markdown) {
                    return Err(NotesError::AppendOperationMismatch.into());
                }
                receipt
            }
            None => {
                let target = self
                    .s
                    .responses
                    .selections
                    .lock()
                    .expect("selections")
                    .get(&p.selection)
                    .filter(|s| s.expires > (self.s.clock)())
                    .cloned()
                    .ok_or(NotesError::ResponseTargetChanged)?;
                let receipt = Receipt {
                    version: 1,
                    digest: digest(&p.history_id, &markdown),
                    request: p.clone(),
                    target,
                    phase: Phase::Pending,
                    retry_token: None,
                };
                self.store_response_receipt(receipt.clone()).await?;
                receipt
            }
        };
        // Lock order is strictly `op_lock -> path_lock` for edits and recovery.
        let path_lock = self.s.responses.path_lock(&receipt.target.path);
        let _path_lock = path_lock.lock_owned().await;
        self.refresh_selection(&mut receipt).await?;
        let disk = self
            .s
            .docs
            .read_disk(&self.key(&receipt.target.path), DocKind::Note)
            .await
            .map_err(docs_fail)?;
        receipt
            .target
            .validate(self, disk.rev.clone(), true)
            .await?;
        if receipt.target.file_ino.is_none()
            && let Some(date) = &receipt.target.date
        {
            // Bind before editing or refreshing. Neither a failed first attempt
            // nor a later retry may switch to a new file at this path.
            let created = disk.rev.is_none();
            let rev = match disk.rev {
                Some(rev) => rev,
                None => self
                    .create_daily_template(date, &receipt.target.path)
                    .await?
                    .ok_or_else(|| {
                        self.s.responses.invalidate_unbound_daily(&receipt.target);
                        NotesError::ResponseTargetChanged
                    })?,
            };
            self.s.responses.bind_daily(&receipt.target, &rev.ino);
            receipt.target.file_ino = Some(rev.ino);
            self.store_response_receipt(receipt.clone()).await?;
            if created {
                self.refresh(vec![receipt.target.path.clone()]).await?;
            }
        }
        let mark = marker(&receipt);
        let entry = crate::daily::plain_entry(&format!("{mark}\n{markdown}"));
        let path = receipt.target.path.clone();
        let guard = ResponseGuard {
            svc: self.clone(),
            receipt: Mutex::new(receipt),
        };
        let rev = self
            .edit_response_note(
                &path,
                |text| {
                    let text = text.unwrap_or("");
                    Ok(if text.contains(&mark) {
                        text.to_owned()
                    } else {
                        crate::daily::appended(text, &entry)
                    })
                },
                |_, disk| disk.contains(&mark),
                &guard,
            )
            .await?;
        Ok(ResponseNoteAppended::new(
            p.operation_id,
            Appended { path, rev },
        ))
    }
}
