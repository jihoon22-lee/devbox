//! The processes of a task and which of them are work of the user. It only reads: `/proc`, and
//! the `cgroup.procs` of the task's scopes.

use super::model::{ChatProcess, ChatRecord};
use devbox_harness::{adapter::Helper, model::text::visible};
use devbox_secrets::patterns::mask_known_tokens;
use nix::errno::Errno;
use std::{
    collections::{BTreeSet, HashMap},
    io,
    path::{Path, PathBuf},
};

/// The longest line of a process that is shown.
const LINE: usize = 200;

pub(crate) struct Proc {
    pub pid: i32,
    /// The start time of `/proc/<pid>/stat`, which tells the process from a later one.
    pub started: u64,
    pub ppid: i32,
    /// As the kernel calls it (`comm`).
    pub name: String,
    pub command: String,
}

impl Proc {
    pub(crate) fn id(&self) -> (i32, u64) {
        (self.pid, self.started)
    }
}

/// The process or the cgroup ended while it was read.
fn ended(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
        || [Errno::ESRCH, Errno::ENODEV]
            .iter()
            .any(|gone| error.raw_os_error() == Some(*gone as i32))
}

fn unless_ended<T>(read: io::Result<T>) -> io::Result<Option<T>> {
    match read {
        Ok(value) => Ok(Some(value)),
        Err(error) if ended(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

/// `None` for one that has ended, also when nobody has taken note of its end yet.
fn process(proc_root: &Path, pid: i32) -> io::Result<Option<Proc>> {
    let folder = proc_root.join(pid.to_string());
    let Some(stat) = unless_ended(std::fs::read(folder.join("stat")))? else {
        return Ok(None);
    };
    let Some(command) = unless_ended(std::fs::read(folder.join("cmdline")))? else {
        return Ok(None);
    };
    let stat = String::from_utf8_lossy(&stat);
    // The name can hold spaces and brackets of its own.
    let read = stat.split_once('(').and_then(|(_, rest)| {
        let (name, rest) = rest.rsplit_once(')')?;
        let fields: Vec<&str> = rest.split_whitespace().collect();
        let ended = matches!(*fields.first()?, "Z" | "X");
        let ppid = fields.get(1)?.parse().ok()?;
        let started = fields.get(19)?.parse().ok()?;
        Some((name.to_owned(), ended, ppid, started))
    });
    let Some((name, ended, ppid, started)) = read else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    if ended {
        return Ok(None);
    }
    let command = String::from_utf8_lossy(&command);
    let command = command.trim_end_matches(['\0', ' ']).replace('\0', " ");
    Ok(Some(Proc {
        pid,
        started,
        ppid,
        command: if command.is_empty() {
            name.clone()
        } else {
            command
        },
        name,
    }))
}

/// The processes, the oldest first.
fn processes(proc_root: &Path, pids: BTreeSet<i32>) -> io::Result<Vec<Proc>> {
    let mut procs = Vec::new();
    for pid in pids {
        procs.extend(process(proc_root, pid)?);
    }
    procs.sort_by_key(|proc| (proc.started, proc.pid));
    Ok(procs)
}

/// Every process below the given cgroups. One that is not there is an error: only who knows that
/// its scope has ended can take it for empty.
pub(crate) fn of_scopes(proc_root: &Path, cgroups: &[PathBuf]) -> io::Result<Vec<Proc>> {
    fn collect(cgroup: &Path, pids: &mut BTreeSet<i32>) -> io::Result<()> {
        for line in std::fs::read_to_string(cgroup.join("cgroup.procs"))?.lines() {
            // 0 is a process that cannot be seen from here.
            let pid = line.trim().parse().ok().filter(|pid| *pid > 0);
            pids.insert(pid.ok_or(io::ErrorKind::InvalidData)?);
        }
        for entry in std::fs::read_dir(cgroup)? {
            let entry = entry?;
            if unless_ended(entry.file_type())?.is_some_and(|kind| kind.is_dir()) {
                unless_ended(collect(&entry.path(), pids))?;
            }
        }
        Ok(())
    }
    let mut pids = BTreeSet::new();
    for cgroup in cgroups {
        collect(cgroup, &mut pids)?;
    }
    processes(proc_root, pids)
}

/// The processes whose environment names this task of this instance, for a task without scopes.
pub(crate) fn of_task(proc_root: &Path, instance: &str, id: &str) -> io::Result<Vec<Proc>> {
    let wanted = [
        format!("DEVBOX_AGENT_ID={id}"),
        format!("DEVBOX_INSTANCE={instance}"),
    ];
    let mut pids = BTreeSet::new();
    for entry in std::fs::read_dir(proc_root)? {
        let name = entry?.file_name();
        let Some(pid) = name.to_str().and_then(|name| name.parse().ok()) else {
            continue;
        };
        let environ = match std::fs::read(proc_root.join(name).join("environ")) {
            Ok(environ) => environ,
            // Another user's.
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => continue,
            Err(error) if ended(&error) => continue,
            Err(error) => return Err(error),
        };
        let has = |wanted: &String| {
            let mut variables = environ.split(|byte| *byte == 0);
            variables.any(|variable| variable == wanted.as_bytes())
        };
        if wanted.iter().all(has) {
            pids.insert(pid);
        }
    }
    processes(proc_root, pids)
}

/// What is not work among the processes of a task.
pub(crate) struct Own<'a> {
    pub instance: &'a str,
    pub task: &'a str,
    /// The tool of the present generation.
    pub tool: Option<(i32, u64)>,
    /// What ran before the first instruction.
    pub baseline: &'a [(i32, u64)],
    pub helpers: &'a [Helper],
}

/// The generation whose host `proc` is. Its command line ends with these words
/// (`AgentsService::start_host`), also as long as `systemd-run` has not made way for it.
pub(crate) fn host_generation(proc: &Proc, instance: &str, task: &str) -> Option<u32> {
    let words = format!(" --instance {instance} agent-host --task {task} --generation ");
    proc.command.rsplit_once(&words)?.1.parse().ok()
}

/// What the processes below one are.
#[derive(Clone, Copy)]
enum Below<'a> {
    Any,
    /// The tool and the shells of the preparation.
    Host,
    /// What the preparation runs, and first the shell of the brackets around its lines.
    Shell(&'a Proc),
    /// The tool's own, but for one of this name.
    Helper(Option<&'static str>),
    Work,
}

/// The processes that are work: neither the host, its shells and the tool, nor what the tool
/// keeps for itself, nor what ran before the first instruction.
pub(crate) fn work<'p>(procs: &'p [Proc], own: &Own<'_>) -> Vec<&'p Proc> {
    let by_pid: HashMap<i32, &Proc> = procs.iter().map(|proc| (proc.pid, proc)).collect();
    let is_own = |proc: &'p Proc| {
        // From the topmost one down to `proc`. Numbers read at different moments could name each
        // other, so a line longer than the list is cut.
        let above = std::iter::successors(Some(proc), |below| by_pid.get(&below.ppid).copied());
        let mut line: Vec<&Proc> = above.take(procs.len()).collect();
        line.reverse();
        let (mut below, mut own_one) = (Below::Any, false);
        for proc in line {
            (below, own_one) = match below {
                Below::Work => (Below::Work, false),
                Below::Helper(Some(work)) if work == proc.name => (Below::Work, false),
                Below::Helper(work) => (Below::Helper(work), true),
                Below::Host if Some(proc.id()) != own.tool => (Below::Shell(proc), true),
                Below::Shell(shell)
                    if (&shell.name, &shell.command) == (&proc.name, &proc.command) =>
                {
                    (Below::Any, true)
                }
                _ if Some(proc.id()) == own.tool => (Below::Any, true),
                _ if host_generation(proc, own.instance, own.task).is_some() => (Below::Host, true),
                _ => match own.helpers.iter().find(|of| of.name == proc.name) {
                    Some(helper) if helper.children => (Below::Helper(helper.work), true),
                    helper => (Below::Any, helper.is_some()),
                },
            };
        }
        own_one
    };
    procs
        .iter()
        .filter(|proc| !own.baseline.contains(&proc.id()) && !is_own(proc))
        .collect()
}

/// What ran before the first instruction, among it `now`, the present generation's processes:
/// all of them as long as the open tool was given none.
pub(crate) fn baseline<'a>(record: &'a ChatRecord, now: &'a [(i32, u64)]) -> &'a [(i32, u64)] {
    match &record.baseline {
        Some(baseline) => baseline,
        None if record.process == ChatProcess::On => now,
        None => &[],
    }
}

/// A command line as it is shown: without a token, and with what hides written out.
pub(crate) fn line(command: &str) -> String {
    let command = visible(&mask_known_tokens(command));
    command.chars().take(LINE).collect()
}
