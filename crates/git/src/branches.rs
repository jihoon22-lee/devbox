use crate::{
    GitError,
    model::*,
    remote::failure,
    run::{git, git_hash, hash_reader, output},
};
use sha2::Digest;
use std::path::Path;
pub async fn expect(dir: &Path) -> Result<SourceExpect, GitError> {
    let mut patch = crate::run::PATCH_DIFF.to_vec();
    patch.extend(["--binary", "--"]);
    let (state, stage, diff, untracked) = tokio::try_join!(
        crate::remote::state(dir),
        git_hash(dir, &["ls-files", "--stage", "-z"]),
        git_hash(dir, &patch),
        git(dir, &["ls-files", "--others", "--exclude-standard", "-z"]),
    )?;
    let index_hash = format!("{:x}", stage.finalize());
    let mut work = diff;
    work.update(untracked.as_bytes());
    for path in untracked.split_terminator('\0') {
        crate::hunks::safe_path(dir, path).await?;
        let meta = tokio::fs::symlink_metadata(dir.join(path))
            .await
            .map_err(|_| GitError::Internal)?;
        if meta.is_symlink() {
            let target = tokio::fs::read_link(dir.join(path))
                .await
                .map_err(|_| GitError::Internal)?;
            let target = target.as_os_str().as_encoded_bytes();
            work.update(b"link");
            work.update((target.len() as u64).to_le_bytes());
            work.update(target);
        } else {
            work.update(b"file");
            work.update(hash_reader(open_regular(dir, path).await?).await?);
        }
    }
    let worktree_hash = format!("{:x}", work.finalize());
    Ok(SourceExpect {
        state,
        index_hash,
        worktree_hash,
    })
}
// Do not follow a replacement symlink or wait for a FIFO after the path check.
#[cfg(target_os = "linux")]
async fn open_regular(dir: &Path, path: &str) -> Result<tokio::fs::File, GitError> {
    use rustix::fs::{Mode, OFlags, openat};
    let parent =
        crate::conflict_disk::Pinned::open(dir, path).map_err(|_| GitError::InvalidInput)?;
    let fd = openat(
        &parent.parent,
        &parent.name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| GitError::InvalidInput)?;
    let file = std::fs::File::from(fd);
    if !file.metadata().map_err(|_| GitError::Internal)?.is_file() {
        return Err(GitError::InvalidInput);
    }
    Ok(tokio::fs::File::from_std(file))
}

#[cfg(not(target_os = "linux"))]
async fn open_regular(dir: &Path, path: &str) -> Result<tokio::fs::File, GitError> {
    tokio::fs::File::open(dir.join(path))
        .await
        .map_err(|_| GitError::Internal)
}

pub async fn guard(dir: &Path, expected: &SourceExpect) -> Result<(), SourceGitError> {
    let current = expect(dir).await.map_err(failure)?;
    if &current != expected {
        return Err(SourceGitError::StateChanged {
            current: current.state,
        });
    }
    Ok(())
}
pub async fn commit(
    dir: &Path,
    message: &str,
    amend: bool,
    expected: &SourceExpect,
) -> Result<(), SourceGitError> {
    if message.trim().is_empty() || message.len() > 65536 || message.contains('\0') {
        return Err(SourceGitError::InvalidSourceInput);
    }
    guard(dir, expected).await?;
    let mut args = vec!["commit", "--file=-"];
    if amend {
        args.push("--amend");
    }
    let (code, _, _) = crate::run::execute_input(
        crate::run::command(dir, &args),
        crate::run::TIMEOUT,
        Some(message.as_bytes()),
    )
    .await
    .map_err(failure)?;
    if code == 0 {
        Ok(())
    } else {
        Err(SourceGitError::SourceFailed)
    }
}
async fn valid(dir: &Path, branch: &str) -> Result<(), SourceGitError> {
    if branch.is_empty()
        || branch.starts_with('-')
        || branch.contains('\0')
        || branch.contains("@{")
    {
        return Err(SourceGitError::InvalidSourceInput);
    }
    if output(dir, &["check-ref-format", &format!("refs/heads/{branch}")])
        .await
        .map_err(failure)?
        .0
        != 0
    {
        return Err(SourceGitError::InvalidSourceInput);
    }
    Ok(())
}
pub async fn checkout(
    dir: &Path,
    branch: &str,
    create: bool,
    expected: &SourceExpect,
) -> Result<(), SourceGitError> {
    valid(dir, branch).await?;
    guard(dir, expected).await?;
    let args = if create {
        vec!["switch", "--no-guess", "-c", branch]
    } else {
        vec!["switch", "--no-guess", "--", branch]
    };
    git(dir, &args).await.map_err(failure)?;
    Ok(())
}
pub async fn delete(
    dir: &Path,
    branch: &str,
    oid: &str,
    force: bool,
    expected: &SourceExpect,
) -> Result<(), SourceGitError> {
    valid(dir, branch).await?;
    guard(dir, expected).await?;
    if !force {
        let head = expected
            .state
            .head_oid
            .as_deref()
            .ok_or(SourceGitError::UnsafeSource)?;
        if output(dir, &["merge-base", "--is-ancestor", oid, head])
            .await
            .map_err(failure)?
            .0
            != 0
        {
            return Err(SourceGitError::UnsafeSource);
        }
    }
    match crate::mutate::delete_branch_at(dir, branch, oid).await {
        Ok(()) => Ok(()),
        Err(error) => Err(crate::service::failure(dir, error).await),
    }
}
