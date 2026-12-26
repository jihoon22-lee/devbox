//! Select the encoding from the same file snapshot used for the compare-and-swap.
use crate::scope::Resolved;
use crate::service::{Shared, sys_fail};
use crate::sys::{self, DiskFile};
use crate::{DiskRev, DocumentsError, Eol, Expect, R};

pub(crate) enum Contents<'a> {
    Bytes(&'a [u8]),
    Text {
        text: &'a str,
        limit: u64,
        lease_format: Option<(Eol, bool)>,
    },
}

pub(crate) fn encode_checked(
    text: &str,
    limit: u64,
    lease_format: Option<(Eol, bool)>,
    current: Option<&DiskFile>,
    max_wire: usize,
) -> R<Vec<u8>> {
    // A new file, explicit recreation or explicit replacement of unreadable data
    // may have no readable base. Preserve the caller's previous format then.
    let fallback = lease_format.unwrap_or((Eol::Lf, false));
    let (eol, bom) = current
        .map(|file| sys::classify(file, max_wire))
        .and_then(|base| {
            let raw = base.text?;
            Some((
                if raw.contains('\n') {
                    base.eol
                } else {
                    fallback.0
                },
                base.bom,
            ))
        })
        .unwrap_or(fallback);
    let bytes = sys::encode_text(text, eol, bom);
    if bytes.len() as u64 > limit {
        return Err(DocumentsError::TooLarge { limit }.into());
    }
    Ok(bytes)
}

/// CAS check and publish under the caller's document lock.
pub(crate) fn write_checked(
    s: &Shared,
    r: &Resolved,
    contents: Contents<'_>,
    expect: Expect,
    base: Option<sys::WriteBase>,
    stop: bool,
) -> R<DiskRev> {
    let read_limit = match contents {
        Contents::Bytes(_) => 0,
        Contents::Text {
            limit,
            lease_format: Some(_),
            ..
        } => limit,
        // The output limit can be much smaller than the file being shortened.
        Contents::Text { .. } => crate::CODE_LIMIT,
    };
    // An exclusive create needs only an existence check. RENAME_NOREPLACE
    // arbitrates a race after resolution, without opening the other entry.
    let current = match (expect, &base) {
        (Expect::Absent, _) if r.kind.is_some() => return Err(DocumentsError::Exists.into()),
        (Expect::Absent, _) => None,
        (Expect::Present, Some(base)) => match base.read(&r.dir, &r.name, read_limit) {
            // A note-sized lease base cannot match a larger replacement. The
            // editor needs a conflict, but proving one needs no hash of that file.
            Err(sys::SysError::NoteTooLarge)
                if matches!(
                    contents,
                    Contents::Text {
                        lease_format: Some(_),
                        ..
                    }
                ) =>
            {
                return Err(DocumentsError::Conflict { rev: None }.into());
            }
            other => other.map_err(sys_fail)?,
        },
        (Expect::Present, None) => sys::read_at(&r.dir, &r.name, read_limit).map_err(sys_fail)?,
    };
    let base = match (expect, current.as_ref()) {
        (Expect::Absent, _) => None,
        (Expect::Present, None) => return Err(DocumentsError::Conflict { rev: None }.into()),
        (Expect::Present, Some(cur)) => match base {
            Some(base) if base.matches(&cur.rev) => Some(base),
            _ => {
                return Err(DocumentsError::Conflict {
                    rev: Some(cur.rev.clone()),
                }
                .into());
            }
        },
    };
    let encoded;
    let bytes = match contents {
        Contents::Bytes(bytes) => bytes,
        Contents::Text {
            text,
            limit,
            lease_format,
        } => {
            encoded = encode_checked(text, limit, lease_format, current.as_ref(), s.max_wire)?;
            &encoded
        }
    };
    sys::atomic_replace(
        &r.dir,
        &r.dir_path,
        &r.name,
        bytes,
        base,
        &s.ledger,
        &sys::Probe {
            stop_after_tmp: stop,
            after_exchange: None,
            after_undo: None,
        },
    )
    .map_err(sys_fail)
}
