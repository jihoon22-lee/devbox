//! The processes of a task and which of them are work of the user. It only reads: `/proc`, and
//! the `cgroup.procs` of the task's scopes.

use super::model::{ChatProcess, ChatRecord};
use crate::{state::AgentEvent, tool_lifecycle::Phase};
use devbox_harness::{adapter::Helper, model::text::visible};
use devbox_secrets::patterns::mask_known_tokens;
use nix::errno::Errno;
use std::{
    collections::{BTreeSet, HashMap},
    io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

/// The longest line of a process that is shown.
const LINE: usize = 200;
/// The flag in `/proc/<pid>/stat` of a process that is about to end (`PF_EXITING`).
const EXITING: u32 = 4;

pub(crate) struct Proc {
    pub pid: i32,
    /// The start time of `/proc/<pid>/stat`, which tells the process from a later one.
    pub started: u64,
    pub ppid: i32,
    pub session: i32,
    /// As the kernel calls it (`comm`).
    pub name: String,
    pub command: String,
    /// It is about to end, and shows its environment to nobody any more.
    exiting: bool,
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
        let session = fields.get(3)?.parse().ok()?;
        let flags: u32 = fields.get(6)?.parse().ok()?;
        let started = fields.get(19)?.parse().ok()?;
        Some((name.to_owned(), ended, ppid, session, flags, started))
    });
    let Some((name, ended, ppid, session, flags, started)) = read else {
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
        session,
        command: if command.is_empty() {
            name.clone()
        } else {
            command
        },
        name,
        exiting: flags & EXITING != 0,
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

/// The processes of a task without scopes.
pub(crate) struct Named {
    /// Those whose environment names this task of this instance.
    pub procs: Vec<Proc>,
    /// There can be more: a process of this user that does not show its environment started since
    /// the first of them, in the same cgroup. Older ones, and those of a login or a container, are
    /// always there.
    pub hidden: bool,
}

/// `user`: whose processes are read.
pub(crate) fn of_task(proc_root: &Path, instance: &str, id: &str, user: u32) -> io::Result<Named> {
    let wanted = [
        format!("DEVBOX_AGENT_ID={id}"),
        format!("DEVBOX_INSTANCE={instance}"),
    ];
    let (mut pids, mut closed) = (BTreeSet::new(), BTreeSet::new());
    for entry in std::fs::read_dir(proc_root)? {
        let name = entry?.file_name();
        let Some(pid) = name.to_str().and_then(|name| name.parse().ok()) else {
            continue;
        };
        let folder = proc_root.join(name);
        let environ = match std::fs::read(folder.join("environ")) {
            Ok(environ) => environ,
            // Another user's, or one of this user's that hides it.
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                let found = unless_ended(std::fs::metadata(folder))?;
                if found.is_some_and(|found| found.uid() == user) {
                    closed.insert(pid);
                }
                continue;
            }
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
    let procs = processes(proc_root, pids)?;
    let mut hidden = false;
    if let Some(first) = procs.first() {
        let cgroup = |proc: &Proc| {
            let path = proc_root.join(proc.pid.to_string()).join("cgroup");
            unless_ended(std::fs::read(path))
        };
        let of_task = cgroup(first)?;
        for proc in processes(proc_root, closed)? {
            hidden |= proc.started >= first.started && !proc.exiting && cgroup(&proc)? == of_task;
        }
    }
    Ok(Named { procs, hidden })
}

/// What is not work among the processes of a task.
pub(crate) struct Own<'a> {
    pub instance: &'a str,
    pub task: &'a str,
    /// The tool of the present generation.
    pub tool: Option<(i32, u64)>,
    /// What the tool had started before the first instruction.
    pub baseline: &'a [(i32, u64)],
    pub helpers: &'a [Helper],
}

/// The generation whose host `proc` is. Its command line ends with these words
/// (`AgentsService::start_host`), also as long as `systemd-run` has not made way for it.
pub(crate) fn host_generation(proc: &Proc, instance: &str, task: &str) -> Option<u32> {
    let words = format!(" --instance {instance} agent-host --task {task} --generation ");
    proc.command.rsplit_once(&words)?.1.parse().ok()
}

/// During setup the host identifies itself in Hello. Once the tool starts
/// its direct parent is the host. Check identities around the cwd lookup.
pub(crate) fn host_in_folder(chat: &super::store::ChatRow) -> bool {
    let root = Path::new("/proc");
    let inspect = || -> io::Result<bool> {
        let tool = chat.record.tool_process;
        let host = if let Some((pid, started)) = tool {
            let Some(child) = process(root, pid)?.filter(|p| p.started == started) else {
                return Ok(false);
            };
            process(root, child.ppid)?.filter(|p| p.started <= started)
        } else if !chat.record.started
            && let Some(id) = chat.record.setup_host
        {
            process(root, id.0)?.filter(|p| p.id() == id)
        } else {
            None
        };
        let Some(host) = host else {
            return Ok(false);
        };
        let Some((_, tail)) = host.command.rsplit_once(" --instance ") else {
            return Ok(false);
        };
        let Some((instance, _)) = tail.split_once(' ') else {
            return Ok(false);
        };
        if host_generation(&host, instance, &chat.id) != Some(chat.generation) {
            return Ok(false);
        }
        let cwd = std::fs::metadata(root.join(host.pid.to_string()).join("cwd"))?;
        let folder = std::fs::metadata(&chat.record.folder)?;
        if let Some((pid, started)) = tool
            && !process(root, pid)?
                .is_some_and(|now| now.started == started && now.ppid == host.pid)
        {
            return Ok(false);
        }
        Ok((cwd.dev(), cwd.ino()) == (folder.dev(), folder.ino())
            && process(root, host.pid)?.is_some_and(|now| now.id() == host.id()))
    };
    inspect().unwrap_or(false)
}

/// What a server that came with a launcher starts this soon after itself is a part of it: three
/// seconds, in the clock ticks of `/proc`. The tool has yet to greet it then, and the model to
/// hear of it. A server without a launcher has its helpers before the first instruction.
const WITH_ITS_SERVER: u64 = 300;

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
    /// The program that a launcher of packages starts, first perhaps through a shell.
    Launched,
    /// What such a program starts. It began at this time.
    Program(u64),
    Work,
}

/// The processes that are work: neither the host, its shells and the tool, nor what the tool
/// keeps for itself, nor what it had started before the first instruction. A shared daemon may
/// already run services for another conversation, so a recognized service always counts.
pub(crate) fn work<'p>(procs: &'p [Proc], own: &Own<'_>) -> Vec<&'p Proc> {
    let by_pid: HashMap<i32, &Proc> = procs.iter().map(|proc| (proc.pid, proc)).collect();
    let is_work = |proc: &'p Proc| {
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
                // A server of the tool's settings: its program starts seconds after the launcher.
                Below::Launched if launches_package(proc) || is_shell(proc) => {
                    (Below::Launched, true)
                }
                Below::Launched => (Below::Program(proc.started), true),
                // A helper of its own. What it starts later may be what the model asked it for.
                Below::Program(since) if proc.started <= since + WITH_ITS_SERVER => {
                    (Below::Program(since), true)
                }
                _ if own.baseline.contains(&proc.id()) && launches_package(proc) => {
                    (Below::Launched, true)
                }
                _ => match own.helpers.iter().find(|of| of.name == proc.name) {
                    Some(helper) if helper.children => (Below::Helper(helper.work), true),
                    helper => (Below::Any, helper.is_some()),
                },
            };
        }
        matches!(below, Below::Work) || (!own_one && !own.baseline.contains(&proc.id()))
    };
    procs.iter().filter(|proc| is_work(proc)).collect()
}

fn is_shell(proc: &Proc) -> bool {
    matches!(proc.name.as_str(), "sh" | "dash" | "bash" | "zsh")
}

/// Whether `proc` fetches a package and runs it below itself, as the command lines of many MCP
/// servers do. No command of a model runs below one that was there before the first instruction.
fn launches_package(proc: &Proc) -> bool {
    let words: Vec<&str> = proc.command.split(' ').collect();
    // Behind the interpreter that runs a script.
    (0..2).any(|at| {
        let name = words.get(at).and_then(|word| word.rsplit('/').next());
        let then = words.get(at + 1).copied().unwrap_or_default();
        match name.map(|name| name.trim_end_matches(".js").trim_end_matches("-cli")) {
            Some("npx" | "pnpx" | "bunx" | "uvx") => true,
            Some("npm") => matches!(then, "exec" | "x"),
            Some("pnpm" | "yarn") => then == "dlx",
            Some("bun") => then == "x",
            Some("uv") => matches!(then, "run" | "tool"),
            _ => false,
        }
    })
}

/// Whether `proc` is a server that the terminal program of Codex or OpenCode starts and leaves
/// behind. The `codex app-server` of a conversation has no more words and is none.
fn is_left_server(proc: &Proc) -> bool {
    let words: Vec<&str> = proc.command.split(' ').collect();
    // Behind the interpreter that runs a script.
    (0..2).any(|at| {
        let Some((program, rest)) = words.get(at..).and_then(|words| words.split_first()) else {
            return false;
        };
        match (program.rsplit('/').next(), rest) {
            (Some("codex"), ["app-server", "daemon", ..]) => true,
            (Some("codex"), ["app-server", rest @ ..]) => rest
                .windows(2)
                .any(|pair| pair[0] == "--listen" && pair[1].starts_with("unix")),
            (Some("opencode"), ["serve", rest @ ..]) => rest.contains(&"--service"),
            _ => false,
        }
    })
}

/// The processes of a terminal without the servers that its tool leaves behind.
pub(crate) fn without_servers<'p>(procs: &'p [Proc], helpers: &[Helper]) -> Vec<&'p Proc> {
    let own = Own {
        // No process is the host or the tool of a conversation: there is none any more.
        instance: "",
        task: "",
        tool: None,
        baseline: &[],
        helpers,
    };
    let mut left = work(procs, &own);
    left.retain(|proc| !is_left_server(proc));
    left
}

/// Whether the program in the terminal of a task still runs. `phase` is what the launch has said
/// of itself: the shell around the tool says when that has ended. `procs` is `None` when not all
/// of them could be read, and what is not known counts as running.
pub(crate) fn terminal_runs(
    phase: Option<&Phase>,
    procs: Option<&[Proc]>,
    helpers: &[Helper],
) -> bool {
    !matches!(phase, Some(Phase::Ended(AgentEvent::Exited { .. })))
        && procs.is_none_or(|procs| !without_servers(procs, helpers).is_empty())
}

/// What the tool had started before the first instruction. As long as the open tool was given none
/// that is all it has started among `now`, the present generation's processes.
pub(crate) fn baseline<'a>(record: &'a ChatRecord, now: &'a [(i32, u64)]) -> &'a [(i32, u64)] {
    match &record.baseline {
        Some(baseline) => baseline,
        None if record.process == ChatProcess::On => since_tool(record, now),
        None => &[],
    }
}

/// Those of `now`, the oldest first, that started with the tool or after it. What is older is of
/// the preparation, and work of the user. Without a known tool nothing is taken for its own.
pub(super) fn since_tool<'a>(record: &ChatRecord, now: &'a [(i32, u64)]) -> &'a [(i32, u64)] {
    let Some((pid, started)) = record.tool_process else {
        return &[];
    };
    // The numbers tell apart what started in the same moment.
    let older = now.partition_point(|proc| (proc.1, proc.0) < (started, pid));
    &now[older..]
}

/// A command line as it is shown: without a token, and with what hides written out.
pub(crate) fn line(command: &str) -> String {
    let command = visible(&mask_known_tokens(command));
    command.chars().take(LINE).collect()
}
