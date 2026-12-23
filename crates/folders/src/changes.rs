//! The folder's Git changes, read only through `UntrustedFolder` from the view's descriptor.
//! Git's own messages stay here: they carry paths and whatever the repository put in them.
use crate::root::{Private, Root, check_listed, check_patched};
use crate::*;
use devbox_git::{
    GitError,
    untrusted::{UntrustedError, UntrustedFolder, UntrustedPatch, UntrustedStatus},
};
use devbox_protocol::Fail;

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
            let mut items = Vec::new();
            let (mut bytes, mut truncated) = (0, found.truncated);
            for change in found.items {
                if !shown(root, private, &change.path)? {
                    continue;
                }
                if bytes + change.path.len() > MAX_PATH_BYTES {
                    truncated = true;
                    continue;
                }
                bytes += change.path.len();
                items.push(FolderChange {
                    status: status(change.status),
                    path: change.path,
                    filtered: change.filtered,
                    repository: change.repository,
                });
            }
            Ok(FolderChanges { items, truncated })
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
            self.within(&query.view, move |root, private| {
                names
                    .iter()
                    .try_for_each(|name| check_listed(root, private, name))
            })
        };
        let patch = repository(folder)
            .await?
            .patch_checked(&query.path, check)
            .await
            .map_err(|error| match error {
                UntrustedError::Git(GitError::LimitExceeded) => FoldersError::DiffTooLarge.into(),
                UntrustedError::Git(GitError::InvalidEncoding) => FoldersError::DiffNotText.into(),
                error => refusal(error),
            })??;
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
