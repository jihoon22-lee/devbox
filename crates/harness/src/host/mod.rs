//! The process that runs one agent tool and keeps what it says until the daemon has stored it.
//!
//! A delegated tool can require one last settings check after preparation.

mod asks;
#[cfg(test)]
mod asks_tests;
pub mod buffer;
#[cfg(test)]
mod buffer_tests;
mod caller;
#[cfg(test)]
mod caller_tests;
mod check;
mod conn;
mod serve;
#[cfg(test)]
mod serve_tests;
pub mod start;
mod tool;

use crate::client::own_uid;
use crate::wire::PROTOCOL;
use serve::Stop;
use start::StartFile;
use std::fs::{self, DirBuilder, File, Permissions};
use std::io::{self, ErrorKind};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc;
pub use tool::command;

#[derive(Debug)]
pub struct HostArgs {
    pub task: String,
    pub generation: u32,
    pub start_file: PathBuf,
}

/// Takes over from the caller and runs until the daemon has confirmed the end.
///
/// The caller learns that it took over when standard error closes while the process lives.
pub fn run(args: HostArgs) -> ExitCode {
    match host(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // Only while standard error still is the caller's.
            eprintln!("devbox agent-host: {error}");
            ExitCode::from(1)
        }
    }
}

/// An error says what was being done and its kind, never what a file or a command says.
fn doing<T>(what: &'static str, result: io::Result<T>) -> Result<T, String> {
    result.map_err(|error| format!("{what}: {}", error.kind()))
}

fn host(args: &HostArgs) -> Result<(), String> {
    doing(
        "cannot start a session",
        rustix::process::setsid().map_err(io::Error::from),
    )?;
    let start = doing("cannot use the start file", start::take(&args.start_file))?;
    if start.protocol != PROTOCOL {
        return Err("the start file is for another protocol".into());
    }
    let listener = doing("cannot listen", listen_at(&start.socket, own_uid()))?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let runtime = doing("cannot start", runtime)?;
    let result = runtime.block_on(take_over(args, &start, listener));
    let _ = fs::remove_file(&start.socket);
    result
}

/// The socket in a folder only the user `uid` can enter.
fn listen_at(socket: &Path, uid: u32) -> io::Result<UnixListener> {
    let folder = socket.parent().ok_or(ErrorKind::InvalidInput)?;
    match DirBuilder::new().mode(0o700).create(folder) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(error),
        _ => {}
    }
    let found = fs::symlink_metadata(folder)?;
    if !found.is_dir() || found.uid() != uid {
        return Err(ErrorKind::PermissionDenied.into());
    }
    fs::set_permissions(folder, Permissions::from_mode(0o700))?;
    match fs::remove_file(socket) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(socket)?;
    fs::set_permissions(socket, Permissions::from_mode(0o600))
        .and_then(|()| listener.set_nonblocking(true))
        .inspect_err(|_| {
            let _ = fs::remove_file(socket);
        })?;
    Ok(listener)
}

async fn take_over(
    args: &HostArgs,
    start: &StartFile,
    listener: UnixListener,
) -> Result<(), String> {
    let listener = doing(
        "cannot listen",
        tokio::net::UnixListener::from_std(listener),
    )?;
    // Both are caught from here on, so that neither ends the host without its tool.
    let terminate = signal(SignalKind::terminate());
    let mut terminate = doing("cannot watch signals", terminate)?;
    let hangup = doing("cannot watch signals", signal(SignalKind::hangup()))?;
    doing("cannot let go of the caller", detach_stdio())?;

    let (stop, stopped) = mpsc::channel(1);
    let owner_gone = stop.clone();
    tokio::spawn(async move {
        terminate.recv().await;
        let _ = stop.send(Stop::Terminate).await;
    });
    tokio::spawn(async move {
        if let Some(owner) = test_owner() {
            owner.gone().await;
            let _ = owner_gone.send(Stop::OwnerGone).await;
        }
    });
    let (greetings, taken) = mpsc::channel(1);
    tokio::spawn(conn::listen(listener, own_uid(), greetings));
    serve::serve(start, &args.task, args.generation, taken, stopped).await;
    drop(hangup);
    Ok(())
}

fn detach_stdio() -> io::Result<()> {
    let null = File::options().read(true).write(true).open("/dev/null")?;
    rustix::stdio::dup2_stdin(&null)?;
    rustix::stdio::dup2_stdout(&null)?;
    rustix::stdio::dup2_stderr(&null)?;
    Ok(())
}

/// The test that started this host. Only debug builds of test instances have one.
struct Owner {
    pid: u32,
    started: String,
}

fn test_owner() -> Option<Owner> {
    let instance = std::env::var("DEVBOX_INSTANCE").ok()?;
    if !cfg!(debug_assertions) || !instance.starts_with("test-") {
        return None;
    }
    let pid = std::env::var("DEVBOX_TEST_OWNER").ok()?.parse().ok()?;
    let started = started_at(pid).unwrap_or_default();
    Some(Owner { pid, started })
}

/// The start time of a process that still runs, which tells it from a later one with its pid.
fn started_at(pid: u32) -> Option<String> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let mut fields = stat.rsplit_once(')')?.1.split_whitespace();
    if fields.next()? == "Z" {
        return None;
    }
    fields.nth(18).map(str::to_owned)
}

impl Owner {
    async fn gone(&self) {
        while started_at(self.pid).is_some_and(|started| started == self.started) {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_real_folder_of_this_user_takes_the_socket() {
        let root = tempfile::tempdir().expect("folder");
        let real = root.path().join("real");
        fs::create_dir(&real).expect("folder");
        let link = root.path().join("link");
        std::os::unix::fs::symlink(&real, &link).expect("link");
        let refused = |socket: PathBuf, uid| {
            let result = listen_at(&socket, uid);
            assert_eq!(
                result.map(|_| ()).map_err(|error| error.kind()),
                Err(ErrorKind::PermissionDenied),
                "{}",
                socket.display()
            );
            assert!(!socket.exists());
        };
        refused(link.join("a.sock"), own_uid());
        // The folder is this user's: to another one it is foreign.
        refused(real.join("a.sock"), own_uid() + 1);
        listen_at(&real.join("a.sock"), own_uid()).expect("own folder");
    }
}
