//! Personal tasks, services and schedules: kept on this PC only, run in a folder the user chose.
use crate::{graph::StartTarget, *};
use devbox_core::Paths;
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

/// How long a saved folder may take to answer that it still is the one saved.
#[derive(Debug, Clone, Copy)]
pub struct FolderCheck {
    pub(crate) wait: Duration,
    // Lets a test stand in for a folder that does not answer, also in a spawned task.
    #[cfg(test)]
    pub(crate) silent: bool,
}

impl Default for FolderCheck {
    fn default() -> Self {
        Self {
            wait: FOLDER_WAIT,
            #[cfg(test)]
            silent: false,
        }
    }
}

impl FolderCheck {
    /// Whether the folder at `at` is the stored one: it is there and no link leads elsewhere.
    /// The daemon asks about the stored path, the wrapper about the folder it stands in.
    pub async fn holds(self, at: &Path, stored: &str) -> bool {
        let check = async {
            #[cfg(test)]
            if self.silent {
                std::future::pending::<()>().await;
            }
            crate::graph::canonical_directory("", at).await
        };
        let found = tokio::time::timeout(self.wait, check).await;
        matches!(found, Ok(Ok(found)) if found.to_str() == Some(stored))
    }

    /// Checked before anything starts and again right before each step does.
    pub(crate) async fn unchanged(self, id: &str, stored: &str) -> Result<(), RuntimeError> {
        if self.holds(Path::new(stored), stored).await {
            return Ok(());
        }
        Err(RuntimeError::FolderChanged {
            id: id.into(),
            path: stored.into(),
        })
    }
}

/// Every step's folder at once, so nothing starts when one of them changed. The first
/// changed step in start order is the one named.
pub(crate) async fn unchanged_folders(
    folders: FolderCheck,
    merged: &MergedDefinitions,
    order: &[String],
) -> R<()> {
    let checks: Vec<_> = order
        .iter()
        .filter_map(|id| merged.defs.iter().find(|d| d.def.id() == id))
        // A schedule has no folder; `prepare` refuses it as it does a project's.
        .filter(|d| !matches!(d.def, RunDef::Schedule(_)))
        .map(|d| {
            let (id, stored) = (d.def.id().to_owned(), stored_folder(&d.def).to_owned());
            tokio::spawn(async move { folders.unchanged(&id, &stored).await })
        })
        .collect();
    for check in checks {
        check.await.internal("check personal folders")??;
    }
    Ok(())
}

/// The folder a personal task or service was saved with; "" is refused like any other change.
pub(crate) fn stored_folder(def: &RunDef) -> &str {
    let cwd = match def {
        RunDef::Task(d) => &d.cwd,
        RunDef::Service(d) => &d.cwd,
        RunDef::Schedule(_) => &None,
    };
    cwd.as_deref().unwrap_or_default()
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

    /// The definitions are read once; what was read is what gets prepared and started.
    /// There is no project to approve and no project file to read.
    pub(crate) async fn authorize_personal(&self, p: &StartTarget) -> R<PreparedGraph> {
        if p.worktree.is_some() {
            return Err(RuntimeError::DefInvalid {
                id: p.id.clone(),
                reason: "personal definitions have no worktree".into(),
            }
            .into());
        }
        let local = {
            let _guard = self.owner_lock(&p.owner).await;
            self.local(&p.owner).await?.0
        };
        let merged = merge(Vec::new(), local)?;
        // Every stored folder is absolute, so the root leaves it as it is.
        crate::graph::prepare(self, p, "/", merged, std::slice::from_ref(&p.id)).await
    }

    pub(crate) async fn undefine_personal(
        &self,
        id: String,
        expected: Option<Definition>,
    ) -> R<Done> {
        let owner = RunOwner::Personal;
        let _guard = self.owner_lock(&owner).await;
        let (mut local, rev) = self.local(&owner).await?;
        let current = local.iter().find(|d| d.id() == id);
        if expected
            .as_ref()
            .is_some_and(|seen| !unchanged(current, seen))
        {
            return Err(RuntimeError::DefinitionChanged.into());
        }
        if current.is_none() {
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
