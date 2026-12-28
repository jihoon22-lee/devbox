//! Named buffers owned by a single paste or history snapshot.
use super::{Command, Duration, Stdio, Tmux, TmuxError};

// On tmux 3.2a deleting a missing name can remove an unrelated buffer.
// show-buffer writes the raw bytes to a pipe. Unlike save-buffer, it does
// not run after-save-buffer between the exact-name check and the deletion.
// An error on the first command stops this command group.
fn take(name: &str) -> [&str; 7] {
    ["show-buffer", "-b", name, ";", "delete-buffer", "-b", name]
}

impl Tmux {
    #[cfg(unix)]
    pub(crate) async fn take_buffer(&self, name: &str) -> Result<Vec<u8>, TmuxError> {
        self.output(&take(name)).await
    }

    pub(crate) fn discard_command(&self, name: &str) -> Command {
        let mut command = self.cmd();
        command
            .args(take(name))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    pub(crate) async fn discard_buffer(&self, name: &str) {
        let _ = tokio::time::timeout(Duration::from_secs(10), self.discard_command(name).status())
            .await;
    }
}
