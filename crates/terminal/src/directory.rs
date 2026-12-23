use super::{Result, TerminalService, canonical_cwd, tmux_error};
use crate::{CurrentDirectory, SessionDirectory, TerminalError, store};
use devbox_protocol::Internal;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// The path without the mark Linux puts after a removed working directory, or `None` when
/// there is no mark. A directory that exists under the whole name is really called that.
pub(super) async fn without_deleted_mark(path: &Path) -> Option<&Path> {
    // Bytes, so that a name that is not UTF-8 stays as it is.
    let stripped = path.as_os_str().as_bytes().strip_suffix(b" (deleted)")?;
    tokio::fs::symlink_metadata(path)
        .await
        .is_err()
        .then(|| Path::new(OsStr::from_bytes(stripped)))
}

impl TerminalService {
    /// The folder the foreground program of an owned shell is in now.
    pub async fn current_directory(&self, params: SessionDirectory) -> Result<CurrentDirectory> {
        let SessionDirectory { id } = params;
        let recorded = {
            let id = id.clone();
            self.db
                .read(move |tx| store::get(tx, &id))
                .await
                .internal("find terminal")?
        };
        if recorded.is_none() {
            return Err(TerminalError::NotFound { id }.into());
        }
        let Some(path) = self.tmux.current_path(&id).await.map_err(tmux_error)? else {
            return Err(TerminalError::NotFound { id }.into());
        };
        if let Some(removed) = without_deleted_mark(&path).await {
            return Err(TerminalError::CwdInvalid {
                path: removed.to_string_lossy().into_owned(),
            }
            .into());
        }
        Ok(CurrentDirectory {
            path: canonical_cwd(path).await?,
        })
    }
}
