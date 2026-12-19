//! Map a run's byte positions through a whole-line tail rotation. A copied
//! marker, an unrelated inode or a mismatching retained record is a new file.
use devbox_core::run_log::LogLayout;
use std::{
    fs::{File, Metadata},
    io,
    os::unix::fs::{FileExt, MetadataExt},
};

pub(super) struct Resume {
    pub notice: Vec<u8>,
    pub offset: u64,
    pub keep_fragment: bool,
}

/// The old descriptor remains readable after rename. The caller drains its
/// chunk and all unread writes before switching to the verified continuation.
pub(super) fn resume(
    old: &File,
    offset: u64,
    new: &File,
    meta: &Metadata,
) -> io::Result<Option<Resume>> {
    let before = old.metadata()?;
    if before.dev() != meta.dev() || before.ino() == meta.ino() || before.len() < offset {
        return Ok(None);
    }
    let valid = |ts: &str| chrono::DateTime::parse_from_rfc3339(ts).is_ok();
    let next = LogLayout::read(new, meta, valid)?;
    if next.notice_len == 0 {
        return Ok(None);
    }
    let prev = LogLayout::read(old, &before, valid)?;
    let end = prev.position(before.len());
    let cut = next.rotation.start;
    if prev.rotation.origin != next.rotation.origin
        || cut < prev.rotation.start
        || next.rotation.end < end
    {
        return Ok(None);
    }

    // After several coalesced rotations the overlap can be shorter than the
    // retained tail. Only skip bytes also present on the reader's old inode.
    let overlap = end.saturating_sub(cut);
    let copy_start = before.len() - overlap;
    if overlap > super::MAX_DISCARD_LINE as u64
        || !matches_at(old, copy_start, new, next.data_offset, overlap)?
    {
        return Ok(None);
    }
    let mut offset = next.data_offset + overlap;
    if let Some(pos) = next.rotation.attempt {
        if pos >= end {
            // A new invocation started while this reader was behind.
            offset = next.notice_len;
        } else {
            let old_pos = if prev.rotation.attempt == Some(pos) {
                prev.notice_len
            } else if pos >= prev.rotation.start {
                prev.data_offset + (pos - prev.rotation.start)
            } else {
                return Ok(None);
            };
            let length = next.data_offset - next.notice_len;
            if length > copy_start.saturating_sub(old_pos)
                || !matches_at(old, old_pos, new, next.notice_len, length)?
            {
                return Ok(None);
            }
        }
    }
    let mut notice = vec![0; next.notice_len as usize];
    new.read_exact_at(&mut notice, 0)?;
    Ok(Some(Resume {
        notice,
        offset,
        keep_fragment: overlap > 0,
    }))
}

fn matches_at(old: &File, start: u64, new: &File, dest: u64, len: u64) -> io::Result<bool> {
    if len == 0 {
        return Ok(true);
    }
    if start > 0 {
        let mut previous = [0];
        old.read_exact_at(&mut previous, start - 1)?;
        if previous != [b'\n'] {
            return Ok(false);
        }
    }
    let mut a = [0; 16 * 1024];
    let mut b = [0; 16 * 1024];
    let mut n = 0;
    while n < len {
        let size = (len - n).min(a.len() as u64) as usize;
        old.read_exact_at(&mut a[..size], start + n)?;
        new.read_exact_at(&mut b[..size], dest + n)?;
        if a[..size] != b[..size] {
            return Ok(false);
        }
        n += size as u64;
    }
    Ok(true)
}
