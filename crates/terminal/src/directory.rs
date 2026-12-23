use super::{Result, TerminalService, canonical_cwd, tmux_error};
use crate::{CurrentDirectory, SessionDirectory, TerminalError, store};
use devbox_protocol::Internal;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// The path without the mark Linux puts after a removed working directory, or `None` when
/// there is no mark. A directory that exists under the whole name is really called that; one that
/// does not answer in time counts as removed.
pub(super) async fn without_deleted_mark(path: &Path) -> Option<&Path> {
    // Bytes, so that a name that is not UTF-8 stays as it is.
    let stripped = path.as_os_str().as_bytes().strip_suffix(b" (deleted)")?;
    is_missing(tokio::fs::symlink_metadata(path))
        .await
        .then(|| Path::new(OsStr::from_bytes(stripped)))
}

pub(super) const CHECK_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);
const LOOK_LIMIT: std::time::Duration = std::time::Duration::from_secs(1);

/// A folder on a dead network drive must not hold its caller for ever.
pub(super) async fn answered_in_time(
    path: String,
    check: impl Future<Output = Result<String>>,
) -> Result<String> {
    // The thread stuck in the system call stays; only the answer stops waiting for it.
    tokio::time::timeout(CHECK_LIMIT, check)
        .await
        .unwrap_or_else(|_| Err(TerminalError::CwdInvalid { path }.into()))
}

async fn is_missing<T>(look: impl Future<Output = std::io::Result<T>>) -> bool {
    tokio::time::timeout(LOOK_LIMIT, look)
        .await
        .map_or(true, |found| found.is_err())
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
        // The mark stays on the shell's old folder when one is made again under the same name.
        let path = without_deleted_mark(&path)
            .await
            .map(Path::to_path_buf)
            .unwrap_or(path);
        Ok(CurrentDirectory {
            path: canonical_cwd(path).await?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::pending;
    use std::time::Duration;
    use tokio::time::{Instant, timeout};

    const PATIENCE: Duration = Duration::from_secs(60);

    #[tokio::test(start_paused = true)]
    async fn a_folder_check_that_never_answers_is_refused_after_the_limit() {
        let begun = Instant::now();
        let answer = timeout(PATIENCE, answered_in_time("/dead".into(), pending()))
            .await
            .expect("the check has a limit");
        assert!(
            matches!(&answer, Err(devbox_protocol::Fail::Domain(TerminalError::CwdInvalid { path })) if path == "/dead"),
            "{answer:?}"
        );
        assert_eq!(begun.elapsed(), CHECK_LIMIT);
    }

    #[tokio::test(start_paused = true)]
    async fn a_look_that_never_answers_counts_the_folder_as_removed() {
        let begun = Instant::now();
        let missing = timeout(PATIENCE, is_missing(pending::<std::io::Result<()>>()))
            .await
            .expect("the look has a limit");
        assert!(missing);
        assert_eq!(begun.elapsed(), LOOK_LIMIT);
    }
}
