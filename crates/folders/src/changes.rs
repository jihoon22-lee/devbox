//! The folder's Git changes, read only through `UntrustedFolder` from the view's descriptor.
//! Git's own messages stay here: they carry paths and whatever the repository put in them.
use crate::find::WALK_TIME;
use crate::root::{Private, Root, check_listed, check_patched};
use crate::*;
use devbox_git::{
    GitError,
    untrusted::{
        UntrustedChanges, UntrustedError, UntrustedFolder, UntrustedPatch, UntrustedStatus,
    },
};
use devbox_protocol::Fail;
use rustix::fs::{FileType, OFlags, fstat};
use std::time::{Duration, Instant};

const MAX_CHANGES: usize = 5_000;
/// All paths of one answer together, so that it stays far below the largest frame.
const MAX_PATH_BYTES: usize = 1 << 20;

impl FoldersService {
    pub async fn changes(&self, query: FolderViewRef) -> Result<FolderChanges> {
        let folder = self.within(&query.view, |root, _| root.readable()).await?;
        let found = repository(folder)
            .await?
            .changes(MAX_CHANGES)
            .await
            .map_err(refusal)?;
        self.within(&query.view, move |root, private| {
            shown_changes(root, private, found, WALK_TIME)
        })
        .await
    }

    pub async fn patch(&self, query: FolderFileQuery) -> Result<FolderPatch> {
        let path = query.path.clone();
        let folder = self
            .within(&query.view, move |root, private| {
                check_patched(root, private, &path)?;
                root.readable()
            })
            .await?;
        // Git answers for index entries, whose names are not the one that was asked for.
        let check = |names: Vec<String>| {
            let looked = self.within(&query.view, move |root, private| {
                all_checked(root, private, &names, WALK_TIME)
            });
            async move {
                match looked.await {
                    Ok(true) => Ok(()),
                    Ok(false) => Err(None),
                    Err(error) => Err(Some(error)),
                }
            }
        };
        let patch = repository(folder)
            .await?
            .patch_checked(&query.path, check)
            .await
            .map_err(|error| match error {
                UntrustedError::Git(GitError::LimitExceeded) => FoldersError::DiffTooLarge.into(),
                UntrustedError::Git(GitError::InvalidEncoding) => FoldersError::DiffNotText.into(),
                error => refusal(error),
            })?;
        let patch = match patch {
            Ok(patch) => patch,
            Err(Some(refused)) => return Err(refused),
            // Text about a name nobody looked at is not shown.
            Err(None) => UntrustedPatch::Text {
                patch: String::new(),
                truncated: true,
            },
        };
        Ok(match patch {
            UntrustedPatch::Text { patch, truncated } => FolderPatch {
                patch,
                truncated,
                missing: false,
            },
            UntrustedPatch::Missing => FolderPatch {
                patch: String::new(),
                truncated: false,
                missing: true,
            },
        })
    }
}

async fn repository(folder: std::fs::File) -> Result<UntrustedFolder> {
    let opened = UntrustedFolder::open(folder).await.map_err(refusal)?;
    opened.ok_or_else(|| FoldersError::NotRepo.into())
}

/// The changes that may be shown. Each name is looked at on disk, so the bytes are counted
/// first and the looking ends after `time`; the list is then cut.
fn shown_changes(
    root: &Root,
    private: &Private,
    found: UntrustedChanges,
    time: Duration,
) -> Result<FolderChanges> {
    let started = Instant::now();
    let mut items = Vec::new();
    let (mut bytes, mut truncated) = (0, found.truncated);
    for change in found.items {
        if bytes + change.path.len() > MAX_PATH_BYTES {
            truncated = true;
            continue;
        }
        if started.elapsed() >= time {
            truncated = true;
            break;
        }
        if !shown(root, private, &change.path)? {
            continue;
        }
        let kind = on_disk(root, &change.path)?;
        bytes += change.path.len();
        items.push(FolderChange {
            status: status(change.status),
            path: change.path,
            filtered: change.filtered,
            repository: change.repository,
            link: kind == Some(FileType::Symlink),
            submodule: kind == Some(FileType::Directory) && !change.repository,
        });
    }
    Ok(FolderChanges { items, truncated })
}

/// What `path` is, without following a link; `None` when it is not there to be opened.
fn on_disk(root: &Root, path: &str) -> Result<Option<FileType>> {
    match root.below(path, OFlags::PATH | OFlags::NOFOLLOW) {
        Ok(fd) => {
            let stat = fstat(&fd).map_err(|e| Fail::Internal(format!("stat a change: {e}")))?;
            Ok(Some(FileType::from_raw_mode(stat.st_mode)))
        }
        Err(Fail::Domain(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Whether every name of a patch was looked at within the same limits; a private one refuses.
fn all_checked(root: &Root, private: &Private, names: &[String], time: Duration) -> Result<bool> {
    let started = Instant::now();
    let mut bytes = 0;
    for name in names {
        bytes += name.len();
        if bytes > MAX_PATH_BYTES || started.elapsed() >= time {
            return Ok(false);
        }
        check_listed(root, private, name)?;
    }
    Ok(true)
}

fn shown(root: &Root, private: &Private, path: &str) -> Result<bool> {
    match check_listed(root, private, path) {
        Ok(()) => Ok(true),
        Err(Fail::Domain(_)) => Ok(false),
        Err(error) => Err(error),
    }
}

pub(crate) fn refusal(error: UntrustedError) -> Fail<FoldersError> {
    match error {
        UntrustedError::OldGit => FoldersError::GitUnsupported.into(),
        UntrustedError::Outside => FoldersError::EntryNotFound.into(),
        UntrustedError::Git(_) => FoldersError::GitFailed.into(),
    }
}

fn status(status: UntrustedStatus) -> FolderChangeStatus {
    match status {
        UntrustedStatus::Added => FolderChangeStatus::Added,
        UntrustedStatus::Modified => FolderChangeStatus::Modified,
        UntrustedStatus::Deleted => FolderChangeStatus::Deleted,
        UntrustedStatus::Conflicted => FolderChangeStatus::Conflicted,
        UntrustedStatus::Untracked => FolderChangeStatus::Untracked,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use devbox_git::untrusted::UntrustedChange;

    #[test]
    fn looking_at_names_ends_at_its_time_and_byte_limits() {
        let dir = tempfile::tempdir().expect("fixture");
        let path = dir.path().canonicalize().expect("fixture");
        let root = Root::open(path).expect("fixture");
        let private = Private::resolve(&[]);
        let found = || UntrustedChanges {
            items: vec![UntrustedChange {
                path: "gone".into(),
                status: UntrustedStatus::Deleted,
                filtered: false,
                repository: false,
            }],
            truncated: false,
        };
        let ended = shown_changes(&root, &private, found(), Duration::ZERO).expect("changes");
        assert!(ended.items.is_empty() && ended.truncated);
        let whole = shown_changes(&root, &private, found(), Duration::MAX).expect("changes");
        assert_eq!(whole.items.len(), 1);
        assert!(!whole.truncated);

        let names = ["gone".to_owned()];
        assert!(!all_checked(&root, &private, &names, Duration::ZERO).expect("names"));
        assert!(all_checked(&root, &private, &names, Duration::MAX).expect("names"));
        let many = vec!["n".repeat(4000); 300];
        assert!(!all_checked(&root, &private, &many, Duration::MAX).expect("names"));
    }
}
