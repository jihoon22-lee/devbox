//! `folders.open`: the daemon finds the folder of the named task or shell.
use super::state::Services;
use devbox_agents::AgentsError;
use devbox_folders::{FolderTarget, FolderView, FoldersError};
use devbox_protocol::Fail;
use devbox_terminal::{SessionDirectory, TerminalError};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) async fn open(
    s: Arc<Services>,
    target: FolderTarget,
) -> devbox_folders::Result<FolderView> {
    let folder = match target {
        FolderTarget::Task(id) => match s.agents.get(&id).await {
            Ok(task) => through_holder(&task.workdir).await?,
            Err(Fail::Domain(AgentsError::NotFound { .. })) => {
                return Err(FoldersError::SourceNotFound.into());
            }
            Err(error) => return Err(Fail::Internal(format!("find a task's folder: {error:?}"))),
        },
        FolderTarget::Session(id) => {
            match s.terminal.current_directory(SessionDirectory { id }).await {
                Ok(current) => PathBuf::from(current.path),
                Err(Fail::Domain(TerminalError::NotFound { .. })) => {
                    return Err(FoldersError::SourceNotFound.into());
                }
                Err(Fail::Domain(TerminalError::CwdInvalid { path })) => {
                    return Err(FoldersError::Gone { path }.into());
                }
                Err(error) => {
                    return Err(Fail::Internal(format!("find a shell's folder: {error:?}")));
                }
            }
        }
    };
    s.folders.open(folder).await
}

/// `workdir` with the folders above it resolved: one of them may have become a link since the
/// task stored it. The last name stays as stored, so a link put in its place is not followed.
async fn through_holder(workdir: &str) -> devbox_folders::Result<PathBuf> {
    let path = Path::new(workdir);
    let (Some(holder), Some(name)) = (path.parent(), path.file_name()) else {
        return Ok(path.into());
    };
    match tokio::fs::canonicalize(holder).await {
        Ok(holder) => Ok(holder.join(name)),
        Err(_) => Err(FoldersError::Gone {
            path: workdir.into(),
        }
        .into()),
    }
}
