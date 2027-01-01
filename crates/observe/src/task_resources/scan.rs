//! One bounded proc pass. Only a verified member's socket links are read.
use super::{Reading, ResourceAttribution, ResourceStatus, owner::Target};
use crate::{
    host::{ProcFs, pids, read_text},
    processes::{Stat, parse_stat},
    termination::strict_tables,
};
use nix::unistd::Uid;
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    os::unix::fs::MetadataExt,
    path::Path,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

const MAX_PROCESSES: usize = 128;
const MAX_FDS: usize = 32768;
const MAX_PORTS: usize = 128;
const MAX_RECORD: usize = 64 * 1024;

pub(super) struct Row {
    pub pid: u32,
    pub parent: u32,
    pub started: u64,
    pub start_time_ms: u64,
    pub cpu_ticks: u64,
    pub memory: u64,
    pub name: Option<String>,
}

/// The program sets comm, which can contain private text. Only exact fixed labels are shown.
fn label(name: &str) -> Option<String> {
    const KNOWN: &[&str] = &[
        "bash",
        "sh",
        "zsh",
        "fish",
        "git",
        "rg",
        "make",
        "ninja",
        "cc",
        "clang",
        "gcc",
        "ld",
        "rustc",
        "rustdoc",
        "rust-analyzer",
        "cargo",
        "clippy-driver",
        "node",
        "nodejs",
        "npm",
        "pnpm",
        "yarn",
        "bun",
        "deno",
        "vite",
        "esbuild",
        "vitest",
        "python",
        "python3",
        "java",
        "go",
        "ruby",
        "dotnet",
        "docker",
        "tmux",
        "chrome",
        "chromium",
        "firefox",
        "msedge",
        "playwright",
        "WebKitWebProcess",
        "codex",
        "claude",
        "opencode",
        "agy",
        "pi",
    ];
    KNOWN.contains(&name).then(|| name.to_owned())
}

struct Process {
    stat: Stat,
    parent: u32,
    session: u32,
    tty: i32,
}

enum Entry {
    Ended,
    Live(Process),
}

/// An unreadable candidate still owned by this user may be a member. A zombie cannot be.
fn process(dir: &Path, pid: u32) -> Option<Entry> {
    let line = read_text(&dir.join("stat"), MAX_RECORD).ok()?;
    if line.split_once(' ')?.0.parse::<u32>().ok()? != pid {
        return None;
    }
    let mut rest = line.rsplit_once(')')?.1.split_whitespace();
    if matches!(rest.next()?, "Z" | "X" | "x") {
        return Some(Entry::Ended);
    }
    Some(Entry::Live(Process {
        stat: parse_stat(&line)?,
        parent: rest.next()?.parse().ok()?,
        session: rest.nth(1)?.parse().ok()?,
        tty: rest.next()?.parse().ok()?,
    }))
}

fn owned(dir: &Path) -> bool {
    fs::metadata(dir).is_ok_and(|m| m.uid() == Uid::effective().as_raw())
}

fn below(dir: &Path, group: &str) -> Option<bool> {
    let text = read_text(&dir.join("cgroup"), MAX_RECORD).ok()?;
    let path = text.lines().find_map(|line| line.strip_prefix("0::"))?;
    Some(
        path == group
            || path
                .strip_prefix(group)
                .is_some_and(|suffix| suffix.starts_with('/')),
    )
}

enum Membership<'a> {
    Session { pid: u32, start: u64, tty: i32 },
    Group(&'a str),
}

impl Membership<'_> {
    fn includes(&self, p: &Process) -> bool {
        match self {
            Self::Session { pid, start, tty } => {
                p.session == *pid && p.tty == *tty && p.stat.start_ticks >= *start
            }
            Self::Group(_) => true,
        }
    }
}

struct Budget<'a> {
    cancel: &'a CancellationToken,
    stop: Instant,
    fds: usize,
    limited: bool,
    partial: bool,
}

impl Budget<'_> {
    fn expired(&self) -> bool {
        self.cancel.is_cancelled() || Instant::now() >= self.stop
    }

    fn ports(&mut self, dir: &Path, wanted: &HashMap<u64, u16>) -> BTreeSet<u16> {
        let mut ports = BTreeSet::new();
        if self.fds >= MAX_FDS {
            self.limited = true;
            return ports;
        }
        let Ok(fds) = fs::read_dir(dir.join("fd")) else {
            self.partial = true;
            return ports;
        };
        for entry in fds {
            if self.fds >= MAX_FDS || self.expired() {
                self.limited = true;
                break;
            }
            self.fds += 1;
            let Ok(path) = entry.and_then(|file| fs::read_link(file.path())) else {
                self.partial = true;
                continue;
            };
            let socket = path
                .to_str()
                .and_then(|s| s.strip_prefix("socket:["))
                .and_then(|s| s.strip_suffix(']'))
                .and_then(|s| s.parse::<u64>().ok());
            if let Some(port) = socket.and_then(|i| wanted.get(&i)) {
                ports.insert(*port);
                if ports.len() > MAX_PORTS {
                    self.limited = true;
                    break;
                }
            }
        }
        ports
    }
}

fn anchor(proc: &ProcFs, pid: u32) -> Option<(u64, i32)> {
    let dir = proc.root.join(pid.to_string());
    let Entry::Live(p) = process(&dir, pid)? else {
        return None;
    };
    (owned(&dir) && p.session == pid && p.tty != 0).then_some((p.stat.start_ticks, p.tty))
}

pub(super) fn read(proc: &ProcFs, target: Target, cancel: &CancellationToken) -> Option<Reading> {
    let boot = proc.boot_ms().ok()?;
    let mut budget = Budget {
        cancel,
        stop: Instant::now() + Duration::from_millis(1250),
        fds: 0,
        limited: false,
        partial: false,
    };
    let (membership, attribution, epoch) = match &target {
        Target::Pane(pid) => {
            let (start, tty) = anchor(proc, *pid)?;
            (
                Membership::Session {
                    pid: *pid,
                    start,
                    tty,
                },
                ResourceAttribution::Session,
                format!("{pid}:{start}:{tty}"),
            )
        }
        Target::Group(attr, accounting) => (
            Membership::Group(&accounting.control_group),
            *attr,
            format!("{}:{}", accounting.unit, accounting.invocation),
        ),
    };
    // A closed or unreadable socket table must never be reported as a verified free port.
    let tables = strict_tables(&proc.root);
    budget.partial |= tables.is_none();
    let wanted: HashMap<_, _> = tables
        .into_iter()
        .flatten()
        .map(|row| (row.inode, row.port))
        .collect();
    let mut ports = BTreeSet::new();
    let mut rows = Vec::new();
    let mut incomplete = false;
    for pid in pids(&proc.root).ok()? {
        if budget.expired() {
            budget.limited = true;
            incomplete = true;
            break;
        }
        let dir = proc.root.join(pid.to_string());
        if let Membership::Group(group) = membership {
            match below(&dir, group) {
                Some(true) => {}
                Some(false) => continue,
                None => {
                    incomplete |= owned(&dir);
                    continue;
                }
            }
        }
        let before = match process(&dir, pid) {
            Some(Entry::Live(process)) => process,
            Some(Entry::Ended) => continue,
            None => {
                incomplete |= owned(&dir);
                continue;
            }
        };
        if !membership.includes(&before) {
            continue;
        }
        if !owned(&dir) {
            incomplete = true;
            continue;
        }
        if rows.len() == MAX_PROCESSES {
            incomplete = true;
            budget.limited = true;
            break;
        }
        let found = if wanted.is_empty() {
            BTreeSet::new()
        } else {
            budget.ports(&dir, &wanted)
        };
        // A PID or cgroup could have changed while the descriptors were being inspected.
        let Some(Entry::Live(after)) = process(&dir, pid) else {
            incomplete = true;
            continue;
        };
        if before.stat.start_ticks != after.stat.start_ticks
            || !membership.includes(&after)
            || !owned(&dir)
            || matches!(membership,Membership::Group(group) if below(&dir,group)!=Some(true))
        {
            incomplete = true;
            continue;
        }
        rows.push(Row {
            pid,
            parent: after.parent,
            started: after.stat.start_ticks,
            cpu_ticks: after.stat.cpu_ticks,
            start_time_ms: proc.start_ms(boot, after.stat.start_ticks),
            memory: after.stat.rss_pages.saturating_mul(proc.page_size),
            name: label(&after.stat.name),
        });
        for port in found {
            if ports.len() >= MAX_PORTS && !ports.contains(&port) {
                budget.limited = true;
                break;
            }
            ports.insert(port);
        }
    }
    if cancel.is_cancelled() || rows.is_empty() {
        return None;
    }
    if let Membership::Session { pid, start, tty } = membership
        && anchor(proc, pid) != Some((start, tty))
    {
        return None;
    }
    let status = if budget.partial || budget.limited || incomplete {
        ResourceStatus::Partial
    } else {
        ResourceStatus::Observed
    };
    Some(Reading {
        status,
        ports_complete: status == ResourceStatus::Observed,
        process_ms: (proc.clock)(),
        counter_ms: None,
        attribution,
        epoch: Some(epoch),
        accounting: match target {
            Target::Group(_, accounting) => Some(accounting),
            Target::Pane(_) => None,
        },
        processes: rows,
        ports: ports.into_iter().collect(),
        incomplete_processes: incomplete,
        limited: budget.limited,
    })
}
