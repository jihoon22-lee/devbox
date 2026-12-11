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
    let owned = [
        "devbox-test-",
        "devbox-test-resource-",
        "devbox-dev-refresh-",
    ]
    .iter()
    .filter_map(|prefix| socket.strip_prefix(prefix))
    .any(|id| matches!(id.len(), 8 | 32) && id.bytes().all(|b| b.is_ascii_hexdigit()));
    if owned {
        stop(socket);
    }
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
