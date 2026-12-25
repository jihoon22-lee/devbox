//! The files a new checkout would have at one literal name.

use crate::{
    GitError,
    run::{MAX_OUTPUT, git_bytes, resolve},
};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedOut {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// A file or the contents of a directory, relative to the repository root. A missing
/// name is empty. Never interpret a link or a submodule as a missing file.
pub async fn checked_out(
    repo: &Path,
    base: &str,
    name: &str,
    max_files: usize,
    mut remaining: usize,
    max_file: usize,
) -> Result<Vec<CheckedOut>, GitError> {
    if name.contains(['\0', '\n']) || name.split('/').any(|s| matches!(s, "" | "." | "..")) {
        return Err(GitError::InvalidInput);
    }
    let oid = resolve(repo, base).await?;
    let list = git_bytes(
        repo,
        &["ls-tree", "--full-tree", "-rz", &oid, "--", name],
        MAX_OUTPUT,
    )
    .await?;
    if list.is_empty() {
        // ls-tree does not descend through links. Look at the way there too.
        let mut path = name;
        while let Some((parent, _)) = path.rsplit_once('/') {
            let entry = git_bytes(
                repo,
                &["ls-tree", "--full-tree", "-z", &oid, "--", parent],
                MAX_OUTPUT,
            )
            .await?;
            if entry.starts_with(b"120000 ") || entry.starts_with(b"160000 ") {
                return Err(GitError::InvalidOutput);
            }
            if !entry.is_empty() {
                break;
            }
            path = parent;
        }
        return Ok(Vec::new());
    }
    let list = std::str::from_utf8(&list).map_err(|_| GitError::InvalidEncoding)?;
    let paths = list
        .split_terminator('\0')
        .map(|entry| {
            let (header, path) = entry.split_once('\t').ok_or(GitError::InvalidOutput)?;
            if !(header.starts_with("100644 blob ") || header.starts_with("100755 blob ")) {
                return Err(GitError::InvalidOutput);
            }
            Ok(path)
        })
        .collect::<Result<Vec<_>, _>>()?;
    if paths.len() > max_files {
        return Err(GitError::LimitExceeded);
    }
    let mut files = Vec::with_capacity(paths.len());
    // Both the blob and the checkout attributes belong to this commit. Each filtered
    // blob has its own output bound, even when its length changes in conversion.
    let attributes = format!("--attr-source={oid}");
    for path in paths {
        let bytes = git_bytes(
            repo,
            &[
                &attributes,
                "cat-file",
                "--filters",
                &format!("{oid}:{path}"),
            ],
            remaining.min(max_file),
        )
        .await?;
        remaining -= bytes.len();
        files.push(CheckedOut {
            path: path.into(),
            bytes,
        });
    }
    Ok(files)
}
