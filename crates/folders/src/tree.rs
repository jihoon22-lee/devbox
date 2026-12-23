//! One page of a folder's names, as `files.tree` pages a project's.
use crate::root::{Private, Root, check, is_git};
use crate::{FolderCursor, FolderEntry, FolderTree, FolderTreeQuery, FoldersError, Result};
use devbox_documents::EntryKind;
use devbox_protocol::{Fail, Internal};
use rustix::fs::{AtFlags, Dir, FileType, OFlags, statat};
use rustix::io::Errno;
use sha2::{Digest, Sha256};

const PAGE: usize = 256;
const MAX_ENTRIES: usize = 20_000;

pub(crate) fn list(root: &Root, private: &Private, query: FolderTreeQuery) -> Result<FolderTree> {
    check(root, private, &query.dir)?;
    let folder = root.below(&query.dir, OFlags::RDONLY | OFlags::DIRECTORY)?;
    let at = root.path.join(&query.dir);
    let (mut entries, mut versions, mut scanned) = (Vec::new(), Vec::new(), 0);
    // Reading a folder's names asks for the right to search it too.
    let rows = Dir::read_from(&folder).map_err(|error| match error {
        Errno::ACCESS => FoldersError::NoPermission.into(),
        error => Fail::Internal(format!("read a viewed folder: {error}")),
    })?;
    for row in rows {
        let row = row.internal("read a viewed entry")?;
        let name = row.file_name();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        scanned += 1;
        if scanned > MAX_ENTRIES {
            return Err(FoldersError::LimitExceeded.into());
        }
        let Ok(name) = name.to_str() else {
            continue;
        };
        if is_git(name)
            || (!query.show_hidden && name.starts_with('.'))
            || private.named(&at.join(name))
        {
            continue;
        }
        let stat = match statat(&folder, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) => stat,
            // Without the right to search the folder nothing in it can be told apart.
            Err(Errno::ACCESS) => return Err(FoldersError::NoPermission.into()),
            Err(_) => continue,
        };
        if private.is(stat.st_dev, stat.st_ino) {
            continue;
        }
        let kind = match FileType::from_raw_mode(stat.st_mode) {
            FileType::RegularFile => EntryKind::File,
            FileType::Directory => EntryKind::Directory,
            FileType::Symlink => EntryKind::Symlink,
            _ => continue,
        };
        versions.push(format!(
            "{name}\0{}:{}:{}:{}",
            stat.st_ino, stat.st_mode, stat.st_mtime, stat.st_mtime_nsec
        ));
        entries.push(FolderEntry {
            name: name.into(),
            kind,
        });
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    versions.sort();
    let rev = format!(
        "{:x}",
        Sha256::digest(format!("{}\0{}", query.dir, versions.join("\n")))
    );
    let start = match query.cursor {
        Some(cursor) if cursor.rev != rev => return Err(FoldersError::StateChanged.into()),
        Some(cursor) => entries.partition_point(|e| e.name <= cursor.after),
        None => 0,
    };
    let more = entries.len() > start + PAGE;
    let page: Vec<_> = entries.into_iter().skip(start).take(PAGE).collect();
    let next_cursor = page.last().filter(|_| more).map(|e| FolderCursor {
        after: e.name.clone(),
        rev,
    });
    Ok(FolderTree {
        entries: page,
        next_cursor,
    })
}
