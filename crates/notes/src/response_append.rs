//! Selected vault authority and replay-safe response appends, using the normal CAS/rewrite path.
use crate::append_once::{AppendGuard, Intent, Settled, changed, digest, marker};
use crate::response_journal::{self, Phase, Receipt};
use crate::service::docs_fail;
use crate::*;
use devbox_documents::{DiskRev, DocKind};
use devbox_protocol::{Fail, Internal};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};

pub(crate) const RESPONSE_LIMIT: usize = 1024 * 1024 + 16 * 1024;
const SELECTION_TTL: u64 = 10 * 60 * 1000;
const MAX_SELECTIONS: usize = 256;
pub(crate) struct Responses {
    selections: Mutex<HashMap<String, Selection>>,
    pub(crate) op_locks: Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>,
    pub(crate) path_locks: Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>,
    pub(crate) slots: Arc<tokio::sync::Semaphore>,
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
impl Responses {
    /// After losing the exclusive create, none of the unbound reservations
    /// for this daily note can identify the winner. Their Pending receipts
    /// remain replay-protected and refresh_selection will require re-selection.
    fn invalidate_unbound_daily(&self, target: &Selection) {
        self.selections
            .lock()
            .expect("selections")
            .retain(|_, s| s.file_ino.is_some() || !s.same_target(target));
    }
    /// Only a successful daemon CAS proves the inode transition. A marker found
    /// on disk or an editor ACK does not authorize following a replacement.
    pub(crate) fn retire(&self, target: &Selection, direct: Option<&DiskRev>, now: u64) {
        let mut selections = self.selections.lock().expect("selections");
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
    /// Forgets the reservations for the file that a confirmed write replaced.
    pub(crate) fn drop_replaced(&self, target: &Selection) {
        self.selections
            .lock()
            .expect("selections")
            .retain(|_, s| !s.same_path(target) || s.file_ino != target.file_ino);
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
    pub(crate) target: ResponseNoteTarget,
    pub(crate) root: PathBuf,
    pub(crate) dev: u64,
    pub(crate) ino: u64,
    pub(super) file_ino: Option<String>,
    date: Option<String>,
    expires: u64,
}
impl Selection {
    fn is_daily(&self) -> bool {
        self.target == ResponseNoteTarget::Daily
    }
    fn same_target(&self, other: &Self) -> bool {
        self.target == other.target && self.date == other.date && self.same_path(other)
    }
    /// The proof for a write that reserved nothing before. `file_ino` is `None` for a note that
    /// is still to be made.
    pub(crate) async fn of_file(
        svc: &NotesService,
        path: &str,
        file_ino: Option<String>,
    ) -> R<Self> {
        let (root, dev, ino) = svc.vault_identity().await?;
        Ok(Self {
            path: path.into(),
            target: ResponseNoteTarget::Existing { path: path.into() },
            root,
            dev,
            ino,
            file_ino,
            date: None,
            expires: 0,
        })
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
}

impl NotesService {
    pub(crate) fn response_dir(&self) -> PathBuf {
        self.s.rename_dir.join(AppendResponseNote::FOLDER)
    }
    pub(crate) async fn vault_identity(&self) -> R<(PathBuf, u64, u64)> {
        let vault = self.vault().to_path_buf();
        tokio::task::spawn_blocking(move || {
            let root = std::fs::canonicalize(&vault)
                .map_err(|_| Fail::from(NotesError::ResponseTargetChanged))?;
            let meta = std::fs::metadata(&root)
                .map_err(|_| Fail::from(NotesError::ResponseTargetChanged))?;
            Ok((root, meta.dev(), meta.ino()))
        })
        .await
        .internal("inspect note vault")?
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
                self.store_receipt(receipt.clone()).await?;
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
        let (root, dev, ino) = self.vault_identity().await?;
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
        Ok(match self.settled(p).await? {
            Settled::Done(result) => Some(result),
            Settled::New | Settled::Pending => None,
        })
    }
    pub async fn append_response(
        &self,
        p: AppendResponseNote,
        markdown: String,
    ) -> R<ResponseNoteAppended> {
        if markdown.is_empty()
            || markdown.len() > RESPONSE_LIMIT
            || markdown.contains('\0')
            || !p.valid()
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
        let mut receipt = match self.receipt_of(&p).await? {
            Some(receipt) => {
                if let Phase::Committed { result } = &receipt.phase {
                    return Ok(result.clone());
                }
                if matches!(receipt.phase, Phase::Attempted) {
                    return Err(NotesError::AppendUncertain.into());
                }
                if receipt.digest != digest(&[&p.history_id, &markdown]) {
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
                    digest: digest(&[&p.history_id, &markdown]),
                    request: p.clone(),
                    target,
                    phase: Phase::Pending,
                    retry_token: None,
                };
                self.store_receipt(receipt.clone()).await?;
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
            self.store_receipt(receipt.clone()).await?;
            if created {
                self.refresh(vec![receipt.target.path.clone()]).await?;
            }
        }
        let mark = marker(&receipt);
        let entry = crate::daily::plain_entry(&format!("{mark}\n{markdown}"));
        let path = receipt.target.path.clone();
        let guard = AppendGuard::new(self.clone(), receipt);
        let rev = self
            .edit_note_once(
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
