//! Proof for one server connection. Its parent must both belong to this
//! host's tool and supply the input the server is actually reading.
use crate::{
    ask_wire::InputKind,
    client::{own_uid, same_user},
    delegate::ServerParent,
    wire::AskerRefusal::{self, Input, Parent, Program},
};
use std::{
    fs,
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::{Path, PathBuf},
};
use tokio::net::unix::UCred;

type Identity = (u64, u64);

pub struct Ours {
    pub stdin: Identity,
    pub program: PathBuf,
    pub parent: ServerParent,
    pub started: fn(u32) -> Option<u64>,
}

pub fn started(pid: u32) -> Option<u64> {
    super::started_at(pid)?.parse().ok()
}

pub(super) fn identity(path: &Path) -> Option<Identity> {
    let found = fs::metadata(path).ok()?;
    Some((found.dev(), found.ino()))
}

fn parent(pid: u32) -> Option<u32> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let ppid = stat.rsplit_once(')')?.1.split_whitespace().nth(1)?;
    ppid.parse().ok().filter(|p| *p != 0)
}

pub fn prove(server: &UCred, input: &InputKind, ours: &Ours) -> Result<(), AskerRefusal> {
    prove_with(server, input, ours, identity)
}

pub(super) fn prove_with(
    server: &UCred,
    input: &InputKind,
    ours: &Ours,
    lookup: impl Fn(&Path) -> Option<Identity>,
) -> Result<(), AskerRefusal> {
    if !same_user(server, own_uid()) {
        return Err(Program);
    }
    let pid = server.pid().filter(|p| *p > 0).ok_or(Parent)? as u32;
    let mut seen = Vec::new();
    let mut remember = |pid| {
        let time = (ours.started)(pid).ok_or(Parent)?;
        seen.push((pid, time));
        parent(pid).ok_or(Parent)
    };
    let p = remember(pid)?;
    let namespace = lookup(Path::new("/proc/self/ns/pid")).ok_or(Parent)?;
    if lookup(Path::new(&format!("/proc/{pid}/ns/pid"))) != Some(namespace) {
        return Err(Parent);
    }
    let program = lookup(Path::new(&format!("/proc/{pid}/exe"))).ok_or(Program)?;
    let host = lookup(Path::new("/proc/self/exe")).ok_or(Program)?;
    if program != host && program != lookup(&ours.program).ok_or(Program)? {
        return Err(Program);
    }

    let mut ancestor = p;
    for _ in 0..32 {
        ancestor = remember(ancestor)?;
        if ancestor == std::process::id() {
            break;
        }
    }
    if ancestor != std::process::id() {
        return Err(Parent);
    }
    let tool = match ours.parent {
        ServerParent::Tool => p,
        ServerParent::ToolsChild => {
            let &(tool, _) = seen.get(2).ok_or(Parent)?;
            let child = lookup(Path::new(&format!("/proc/{p}/exe"))).ok_or(Parent)?;
            if lookup(Path::new(&format!("/proc/{tool}/exe"))) != Some(child) {
                return Err(Parent);
            }
            tool
        }
    };
    if lookup(Path::new(&format!("/proc/{tool}/fd/0"))) != Some(ours.stdin) {
        return Err(Parent);
    }

    let stdin = fs::metadata(format!("/proc/{pid}/fd/0")).map_err(|_| Input)?;
    let supplied = match input {
        InputKind::Pipe => {
            stdin.file_type().is_fifo() && writes(p, (stdin.dev(), stdin.ino()), lookup)
        }
        // A socket inode alone cannot tell us who is on the other end.
        InputKind::Socket { peer } => stdin.file_type().is_socket() && *peer == p,
        InputKind::Other => false,
    };
    if !supplied {
        return Err(Input);
    }
    for (pid, time) in seen.into_iter().rev() {
        if (ours.started)(pid) != Some(time) {
            return Err(Parent);
        }
    }
    Ok(())
}

fn writes(pid: u32, pipe: Identity, lookup: impl Fn(&Path) -> Option<Identity>) -> bool {
    let Ok(fds) = fs::read_dir(format!("/proc/{pid}/fd")) else {
        return false;
    };
    for entry in fds {
        let Ok(fd) = entry else { return false };
        let Some(found) = lookup(&fd.path()) else {
            return false;
        };
        if found != pipe {
            continue;
        }
        let path = PathBuf::from(format!("/proc/{pid}/fdinfo")).join(fd.file_name());
        let Ok(info) = fs::read_to_string(path) else {
            return false;
        };
        let flags = info.lines().find_map(|line| line.strip_prefix("flags:"));
        let Some(mode) = flags.and_then(|value| u32::from_str_radix(value.trim(), 8).ok()) else {
            return false;
        };
        // O_ACCMODE: O_WRONLY or O_RDWR. Recheck the fd after reading its flags.
        if matches!(mode & 3, 1 | 2) {
            return lookup(&fd.path()) == Some(pipe);
        }
    }
    false
}
