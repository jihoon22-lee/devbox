//! The files a new checkout would have at one literal name.

use super::{UntrustedError, UntrustedFolder, line};
use crate::{GitError, run::MAX_OUTPUT};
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
    remaining: usize,
    max_file: usize,
) -> Result<Vec<CheckedOut>, GitError> {
    Checkout::open(repo, base)
        .await?
        .read(name, max_files, remaining, max_file)
        .await
}

/// One directory descriptor, sanitized Git environment and commit for the whole set.
pub struct Checkout {
    folder: UntrustedFolder,
    oid: String,
}

async fn open_folder(repo: &Path) -> Result<UntrustedFolder, GitError> {
    let dir = std::fs::File::open(repo).map_err(|_| GitError::NotRepo)?;
    UntrustedFolder::open(dir)
        .await
        .map_err(|error| match error {
            UntrustedError::Git(error) => error,
            UntrustedError::OldGit | UntrustedError::Outside => GitError::InvalidOutput,
        })?
        .ok_or(GitError::NotRepo)
}

fn object_id(out: Vec<u8>) -> Result<String, GitError> {
    let id = line(out)?;
    if !matches!(id.len(), 40 | 64) || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(GitError::InvalidOutput);
    }
    Ok(id)
}

/// An existing local branch, even when there are no settings files to read.
pub async fn branch_commit(repo: &Path, branch: &str) -> Result<String, GitError> {
    if branch.is_empty() || branch.contains('\0') {
        return Err(GitError::InvalidInput);
    }
    let folder = open_folder(repo).await?;
    let reference = format!("refs/heads/{branch}");
    object_id(
        folder
            .view
            .bytes(&["show-ref", "--verify", "--hash", &reference], 128)
            .await?,
    )
}

impl Checkout {
    pub async fn open(repo: &Path, base: &str) -> Result<Self, GitError> {
        if base.is_empty() || base.starts_with('-') || base.contains('\0') {
            return Err(GitError::InvalidInput);
        }
        let folder = open_folder(repo).await?;
        let revision = format!("{base}^{{commit}}");
        let args = ["rev-parse", "--verify", "--end-of-options", &revision];
        let oid = object_id(folder.view.bytes(&args, 128).await?)?;
        Ok(Self { folder, oid })
    }

    pub async fn read(
        &self,
        name: &str,
        max_files: usize,
        mut remaining: usize,
        max_file: usize,
    ) -> Result<Vec<CheckedOut>, GitError> {
        if name.contains(['\0', '\n']) || name.split('/').any(|s| matches!(s, "" | "." | "..")) {
            return Err(GitError::InvalidInput);
        }
        let oid = &self.oid;
        let view = &self.folder.view;
        let list = view
            .bytes(
                &["ls-tree", "--full-tree", "-rz", oid, "--", name],
                MAX_OUTPUT,
            )
            .await?;
        if list.is_empty() {
            // ls-tree does not descend through links. Look at the way there too.
            let mut path = name;
            while let Some((parent, _)) = path.rsplit_once('/') {
                let entry = view
                    .bytes(
                        &["ls-tree", "--full-tree", "-z", oid, "--", parent],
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
        check_filters(&self.folder, &attributes, &paths).await?;
        for path in paths {
            let bytes = view
                .bytes(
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
}
/// Ask under the very same attribute source as cat-file, before converting any blob.
/// An older Git rejecting that option fails the read before a driver can run.
async fn check_filters(
    folder: &UntrustedFolder,
    attributes: &str,
    paths: &[&str],
) -> Result<(), GitError> {
    // check-attr, unlike ls-tree --full-tree, takes names relative to the working directory.
    let up = "../".repeat(folder.prefix.iter().filter(|&&b| b == b'/').count());
    let root = if up.is_empty() { "." } else { &up };
    for chunk in paths.chunks(128) {
        let mut args = vec!["-C", root, attributes, "check-attr", "-z", "filter", "--"];
        args.extend_from_slice(chunk);
        let out = folder.view.bytes(&args, MAX_OUTPUT).await?;
        let text = std::str::from_utf8(&out).map_err(|_| GitError::InvalidEncoding)?;
        let mut fields = text.split_terminator('\0');
        for path in chunk {
            if fields.next() != Some(*path) || fields.next() != Some("filter") {
                return Err(GitError::InvalidOutput);
            }
            let value = fields.next().ok_or(GitError::InvalidOutput)?;
            if folder.view.filters.iter().any(|driver| driver == value) {
                return Err(GitError::InvalidOutput);
            }
        }
        if fields.next().is_some() {
            return Err(GitError::InvalidOutput);
        }
    }
    Ok(())
}
