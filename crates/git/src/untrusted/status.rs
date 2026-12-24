//! The list of changes: `status` porcelain v2 and the filtered files among them.

use super::{
    MAX_NAME_BYTES, UntrustedChange, UntrustedChanges, UntrustedStatus, command, command::View,
    relative,
};
use crate::GitError;
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::ControlFlow,
    os::unix::ffi::OsStrExt,
};

pub(super) async fn changes(
    view: &View,
    prefix: &[u8],
    limit: usize,
    mut bytes: usize,
) -> Result<UntrustedChanges, GitError> {
    let args = [
        "status",
        "--porcelain=v2",
        "-z",
        "--untracked-files=all",
        "--no-renames",
        "--ignore-submodules=dirty",
        "--",
        ".",
    ];
    let mut found = BTreeMap::new();
    let mut truncated = false;
    // Read to the end even past the limit: untracked entries come last and may replace a
    // deletion of the same path.
    view.records(&args, |record| {
        let Some((status, path)) = entry(record)? else {
            return Ok(ControlFlow::Continue(()));
        };
        // Porcelain names are relative to the repository root.
        let path = path
            .strip_prefix(prefix)
            .and_then(|path| std::str::from_utf8(path).ok());
        let repository =
            status == UntrustedStatus::Untracked && path.is_some_and(|path| path.ends_with('/'));
        let path = path.map(|path| match path.strip_suffix('/') {
            Some(folder) if repository => folder,
            _ => path,
        });
        match path.filter(|path| relative(path) && path.len() < MAX_NAME_BYTES) {
            Some(path) if found.contains_key(path) => {
                found.insert(path.to_owned(), (status, repository));
            }
            Some(path) if found.len() < limit && path.len() <= bytes => {
                bytes -= path.len();
                found.insert(path.to_owned(), (status, repository));
            }
            _ => truncated = true,
        }
        Ok(ControlFlow::Continue(()))
    })
    .await?;
    let filtered = filtered(view, found.keys()).await?;
    let items = found
        .into_iter()
        .map(|(path, (status, repository))| UntrustedChange {
            filtered: filtered.contains(path.as_bytes()),
            path,
            status,
            repository,
        })
        .collect();
    Ok(UntrustedChanges { items, truncated })
}

/// The state and root-relative path of one porcelain v2 record; `None` for a header.
fn entry(record: &[u8]) -> Result<Option<(UntrustedStatus, &[u8])>, GitError> {
    // The path is the last field, after this many others, and may hold spaces.
    let fields = match record.first() {
        Some(b'#') => return Ok(None),
        Some(b'?') => 1,
        Some(b'1') => 8,
        Some(b'u') => 10,
        _ => return Err(GitError::InvalidOutput),
    };
    let mut parts = record.splitn(fields + 1, |byte| *byte == b' ');
    let kind = parts.next();
    let xy = parts.next().ok_or(GitError::InvalidOutput)?;
    let (status, path) = if kind == Some(b"?") {
        (UntrustedStatus::Untracked, xy)
    } else {
        let status = match (kind, xy) {
            (Some(b"u"), _) => UntrustedStatus::Conflicted,
            (_, [b'A', worktree]) if *worktree != b'D' => UntrustedStatus::Added,
            // Marked with `git add -N`: nothing of it is in the index yet.
            (_, [b'.', b'A']) => UntrustedStatus::Added,
            (_, [b'D', _] | [_, b'D']) => UntrustedStatus::Deleted,
            _ => UntrustedStatus::Modified,
        };
        let path = parts.nth(fields - 2).ok_or(GitError::InvalidOutput)?;
        (status, path)
    };
    Ok(Some((status, path)))
}

/// Names per `check-attr`: its answer repeats each name beside the attribute's value, at most an
/// attribute line of 2,048 bytes, so one answer for all names could pass the output limit.
const ASKED_AT_ONCE: usize = 500;

/// The paths whose `filter` attribute names a configured filter. Asking runs no filter.
async fn filtered(
    view: &View,
    paths: impl Iterator<Item = &String>,
) -> Result<BTreeSet<Vec<u8>>, GitError> {
    let mut marked = BTreeSet::new();
    if view.filters.is_empty() {
        return Ok(marked);
    }
    let paths: Vec<_> = paths.collect();
    let args = ["check-attr", "-z", "--stdin", "filter"];
    for asked in paths.chunks(ASKED_AT_ONCE) {
        let mut input = Vec::new();
        for path in asked {
            input.extend_from_slice(path.as_bytes());
            input.push(0);
        }
        let (code, out, err) = view.run(&args, Some(&input)).await?;
        if code != 0 {
            return Err(command::failed("check-attr", &err));
        }
        // Triples of path, attribute and value; the value is empty for a filter without a name.
        let mut fields = out.split(|byte| *byte == 0);
        while let (Some(path), Some(_), Some(value)) = (fields.next(), fields.next(), fields.next())
        {
            if view.filters.iter().any(|name| name.as_bytes() == value) {
                marked.insert(path.to_vec());
            }
        }
    }
    Ok(marked)
}
