//! Where a task outside a project works: a folder the user chose, or one Devbox makes for it.
use crate::{
    model::AgentsError,
    service::{AgentsService, Result},
};
use devbox_protocol::Fail;
use std::{
    io::ErrorKind,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
};

/// A folder of the user's own only: mode 0700, and `AlreadyExists` when the name is taken.
pub(crate) fn create_private(path: &Path) -> std::io::Result<()> {
    std::fs::DirBuilder::new().mode(0o700).create(path)?;
    // The umask may have taken the owner's bits.
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
}

fn invalid(path: &str) -> Fail<AgentsError> {
    AgentsError::FolderInvalid { path: path.into() }.into()
}

/// The kind says why, such as a full disk; the path stays out of the log.
fn not_made(path: &str, error: &std::io::Error) -> Fail<AgentsError> {
    tracing::warn!(kind = ?error.kind(), "[agent] task folder not made");
    invalid(path)
}

impl AgentsService {
    /// The folder `path` names, its links resolved: one a terminal could open, that can be
    /// entered and that is not Devbox's own.
    pub(crate) async fn checked_folder(&self, path: &str) -> Result<PathBuf> {
        let folder = devbox_terminal::canonical_cwd(path.into())
            .await
            .map(PathBuf::from)
            .map_err(|_| invalid(path))?;
        // Stat of `<folder>/.` needs the search permission on the folder itself.
        tokio::fs::metadata(folder.join("."))
            .await
            .map_err(|_| invalid(path))?;
        if self.paths.is_private(&folder) {
            return Err(AgentsError::FolderPrivate { path: path.into() }.into());
        }
        Ok(folder)
    }

    /// Where the folders of the `managed` tasks are made, itself made when it is not there yet.
    pub(crate) async fn work_root(&self) -> Result<PathBuf> {
        let root = &self.paths.work_dir;
        let shown = root.to_string_lossy();
        // One that is there keeps its mode.
        match create_private(root) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(not_made(&shown, &error)),
        }
        self.checked_folder(&shown).await
    }

    /// Makes the folder of the `managed` task `id` under `work_dir`.
    pub(crate) async fn task_folder(
        &self,
        title: &str,
        id: &str,
        delegation: Option<&crate::delegation::store::Stored>,
    ) -> Result<PathBuf> {
        let root = self.work_root().await?;
        let slug = crate::plan::ascii_slug(title);
        let slug = if slug.is_empty() { "task" } else { &slug };
        // `new_id` puts one `a` before the hex digits, which may start with `a` too.
        let short: String = id.chars().skip(1).take(8).collect();
        let folder = root.join(format!("{slug}-{short}"));
        if let Some(stored) = delegation {
            stored.check_shared(&folder)?;
        }
        // Exclusive: a folder that is there is someone's, never taken over.
        create_private(&folder).map_err(|error| not_made(&folder.to_string_lossy(), &error))?;
        Ok(folder)
    }
}
