//! The text of one regular file, or why there is none.
use crate::root::{Private, Root, check};
use crate::{FolderFile, FoldersError, Result};
use devbox_documents::{CODE_LIMIT, MAX_WIRE_TEXT, classify_bytes};
use devbox_protocol::Fail;
use rustix::fs::{FileType, OFlags, fstat};
use std::fs::File;
use std::io::{ErrorKind, Read};

pub(crate) fn file(root: &Root, private: &Private, path: &str) -> Result<FolderFile> {
    if path.is_empty() {
        return Err(FoldersError::InvalidInput.into());
    }
    check(root, private, path)?;
    // Opening a FIFO must not wait for its other end.
    let fd = root.below(path, OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY)?;
    let stat = fstat(&fd).map_err(|e| Fail::Internal(format!("stat a viewed file: {e}")))?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
        return Err(FoldersError::EntryNotFound.into());
    }
    let mut size = stat.st_size as u64;
    let mut bytes = None;
    if size <= CODE_LIMIT {
        // The size may be wrong (`/proc`) or grow meanwhile, so the read has its own end.
        let mut read = Vec::new();
        File::from(fd)
            .take(CODE_LIMIT + 1)
            .read_to_end(&mut read)
            .map_err(|error| match error.kind() {
                ErrorKind::PermissionDenied => FoldersError::NoPermission.into(),
                ErrorKind::WouldBlock | ErrorKind::InvalidInput => {
                    FoldersError::EntryNotFound.into()
                }
                _ => Fail::Internal(format!("read a viewed file: {error}")),
            })?;
        size = size.max(read.len() as u64);
        bytes = (read.len() as u64 <= CODE_LIMIT).then_some(read);
    }
    let content = classify_bytes(bytes.as_deref(), MAX_WIRE_TEXT);
    Ok(FolderFile {
        text: content.text,
        size,
        unreadable: content.read_only,
    })
}
