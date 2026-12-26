use std::process::{Command, Stdio};

#[cfg(unix)]
use std::{
    fs,
    io::ErrorKind,
    os::unix::{
        fs::{FileTypeExt, MetadataExt},
        net::UnixStream,
    },
    path::PathBuf,
};

/// A fixture registers its unique server before starting it, including when a test panics.
pub struct TmuxCleanup(pub String);

impl Drop for TmuxCleanup {
    fn drop(&mut self) {
        kill_tmux_server(&self.0);
    }
}

/// The server is always started without TMUX_TMPDIR. A stopped server can leave its socket
/// behind, so locate that exact socket independently of whether tmux can still answer.
pub fn kill_tmux_server(socket: &str) {
    if owned(socket) {
        stop(socket);
    }
}

/// `devbox-test-` or `devbox-dev-refresh-`, the kind of test if it has one, and 8 or 32 hex digits:
/// no instance that a person uses has such a name.
fn owned(socket: &str) -> bool {
    ["devbox-test-", "devbox-dev-refresh-"]
        .iter()
        .filter_map(|prefix| socket.strip_prefix(prefix))
        .any(|rest| {
            let (kind, id) = rest.rsplit_once('-').unwrap_or(("", rest));
            kind.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
                && matches!(id.len(), 8 | 32)
                && id.bytes().all(|b| b.is_ascii_hexdigit())
        })
}

#[cfg(unix)]
fn stop(socket: &str) {
    let uid = rustix::process::getuid().as_raw();
    let dir = PathBuf::from(format!("/tmp/tmux-{uid}"));
    let Ok(parent) = fs::symlink_metadata(&dir) else {
        return;
    };
    if !parent.is_dir() || parent.uid() != uid || parent.mode() & 0o077 != 0 {
        return;
    }

    let path = dir.join(socket);
    let Ok(before) = fs::symlink_metadata(&path) else {
        return;
    };
    if !before.file_type().is_socket() || before.uid() != uid {
        return;
    }
    let stopped = Command::new("/usr/bin/tmux")
        .arg("-S")
        .arg(&path)
        .arg("kill-server")
        .env_remove("TMUX")
        .env_remove("TMUX_TMPDIR")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    // The client can return while the server is still draining its control socket.
    for _ in 0..25 {
        if !fs::symlink_metadata(&path)
            .is_ok_and(|after| after.dev() == before.dev() && after.ino() == before.ino())
        {
            return;
        }
        match UnixStream::connect(&path) {
            Err(e) if e.kind() == ErrorKind::ConnectionRefused => {
                let _ = fs::remove_file(path);
                return;
            }
            Ok(_) if stopped => std::thread::sleep(std::time::Duration::from_millis(10)),
            _ => return,
        }
    }
}

#[cfg(not(unix))]
fn stop(socket: &str) {
    let _ = Command::new("tmux")
        .args(["-L", socket, "kill-server"])
        .env_remove("TMUX")
        .env_remove("TMUX_TMPDIR")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(test)]
mod tests {
    use super::owned;

    #[test]
    fn only_servers_of_tests_are_ended() {
        let id = "0123456789abcdef0123456789abcdef";
        for name in ["test-", "test-resource-", "test-chat-", "dev-refresh-"] {
            assert!(owned(&format!("devbox-{name}{id}")), "{name}");
            assert!(owned(&format!("devbox-{name}{}", &id[..8])), "{name}");
        }
        for other in [
            "default",
            "devbox-prod",
            "devbox-dev",
            "devbox-dev-01234567",
            "devbox-prod-test-01234567",
            "devbox-test-",
            "devbox-test-chat",
            "devbox-test-chat-",
            "devbox-test-chat-0123456",
            "devbox-test-chat-0123456g",
            "devbox-test-../01234567",
            "my-devbox-test-01234567",
        ] {
            assert!(!owned(other), "{other}");
        }
    }
}
