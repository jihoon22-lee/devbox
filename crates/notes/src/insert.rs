//! `notes.insert`: a confirmed text goes into the note that was shown, once however often it is
//! asked for. While its receipt says `Attempted`, only the mark in the note file is an answer.
use crate::append_once::{AppendGuard, Intent, Settled, changed, digest, marker};
use crate::ops::NewNote;
use crate::response_append::Selection;
use crate::response_journal::{self, Phase, Receipt};
use crate::service::docs_fail;
use crate::vault::valid_note_path;
use crate::*;
use devbox_documents::{DiskRev, DocKind, DocumentsError};
use devbox_protocol::{Fail, Internal};
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::path::PathBuf;

/// What the receipt keeps of the request. It never has the text: receipts hold at most 16 KiB,
/// and a note's text does not belong in the data folder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InsertIntent {
    #[serde(default)]
    pub vault: String,
    pub target: InsertTarget,
    pub digest: String,
    pub operation_id: String,
}
impl Intent for InsertIntent {
    const MARK: &'static str = "insert";
    const FOLDER: &'static str = "inserts";
    const KEEP_RESULT: bool = true;
    fn operation_id(&self) -> &str {
        &self.operation_id
    }
    fn valid(&self) -> bool {
        true // The target is looked at in the vault, when no earlier attempt is the answer.
    }
    fn agreed(&self, now: Option<&DiskRev>) -> bool {
        match &self.target {
            InsertTarget::Existing { rev, .. } => now.is_some_and(|now| now.same_content(rev)),
            InsertTarget::New { .. } => true,
        }
    }
}
impl From<ResponseNoteAppended> for InsertedNote {
    fn from(done: ResponseNoteAppended) -> Self {
        Self {
            path: done.path,
            rev: done.rev,
            operation_id: done.operation_id,
        }
    }
}

/// `text` with `entry` at its end, below one blank line. A block of HTML that ends the note would
/// take in the line under it.
fn with_entry(text: &str, entry: &str) -> String {
    if text.is_empty() {
        return entry.to_owned();
    }
    let (lines, end) = match text.strip_suffix('\n') {
        Some(lines) => (lines, ""),
        None => (text, "\n"),
    };
    let last = lines.rsplit('\n').next().unwrap_or(lines);
    // Any other space is a letter to Markdown.
    let blank = last.trim_matches([' ', '\t']).is_empty();
    let gap = if blank { "" } else { "\n" };
    format!("{text}{end}{gap}{entry}")
}

/// The file layer and the shared code have more than one name for a note that is not there as it
/// was shown.
fn moved(error: Fail<NotesError>) -> Fail<NotesError> {
    match error {
        Fail::Domain(
            NotesError::ResponseTargetChanged
            | NotesError::NotFound
            | NotesError::OutOfVault
            | NotesError::InvalidInput,
        ) => NotesError::InsertTargetChanged.into(),
        error => error,
    }
}

/// The cause itself is free text that may name a place, so only what failed is logged: the `write`
/// (or finding it again), the `refresh` of the index after it, or reading the `receipt`.
fn internal_error(kind: &str, error: &str) {
    tracing::warn!(kind, error, "a note insert met an internal error");
}

pub(crate) fn vault_key(root: &std::path::Path, dev: u64, ino: u64) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(dev.to_le_bytes());
    hash.update(ino.to_le_bytes());
    hash.update(root.as_os_str().as_encoded_bytes());
    format!("{:x}", hash.finalize())
}

impl NotesService {
    pub async fn insert_vault(&self) -> R<String> {
        let (root, dev, ino) = self
            .vault_identity()
            .await
            .map_err(|_| NotesError::InsertVaultChanged)?;
        Ok(vault_key(&root, dev, ino))
    }

    pub(crate) fn insert_dir(&self) -> PathBuf {
        self.s.rename_dir.join(InsertIntent::FOLDER)
    }

    /// `allowed` looks at the text with what only the caller knows. It is asked right before a
    /// write and not when an earlier attempt already is the answer.
    pub async fn insert<F: Future<Output = R<()>> + Send>(
        &self,
        p: InsertNote,
        allowed: impl Fn(InsertCandidate) -> F + Send + 'static,
    ) -> R<InsertedNote> {
        let target = serde_json::to_string(&p.target).internal("write insert target")?;
        let kind = p.target.kind();
        let intent = InsertIntent {
            digest: digest(&[&p.vault, &target, &p.text]),
            vault: p.vault,
            target: p.target,
            operation_id: p.operation_id,
        };
        let error = match self
            .insert_in_slot(intent.clone(), p.text, p.check_only, allowed)
            .await
        {
            Ok(done) => return Ok(done.into()),
            Err(error) => error,
        };
        // A window puts the text into its draft before it saves, so a refusal is not the last
        // word: no answer says "not written" while the receipt says that it was tried.
        let (answer, step) = match self.receipt_of(&intent).await {
            Ok(Some(receipt)) => match receipt.phase {
                Phase::Committed { result } => (Ok(result.into()), "refresh"),
                Phase::Attempted => (Err(NotesError::AppendUncertain.into()), "write"),
                Phase::Pending => return Err(error),
            },
            Err(Fail::Internal(_)) => {
                internal_error(kind, "receipt");
                return Err(NotesError::AppendUncertain.into());
            }
            Ok(None) | Err(Fail::Domain(_)) => return Err(error),
        };
        // The answer no longer tells this cause, so nobody else logs it.
        if matches!(error, Fail::Internal(_)) {
            internal_error(kind, step);
        }
        answer
    }
    async fn insert_in_slot<F: Future<Output = R<()>> + Send>(
        &self,
        intent: InsertIntent,
        text: String,
        check_only: bool,
        allowed: impl Fn(InsertCandidate) -> F + Send + 'static,
    ) -> R<ResponseNoteAppended> {
        let slots = self.s.responses.slots.clone();
        let slot = slots
            .try_acquire_owned()
            .map_err(|_| Fail::from(NotesError::Busy))?;
        let svc = self.clone();
        // It goes on when nobody waits for the answer any more.
        tokio::spawn(async move {
            let _slot = slot;
            svc.insert_once(intent, text, check_only, allowed).await
        })
        .await
        .internal("note insert worker")?
    }
    async fn insert_once<F: Future<Output = R<()>> + Send>(
        &self,
        intent: InsertIntent,
        text: String,
        check_only: bool,
        allowed: impl Fn(InsertCandidate) -> F + Send,
    ) -> R<ResponseNoteAppended> {
        let op_lock = self.s.responses.op_lock(&intent.operation_id);
        let _lock = op_lock.lock_owned().await;
        match self.settled_locked(&intent).await? {
            Settled::Done(done) => return Ok(done),
            Settled::New => {
                let dir = self.insert_dir();
                let id = intent.operation_id.clone();
                let saved =
                    tokio::task::spawn_blocking(move || response_journal::finished(&dir, &id))
                        .await
                        .ok()
                        .and_then(Result::ok)
                        .ok_or(NotesError::AppendUncertain)?;
                if let Some((digest, done)) = saved {
                    return if digest == intent.digest {
                        Ok(done)
                    } else {
                        Err(NotesError::AppendOperationMismatch.into())
                    };
                }
            }
            Settled::Pending => {}
        }
        if check_only {
            return Err(NotesError::AppendUncertain.into());
        }
        if self.insert_vault().await? != intent.vault {
            return Err(NotesError::InsertVaultChanged.into());
        }
        crate::insert_text::check(&text)?;
        let (path, rev) = match &intent.target {
            InsertTarget::Existing { path, .. } => {
                allowed(InsertCandidate {
                    path: path.clone(),
                    start: String::new(),
                })
                .await?;
                let done = self.insert_existing(&intent, path, &text).await;
                (path.clone(), done.map_err(moved)?)
            }
            InsertTarget::New {
                folder,
                title,
                template,
            } => {
                let new = self.new_note(folder, title, template.as_deref()).await?;
                self.insert_new(&intent, &new, &text, allowed).await?
            }
        };
        Ok(ResponseNoteAppended {
            path,
            rev,
            operation_id: intent.operation_id,
        })
    }

    async fn insert_existing(&self, intent: &InsertIntent, path: &str, text: &str) -> R<DiskRev> {
        if !valid_note_path(path) {
            return changed();
        }
        let path_lock = self.s.responses.path_lock(path);
        let _path_lock = path_lock.lock_owned().await;
        let disk = self.s.docs.read_disk(&self.key(path), DocKind::Note).await;
        let disk = disk.map_err(docs_fail)?;
        let Some(now) = disk.rev.filter(|now| intent.agreed(Some(now))) else {
            return changed();
        };
        let receipt = self
            .insert_receipt(intent, path, Some(now.ino.clone()))
            .await?;
        receipt.target.validate(self, Some(now), true).await?;
        let mark = marker(&receipt);
        let entry = daily::plain_entry(&format!("{mark}\n{text}"));
        let next = with_entry(disk.text.as_deref().unwrap_or(""), &entry);
        self.admit(&receipt, &next).await?;
        self.edit_note_once(
            path,
            |text| {
                let text = text.unwrap_or("");
                Ok(if text.contains(&mark) {
                    text.to_owned()
                } else {
                    with_entry(text, &entry)
                })
            },
            |_, disk| disk.contains(&mark),
            &AppendGuard::new(self.clone(), receipt),
        )
        .await
    }

    /// Never an empty note first: the file appears with the text in it.
    async fn insert_new<F: Future<Output = R<()>> + Send>(
        &self,
        intent: &InsertIntent,
        new: &NewNote,
        text: &str,
        allowed: impl Fn(InsertCandidate) -> F + Send,
    ) -> R<(String, DiskRev)> {
        let mut from = 1;
        loop {
            let (n, candidate) = self.free_candidate(new, from).await?;
            let path_lock = self.s.responses.path_lock(&candidate.path);
            let _path_lock = path_lock.lock_owned().await;
            allowed(candidate.clone()).await?;
            let InsertCandidate { path, start } = candidate;
            let receipt = self.insert_receipt(intent, &path, None).await?;
            let entry = daily::plain_entry(&format!("{}\n{text}", marker(&receipt)));
            let next = with_entry(&start, &entry);
            if from == 1 {
                self.admit(&receipt, &next).await?;
            }
            let target = receipt.target.clone();
            let guard = AppendGuard::new(self.clone(), receipt);
            let withdrawn = guard.start_write().await?;
            #[cfg(test)]
            if let Some(hook) = &self.s.responses.before_write {
                hook().await;
            }
            let (docs, key) = (&self.s.docs, self.key(&path));
            let vault = (target.root.as_path(), target.dev, target.ino);
            match docs.create_selected_note(&key, vault, &next).await {
                Ok(rev) => {
                    guard.retire_selections(Some(&rev));
                    guard.committed(rev.clone()).await?;
                    self.refresh(vec![path.clone()]).await?;
                    return Ok((path, rev));
                }
                // Refused before a file was made. Any other failure may have made it.
                Err(Fail::Domain(refused)) => {
                    guard.failed_write(withdrawn).await?;
                    if refused != DocumentsError::Exists {
                        return Err(docs_fail(refused.into()));
                    }
                    from = n + 1;
                }
                Err(e) => return Err(docs_fail(e)),
            }
        }
    }

    async fn insert_receipt(
        &self,
        intent: &InsertIntent,
        path: &str,
        file_ino: Option<String>,
    ) -> R<Receipt<InsertIntent>> {
        let target = Selection::of_file(self, path, file_ino)
            .await
            .map_err(moved)?;
        if vault_key(&target.root, target.dev, target.ino) != intent.vault {
            return Err(NotesError::InsertVaultChanged.into());
        }
        Ok(Receipt {
            version: 1,
            request: intent.clone(),
            target,
            digest: intent.digest.clone(),
            phase: Phase::Pending,
            retry_token: None,
        })
    }
    /// The last step that surely writes nothing. A folder that refuses the write itself would
    /// leave an attempt nobody can confirm.
    async fn admit(&self, receipt: &Receipt<InsertIntent>, next: &str) -> R<()> {
        self.store_receipt(receipt.clone()).await?;
        let target = &receipt.target;
        let key = self.key(&target.path);
        let vault = (target.root.as_path(), target.dev, target.ino);
        match self.s.docs.can_write(&key, vault, next).await {
            Ok(true) => Ok(()),
            Ok(false) => Err(NotesError::NotWritable.into()),
            Err(e) => Err(docs_fail(e)),
        }
    }
}

#[tokio::test]
async fn review_probe_refuses_a_vault_replaced_after_preview() {
    let n = crate::fixture::fixture(&[]).await;
    let intent = InsertIntent {
        vault: n.svc.insert_vault().await.expect("preview vault"),
        target: InsertTarget::New {
            folder: "ops".into(),
            title: "log".into(),
            template: None,
        },
        digest: digest(&["fixture"]),
        operation_id: uuid::Uuid::new_v4().simple().to_string(),
    };
    let receipt = n
        .svc
        .insert_receipt(&intent, "ops/log.md", None)
        .await
        .expect("selection");
    std::fs::rename(n.vault(), n.home.join("original")).expect("move chosen vault");
    std::fs::create_dir(n.vault()).expect("replacement vault");
    let result = n.svc.admit(&receipt, "private note\n").await;
    assert_eq!(crate::fixture::domain(result), NotesError::OutOfVault);
    assert_eq!(
        std::fs::read_dir(n.vault()).expect("replacement").count(),
        0
    );
}
