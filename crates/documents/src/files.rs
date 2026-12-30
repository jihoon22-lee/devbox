//! Lease-less operations other domains need besides text: byte reads and
//! exclusive byte creates (image attachments, rendering) and moves into or out of
//! `.trash/` (note delete and undo). All of them use the same scope resolution and
//! `O_NOFOLLOW` directory chain as text documents.
use crate::model::*;
use crate::scope::{in_trash, is_internal};
use crate::service::{DocumentsService, Located, blocking, sys_fail};
use crate::write::{Contents, encode_checked, write_checked};
use crate::{CODE_LIMIT, R, sys};
use devbox_protocol::Internal;
use rustix::fs::FileType;
use std::io::Read;

// No revision is returned for an attachment. A single extra byte bounds
// the work even when the file grows after the initial size check.
fn limited_bytes(file: impl Read, size: u64, limit: u64) -> R<Vec<u8>> {
    if size > limit {
        return Err(DocumentsError::TooLarge { limit }.into());
    }
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| sys_fail(e.into()))?;
    if bytes.len() as u64 > limit {
        return Err(DocumentsError::TooLarge { limit }.into());
    }
    Ok(bytes)
}

#[test]
fn growing_attachment_stops_at_one_byte_over_the_limit() {
    let mut input = std::io::Cursor::new([1; 64]);
    let result = limited_bytes(&mut input, 4, 4);
    assert!(matches!(
        result,
        Err(devbox_protocol::Fail::Domain(DocumentsError::TooLarge {
            limit: 4
        }))
    ));
    assert_eq!(input.position(), 5);
}

/// Who edits a document right now: the live lease and its latest unsaved journal
/// `(seq, text)`. A journal without a lease is a draft waiting for recovery.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditState {
    pub lease_id: Option<String>,
    pub journal: Option<(u64, String)>,
}

impl DocumentsService {
    /// Checks the exact holder's save encoding before a domain asks it to change its buffer.
    pub async fn validate_note_rewrite(&self, key: &DocKey, lease_id: &str, text: &str) -> R<()> {
        self.encoded_note_rewrite(key, lease_id, text)
            .await
            .map(drop)
    }

    /// Bytes the current lease would save, including the file's own line endings.
    pub async fn encoded_note_rewrite(
        &self,
        key: &DocKey,
        lease_id: &str,
        text: &str,
    ) -> R<(Vec<u8>, Option<DiskRev>)> {
        let _namespace = self.s.namespace.read().await;
        let (lease, _guard) = self.lock_lease(lease_id).await?;
        if lease.key != *key || lease.kind != DocKind::Note {
            return Err(DocumentsError::InvalidInput.into());
        }
        self.check_text(text, DocKind::Note)?;
        let max_wire = self.s.max_wire;
        let located = self.locate(key.clone(), false, false).await?;
        let text = text.to_owned();
        blocking(move || {
            let current = match located {
                Located::At(r) if r.key == lease.key => {
                    sys::read_note_at(&r.dir, &r.name).map_err(sys_fail)?
                }
                Located::Missing(k) if k == lease.key => None,
                _ => return Err(DocumentsError::Conflict { rev: None }.into()),
            };
            let bytes = encode_checked(
                &text,
                crate::NOTE_LIMIT,
                Some((lease.eol, lease.bom)),
                current.as_ref(),
                max_wire,
            )?;
            Ok((bytes, current.map(|file| file.rev)))
        })
        .await
    }

    /// Reads a regular file (a final symlink is followed only inside the roots).
    /// `Ok(None)` = absent; `too_large` when it exceeds `limit` bytes. The returned
    /// key is the resolved one, so callers can check which root it landed in.
    pub async fn read_bytes(&self, key: &DocKey, limit: u64) -> R<Option<(DocKey, Vec<u8>)>> {
        let _namespace = self.s.namespace.read().await;
        let Located::At(r) = self.locate(key.clone(), false, false).await? else {
            return Ok(None);
        };
        blocking(move || {
            let Some((file, size)) = sys::open_regular(&r.dir, &r.name).map_err(sys_fail)? else {
                return Ok(None);
            };
            Ok(Some((r.key.clone(), limited_bytes(file, size, limit)?)))
        })
        .await
    }

    /// Creates a new file with exactly `bytes` (`RENAME_NOREPLACE`); never replaces.
    pub async fn create_bytes(&self, key: &DocKey, bytes: &[u8]) -> R<DiskRev> {
        let _namespace = self.s.namespace.read().await;
        if bytes.len() as u64 > CODE_LIMIT {
            return Err(DocumentsError::TooLarge { limit: CODE_LIMIT }.into());
        }
        let Located::At(r) = self.locate(key.clone(), true, false).await? else {
            return Err(DocumentsError::NotFound.into());
        };
        let _guard = self.s.leases.lock(&r.key).await;
        let (s, bytes) = (self.s.clone(), bytes.to_vec());
        blocking(move || {
            write_checked(&s, &r, Contents::Bytes(&bytes), Expect::Absent, None, false)
        })
        .await
    }

    /// Lease-less CAS write for other domains (link rewriting, attachments,
    /// capture, daily notes). Line endings and BOM of an existing file are kept.
    pub async fn write_disk(
        &self,
        key: &DocKey,
        base: Option<DiskRev>,
        expect: Expect,
        text: &str,
    ) -> R<DiskRev> {
        self.write_disk_within(key, base, expect, text, CODE_LIMIT)
            .await
    }
    /// [`Self::write_disk`] refusing (`too_large`) when the bytes written, after
    /// the file's own line endings and BOM, would exceed `limit`.
    pub async fn write_disk_within(
        &self,
        key: &DocKey,
        base: Option<DiskRev>,
        expect: Expect,
        text: &str,
        limit: u64,
    ) -> R<DiskRev> {
        self.write_disk_checked(key, base.map(sys::WriteBase::Content), expect, text, limit)
            .await
    }

    /// Publish a complete new note in the selected vault, without resolving a link
    /// in any component of its name or opening an entry which already occupies it.
    pub async fn create_selected_note(
        &self,
        key: &DocKey,
        vault: (&std::path::Path, u64, u64),
        text: &str,
    ) -> R<DiskRev> {
        let _namespace = self.s.namespace.read().await;
        self.check_text(text, DocKind::Note)?;
        let scope = self.scope().await?;
        let _guard = self.s.leases.lock(key).await;
        let (s, key, text) = (self.s.clone(), key.clone(), text.to_owned());
        let (root, dev, ino) = (vault.0.to_owned(), vault.1, vault.2);
        blocking(move || {
            let bytes = encode_checked(&text, crate::NOTE_LIMIT, None, None, s.max_wire)?;
            let (dir, dir_path, name) = scope
                .selected_note_parent(&key, (&root, dev, ino), true)
                .map_err(crate::service::scope_fail)?;
            sys::atomic_replace(
                &dir,
                &dir_path,
                &name,
                &bytes,
                None,
                &s.ledger,
                &sys::Probe::default(),
            )
            .map_err(sys_fail)
        })
        .await
    }

    /// Replace only the selected note, even if a different file has equal bytes.
    pub async fn write_selected_note(&self, key: &DocKey, base: DiskRev, text: &str) -> R<DiskRev> {
        self.write_disk_checked(
            key,
            Some(sys::WriteBase::Selected(base)),
            Expect::Present,
            text,
            crate::NOTE_LIMIT,
        )
        .await
    }

    async fn write_disk_checked(
        &self,
        key: &DocKey,
        base: Option<sys::WriteBase>,
        expect: Expect,
        text: &str,
        limit: u64,
    ) -> R<DiskRev> {
        let _namespace = self.s.namespace.read().await;
        self.check_text(text, DocKind::Code)?;
        // A selected note must still exist at the selected path. Following a
        // move to the same inode or recreating its old folder is not a save.
        let selected = matches!(base, Some(sys::WriteBase::Selected(_)));
        let r = match self.locate(key.clone(), !selected, false).await? {
            Located::At(r) if !selected || r.key == *key => r,
            Located::Missing(_) if !selected => return Err(DocumentsError::NotFound.into()),
            _ => return Err(DocumentsError::Conflict { rev: None }.into()),
        };
        let _guard = self.s.leases.lock(&r.key).await;
        let (s, text) = (self.s.clone(), text.to_owned());
        blocking(move || {
            let contents = Contents::Text {
                text: &text,
                limit,
                lease_format: None,
            };
            write_checked(&s, &r, contents, expect, base, false)
        })
        .await
    }

    /// Whether the folder `key` goes into really takes `text` now. While that folder does not
    /// exist, the nearest one above it is asked, and nothing is created.
    pub async fn can_write(
        &self,
        key: &DocKey,
        vault: (&std::path::Path, u64, u64),
        text: &str,
    ) -> R<bool> {
        let _namespace = self.s.namespace.read().await;
        let scope = self.scope().await?;
        let (s, key, text) = (self.s.clone(), key.clone(), text.to_owned());
        let (root, dev, ino) = (vault.0.to_owned(), vault.1, vault.2);
        blocking(move || {
            let (dir, path, _) = scope
                .selected_note_parent(&key, (&root, dev, ino), false)
                .map_err(crate::service::scope_fail)?;
            sys::can_write(
                &dir,
                &path,
                text.as_bytes(),
                &s.ledger,
                &sys::Probe::default(),
            )
            .map_err(sys_fail)
        })
        .await
    }

    /// Moves a vault entry to `.trash/…`. Leases and journals stay on the old key:
    /// an open editor sees it like an external delete (conflict → save recreates),
    /// so unsaved edits are never moved under an internal key.
    pub async fn trash_entry(&self, from: &DocKey, to: &DocKey) -> R<DocKey> {
        if is_internal(&from.path) || !in_trash(&to.path) {
            return Err(DocumentsError::InvalidInput.into());
        }
        self.trash_move(from, to, false).await
    }
    /// [`Self::trash_entry`] for a regular file only (a folder is `invalid_input`).
    pub async fn trash_file(&self, from: &DocKey, to: &DocKey) -> R<DocKey> {
        if is_internal(&from.path) || !in_trash(&to.path) {
            return Err(DocumentsError::InvalidInput.into());
        }
        self.trash_move(from, to, true).await
    }
    /// Lease holder and unsaved journal of `key` (other domains decide whether a
    /// lease-less write would land behind an editor's back).
    pub async fn edit_state(&self, key: &DocKey) -> R<EditState> {
        let _namespace = self.s.namespace.read().await;
        let key = match self.locate(key.clone(), false, false).await? {
            Located::At(r) => r.key,
            Located::Missing(k) => k,
        };
        self.state_at(key).await
    }

    /// Never consult the journal of a file reached through an alias.
    pub async fn exact_note_state(&self, key: &DocKey) -> R<EditState> {
        let _namespace = self.s.namespace.read().await;
        let located = self.locate(key.clone(), false, true).await?;
        match located {
            Located::At(r) if r.key == *key && r.kind != Some(FileType::Symlink) => {}
            Located::Missing(k) if k == *key => {}
            _ => return Err(DocumentsError::OutOfScope.into()),
        }
        self.state_at(key.clone()).await
    }

    async fn state_at(&self, key: DocKey) -> R<EditState> {
        let lease_id = self.s.leases.holder(&key);
        let s = self.s.clone();
        let journal = blocking(move || s.journals.load(&key).internal("read document journal"))
            .await?
            .map(|j| (j.seq, j.text));
        Ok(EditState { lease_id, journal })
    }
    /// Moves a trashed regular file back to a free, non-internal key.
    pub async fn restore_entry(&self, from: &DocKey, to: &DocKey) -> R<DocKey> {
        if !in_trash(&from.path) || is_internal(&to.path) {
            return Err(DocumentsError::InvalidInput.into());
        }
        self.trash_move(from, to, true).await
    }
    async fn trash_move(&self, from: &DocKey, to: &DocKey, file_only: bool) -> R<DocKey> {
        let _namespace = self.s.namespace.write().await;
        if from.root != to.root {
            return Err(DocumentsError::InvalidInput.into());
        }
        let Located::At(src) = self.locate_with(from.clone(), false, true, true).await? else {
            return Err(DocumentsError::NotFound.into());
        };
        match src.kind {
            None => return Err(DocumentsError::NotFound.into()),
            Some(kind) if file_only && kind != FileType::RegularFile => {
                return Err(DocumentsError::InvalidInput.into());
            }
            Some(_) => {}
        }
        // Probe without creating folders, so a refused move leaves nothing behind.
        let probe = self.locate_with(to.clone(), false, true, true).await?;
        let probed = match &probe {
            Located::At(r) => &r.key,
            Located::Missing(k) => k,
        };
        if probed != to {
            return Err(DocumentsError::InvalidInput.into());
        }
        let Located::At(dst) = self.locate_with(to.clone(), true, true, true).await? else {
            return Err(DocumentsError::NotFound.into());
        };
        // Both sides must stay what was asked: a symlinked `.trash` (or target folder)
        // must not redirect the move somewhere else in the root.
        if src.key != *from
            || dst.key != *to
            || dst.key.path.starts_with(&format!("{}/", src.key.path))
        {
            return Err(DocumentsError::InvalidInput.into());
        }
        if dst.kind.is_some() {
            return Err(DocumentsError::Exists.into());
        }
        let (a, b) = (src.key.clone(), dst.key.clone());
        let (first, second) = if a < b { (&a, &b) } else { (&b, &a) };
        let _first = self.s.leases.lock(first).await;
        let _second = self.s.leases.lock(second).await;
        // A restore target may still be open in an editor (deleted, then undone): its
        // lease and journal stay valid because the restored bytes match its base rev.
        // NOREPLACE alone keeps anything that exists at the target.
        blocking(move || {
            sys::move_no_replace(&src.dir, &src.name, &dst.dir, &dst.name).map_err(sys_fail)?;
            Ok(dst.key.clone())
        })
        .await
    }
}
