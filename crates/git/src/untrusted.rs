//! The only way Devbox reads a folder nobody has trusted. A repository can carry commands in its
//! configuration, attributes and hooks, and ordinary read commands run them; the commands, the
//! environment and the options here were each shown to matter against such repositories. Add no
//! other Git command here without the same proof.

mod command;
mod status;

use crate::{GitError, run::PATCH_DIFF};
use command::View;
use std::{collections::BTreeSet, ffi::OsString, ops::ControlFlow, os::unix::ffi::OsStringExt};

const CONFIG_KEYS: &str =
    r"^(filter\..*|extensions\.partialclone|remote\..*\.(promisor|partialclonefilter))$";
const MAX_FILTERS: usize = 200;
const PATCH_LIMIT: usize = 1024 * 1024;

/// An opened work tree. It keeps the folder's descriptor and what `open` read from it, so it is
/// opened anew for each request rather than kept.
pub struct UntrustedFolder {
    view: View,
    /// The opened folder below the repository root, as `--show-prefix` answers it.
    prefix: Vec<u8>,
    /// `HEAD`'s commit, or the empty tree before the first one.
    base: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UntrustedStatus {
    Added,
    Modified,
    Deleted,
    Conflicted,
    Untracked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UntrustedChange {
    /// Relative to the opened folder, not the repository root; so are the file list's paths.
    pub path: String,
    pub status: UntrustedStatus,
    pub filtered: bool,
    pub repository: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UntrustedChanges {
    pub items: Vec<UntrustedChange>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UntrustedFiles {
    pub paths: Vec<String>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UntrustedPatch {
    Text {
        patch: String,
        truncated: bool,
    },
    /// The partial clone never downloaded an object this file needs.
    Missing,
}

#[derive(Debug, thiserror::Error)]
pub enum UntrustedError {
    #[error("Git is too old to read this repository without running its commands")]
    OldGit,
    #[error(transparent)]
    Git(#[from] GitError),
}

impl UntrustedFolder {
    /// `None` when the folder is not inside a Git work tree.
    pub async fn open(dir: std::fs::File) -> Result<Option<Self>, UntrustedError> {
        let mut view = View::new(dir);
        // Settings first: they say which filters to empty and whether objects may be missing,
        // and reading them runs nothing.
        let args = [
            "config",
            "--null",
            "--name-only",
            "--get-regexp",
            CONFIG_KEYS,
        ];
        let (code, out, err) = view.run(&args, None).await?;
        if !matches!(code, 0 | 1) {
            // A `.git` file left behind by a removed worktree already fails here.
            return match command::failed("config", &err) {
                GitError::NotRepo => Ok(None),
                error => Err(error.into()),
            };
        }
        let mut names = BTreeSet::new();
        let mut partial = false;
        for key in out.split(|byte| *byte == 0).filter(|key| !key.is_empty()) {
            match key.strip_prefix(b"filter.") {
                // The name may hold dots, `=`, spaces, any bytes or nothing. A `[filter]`
                // section without one has no second dot, and Git ignores it.
                Some(rest) => {
                    if let Some(dot) = rest.iter().rposition(|byte| *byte == b'.') {
                        names.insert(rest[..dot].to_vec());
                    }
                }
                None => partial = true,
            }
        }
        if names.len() > MAX_FILTERS {
            return Err(GitError::LimitExceeded.into());
        }
        view.filters = names.into_iter().map(OsString::from_vec).collect();
        // Git before 2.31 ignores GIT_CONFIG_COUNT without a word, so the filters would run.
        // `--config-env` came with it; LC_ALL is only a variable that is always set.
        let probe = ["--config-env=devbox.probe=LC_ALL", "version"];
        if !view.filters.is_empty() && view.run(&probe, None).await?.0 != 0 {
            return Err(UntrustedError::OldGit);
        }
        // An older Git ignores GIT_NO_LAZY_FETCH, and resolving HEAD alone would then run the
        // repository's `uploadpack`.
        if partial && view.run(&["--no-lazy-fetch", "version"], None).await?.0 != 0 {
            return Err(UntrustedError::OldGit);
        }
        let args = ["rev-parse", "--is-inside-work-tree", "--show-prefix"];
        let (code, out, err) = view.run(&args, None).await?;
        if code != 0 {
            return match command::failed("rev-parse", &err) {
                GitError::NotRepo => Ok(None),
                error => Err(error.into()),
            };
        }
        // Bare, inside `.git`, or `core.worktree` elsewhere: another folder's changes would show.
        let Some(prefix) = out.strip_prefix(b"true\n") else {
            return Ok(None);
        };
        let prefix = prefix.strip_suffix(b"\n").unwrap_or(prefix).to_vec();
        let base = base(&view).await?;
        Ok(Some(Self { view, prefix, base }))
    }

    pub async fn changes(&self, limit: usize) -> Result<UntrustedChanges, UntrustedError> {
        Ok(status::changes(&self.view, &self.prefix, limit).await?)
    }

    pub async fn patch(&self, path: &str) -> Result<UntrustedPatch, UntrustedError> {
        if !relative(path) {
            return Err(GitError::InvalidInput.into());
        }
        let mut args = PATCH_DIFF.to_vec();
        args.extend([
            "--ignore-submodules=dirty",
            "--submodule=short",
            "--no-renames",
            "--no-color",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            "--relative",
            &self.base,
            "--",
            path,
        ]);
        let (code, out, err) = self.view.run(&args, None).await?;
        if code != 0 {
            let message = String::from_utf8_lossy(&err);
            if code == 128
                && message.contains("could not fetch")
                && message.contains("from promisor")
            {
                return Ok(UntrustedPatch::Missing);
            }
            return Err(command::failed("diff", &err).into());
        }
        let mut patch = String::from_utf8(out).map_err(|_| GitError::InvalidEncoding)?;
        let truncated = patch.len() > PATCH_LIMIT;
        if truncated {
            patch.truncate(patch.floor_char_boundary(PATCH_LIMIT));
        }
        Ok(UntrustedPatch::Text { patch, truncated })
    }

    /// Tracked files and new files that are not ignored.
    pub async fn files(&self, limit: usize) -> Result<UntrustedFiles, UntrustedError> {
        let args = [
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
            ".",
        ];
        let mut paths = BTreeSet::new();
        let mut truncated = false;
        self.view
            .records(&args, |record| {
                // Another repository inside is listed as a folder, not a file.
                if record.ends_with(b"/") {
                    return Ok(ControlFlow::Continue(()));
                }
                match std::str::from_utf8(record) {
                    // A conflicted file is listed once per stage.
                    Ok(path) if paths.contains(path) => {}
                    Ok(path) if relative(path) => {
                        if paths.len() == limit {
                            truncated = true;
                            return Ok(ControlFlow::Break(()));
                        }
                        paths.insert(path.to_owned());
                    }
                    _ => truncated = true,
                }
                Ok(ControlFlow::Continue(()))
            })
            .await?;
        Ok(UntrustedFiles {
            paths: paths.into_iter().collect(),
            truncated,
        })
    }
}

/// A name below the opened folder. A crafted index can name anything.
fn relative(path: &str) -> bool {
    !path.contains('\0') && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

async fn base(view: &View) -> Result<String, GitError> {
    let args = ["rev-parse", "--verify", "--quiet", "HEAD^{commit}"];
    let (code, out, err) = view.run(&args, None).await?;
    match code {
        0 => return line(out),
        1 => {}
        _ => return Err(command::failed("rev-parse", &err)),
    }
    let (code, out, err) = view
        .run(&["rev-parse", "--show-object-format"], None)
        .await?;
    if code != 0 {
        return Err(command::failed("rev-parse", &err));
    }
    match line(out)?.as_str() {
        "sha1" => Ok("4b825dc642cb6eb9a060e54bf8d69288fbee4904".into()),
        "sha256" => Ok("6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321".into()),
        _ => Err(GitError::InvalidOutput),
    }
}

fn line(out: Vec<u8>) -> Result<String, GitError> {
    let text = String::from_utf8(out).map_err(|_| GitError::InvalidOutput)?;
    Ok(text.trim_end_matches('\n').to_owned())
}
