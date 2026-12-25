//! A database row or definition is addressed by its actual path in the vault.
//! A link, including a link into the same vault, cannot stand for that file.
use crate::model::*;
use crate::scope::ScopeError;
use crate::service::{DocumentsService, blocking, scope_fail, sys_fail};
use crate::write::{Contents, write_checked};
use crate::{NOTE_LIMIT, R, sys};

impl DocumentsService {
    pub async fn read_exact_note(&self, key: &DocKey) -> R<(DiskDocument, Eol)> {
        let _namespace = self.s.namespace.read().await;
        let scope = self.scope().await?;
        let key = key.clone();
        let max_wire = self.s.max_wire;
        blocking(move || {
            let file = match scope.resolve_exact(&key, false) {
                Ok(r) => sys::read_note_at(&r.dir, &r.name).map_err(sys_fail)?,
                Err(ScopeError::Missing(_)) => None,
                Err(error) => return Err(scope_fail(error)),
            };
            let content = file.as_ref().map(|file| sys::classify(file, max_wire));
            let eol = content.as_ref().map_or(Eol::Lf, |c| c.eol);
            let read_only = content
                .as_ref()
                .and_then(|c| c.read_only)
                .map(|reason| ReadOnly { reason });
            Ok((
                DiskDocument {
                    key,
                    rev: file.map(|file| file.rev),
                    text: content.and_then(|c| c.text),
                    read_only,
                },
                eol,
            ))
        })
        .await
    }

    /// None means exclusive creation, including when the final entry is a dangling link.
    pub async fn write_exact_note(
        &self,
        key: &DocKey,
        base: Option<DiskRev>,
        text: &str,
    ) -> R<DiskRev> {
        let _namespace = self.s.namespace.read().await;
        self.check_text(text, DocKind::Note)?;
        let scope = self.scope().await?;
        let key = key.clone();
        let create = base.is_none();
        let r = blocking(move || scope.resolve_exact(&key, create).map_err(scope_fail)).await?;
        let _guard = self.s.leases.lock(&r.key).await;
        let (s, text) = (self.s.clone(), text.to_owned());
        blocking(move || {
            let contents = Contents::Text {
                text: &text,
                limit: NOTE_LIMIT,
                lease_format: None,
            };
            let expect = if create {
                Expect::Absent
            } else {
                Expect::Present
            };
            write_checked(
                &s,
                &r,
                contents,
                expect,
                base.map(sys::WriteBase::Note),
                false,
            )
        })
        .await
    }
}
