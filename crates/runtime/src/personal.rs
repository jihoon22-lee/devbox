//! Personal tasks, services and schedules: kept on this PC only, run in a folder the user chose.
use crate::*;
use devbox_core::{Paths, current_rev};
use devbox_protocol::{Done, Internal};
use std::{path::Path, time::Duration};

/// Tasks, services and schedules together.
pub const PERSONAL_DEFINITIONS: usize = 200;
/// A dead network mount never answers.
const FOLDER_WAIT: Duration = Duration::from_secs(5);

// Lets a test stand in for a folder that does not answer.
#[cfg(test)]
tokio::task_local!(pub(crate) static SILENT_FOLDER: ());

/// The folder `path` names with its links resolved: one that can be entered and is not
/// Devbox's own. Call it without a lock.
pub(crate) async fn checked_folder(paths: &Paths, path: &str) -> Result<String, RuntimeError> {
    let invalid = || RuntimeError::FolderInvalid { path: path.into() };
    let check = async {
        #[cfg(test)]
        if SILENT_FOLDER.try_with(|()| ()).is_ok() {
            std::future::pending::<()>().await;
        }
        if !Path::new(path).is_absolute() {
            return Err(invalid());
        }
        let folder = tokio::fs::canonicalize(path).await.map_err(|_| invalid())?;
        let resolved = folder
            .to_str()
            .filter(|path| !path.chars().any(char::is_control))
            .ok_or_else(invalid)?;
        let found = tokio::fs::metadata(&folder).await.map_err(|_| invalid())?;
        // Stat of `<folder>/.` needs the search permission on the folder itself.
        if !found.is_dir() || tokio::fs::metadata(folder.join(".")).await.is_err() {
            return Err(invalid());
        }
        if paths.is_private(&folder) {
            return Err(RuntimeError::FolderPrivate { path: path.into() });
        }
        Ok(resolved.to_owned())
    };
    // The thread stuck in the system call stays; only the answer stops waiting for it.
    tokio::time::timeout(FOLDER_WAIT, check)
        .await
        .unwrap_or_else(|_| Err(invalid()))
}

/// What the user saw is what is stored, or nothing was seen and nothing is stored.
fn unchanged(current: Option<&RunDef>, expected: &Definition) -> bool {
    current.map(|def| (DefinitionSource::ThisPc, def)) == Some((expected.source, &expected.def))
}

impl RuntimeService {
    pub(crate) async fn define_personal(
        &self,
        mut def: RunDef,
        save_to: SaveTo,
        expected: Option<Definition>,
    ) -> R<DefineResult> {
        let id = def.id().to_owned();
        let refused = |reason: &str| RuntimeError::DefInvalid {
            id: id.clone(),
            reason: reason.into(),
        };
        if save_to == SaveTo::Project {
            return Err(refused("personal definitions are kept on this PC").into());
        }
        let folder = match &mut def {
            RunDef::Task(d) => Some((&mut d.cwd, d.target, &d.worktree)),
            RunDef::Service(d) => Some((&mut d.cwd, d.target, &d.worktree)),
            RunDef::Schedule(_) => None,
        };
        if let Some((cwd, target, worktree)) = folder {
            if target == RunTarget::Windows {
                return Err(refused("personal definitions run in WSL").into());
            }
            if worktree.is_some() {
                return Err(refused("personal definitions have no worktree").into());
            }
            let paths = &self.execution()?.paths;
            *cwd = Some(checked_folder(paths, cwd.as_deref().unwrap_or_default()).await?);
        }
        let owner = RunOwner::Personal;
        let _guard = self.owner_lock(&owner).await;
        let (mut local, _) = self.local(&owner).await?;
        let current = local.iter().find(|d| d.id() == id);
        match &expected {
            None if current.is_some() => return Err(RuntimeError::DefinitionExists { id }.into()),
            Some(seen) if !unchanged(current, seen) => {
                return Err(RuntimeError::DefinitionChanged.into());
            }
            _ => {}
        }
        if current.is_none() && local.len() >= PERSONAL_DEFINITIONS {
            return Err(RuntimeError::DefinitionLimit {
                limit: PERSONAL_DEFINITIONS as u32,
            }
            .into());
        }
        local.retain(|d| d.id() != id);
        local.push(def.clone());
        merge(Vec::new(), local)?;
        let rev = self.keep_local(&owner, def.clone()).await?;
        Ok(DefineResult {
            rev: rev.to_string(),
            definition: Definition {
                source: DefinitionSource::ThisPc,
                def,
            },
        })
    }

    pub(crate) async fn undefine_personal(
        &self,
        id: String,
        expected: Option<Definition>,
    ) -> R<Done> {
        let owner = RunOwner::Personal;
        let _guard = self.owner_lock(&owner).await;
        let (mut local, _) = self.local(&owner).await?;
        let current = local.iter().find(|d| d.id() == id);
        if expected
            .as_ref()
            .is_some_and(|seen| !unchanged(current, seen))
        {
            return Err(RuntimeError::DefinitionChanged.into());
        }
        if current.is_none() {
            let rev = self
                .db
                .read(current_rev)
                .await
                .internal("read definition revision")?;
            return Ok(Done {
                rev: rev.to_string(),
            });
        }
        local.retain(|d| d.id() != id);
        // What remains must not have needed it.
        merge(Vec::new(), local)?;
        let rev = self.drop_local(&owner, id.clone()).await?;
        self.remove_schedule_state(&owner, &id).await?;
        Ok(Done {
            rev: rev.to_string(),
        })
    }
}
