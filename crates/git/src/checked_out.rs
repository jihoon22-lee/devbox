//! The files a new checkout would have at one literal name.

use crate::{
    GitError,
    run::{MAX_OUTPUT, git, git_bytes, output, resolve},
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
    check_filters(repo, &attributes, &paths).await?;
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

/// Ask under the very same attribute source as cat-file, before converting any blob.
/// An older Git rejecting that option fails the read before a driver can run.
async fn check_filters(repo: &Path, attributes: &str, paths: &[&str]) -> Result<(), GitError> {
    // check-attr, unlike ls-tree --full-tree, takes names relative to the working directory.
    let up = git(repo, &["rev-parse", "--show-cdup"]).await?;
    let root = repo.join(up.trim_end_matches('\n'));
    let (status, keys, _) = output(
        &root,
        &[
            "config",
            "--null",
            "--name-only",
            "--get-regexp",
            r"^filter\..*\.(process|smudge)$",
        ],
    )
    .await?;
    if !matches!(status, 0 | 1) {
        return Err(GitError::InvalidOutput);
    }
    // Even "unspecified" can be the name of a driver. Compare the answer with the
    // configured names, including those containing a dot, instead of guessing by spelling.
    let drivers = keys
        .split_terminator('\0')
        .map(|key| {
            let key = key.strip_prefix("filter.").ok_or(GitError::InvalidOutput)?;
            key.rsplit_once('.')
                .map(|(name, _)| name)
                .ok_or(GitError::InvalidOutput)
        })
        .collect::<Result<Vec<_>, _>>()?;
    for chunk in paths.chunks(128) {
        let mut args = vec![attributes, "check-attr", "-z", "filter", "--"];
        args.extend_from_slice(chunk);
        let out = git_bytes(&root, &args, MAX_OUTPUT).await?;
        let text = std::str::from_utf8(&out).map_err(|_| GitError::InvalidEncoding)?;
        let mut fields = text.split_terminator('\0');
        for path in chunk {
            if fields.next() != Some(*path) || fields.next() != Some("filter") {
                return Err(GitError::InvalidOutput);
            }
            let value = fields.next().ok_or(GitError::InvalidOutput)?;
            if drivers.contains(&value) {
                return Err(GitError::InvalidOutput);
            }
        }
        if fields.next().is_some() {
            return Err(GitError::InvalidOutput);
        }
    }
    Ok(())
}
