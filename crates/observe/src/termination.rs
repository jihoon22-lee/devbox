//! Observation after a signal. A receipt says the kernel accepted it, nothing about
//! eventual process exit or the current occupants of the old TCP ports.
use crate::{
    ObserveError, ObserveService, ProcFs, R,
    host::read_text,
    ports::{TcpRow, parse_net_tcp, socket_inode_to_pid},
    processes::parse_stat,
};
use devbox_protocol::Internal;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs,
    io::ErrorKind,
    path::Path,
};
use ts_rs::TS;

const MAX_PORTS: usize = 128;
const MAX_BINDINGS: usize = 512;
/// Keeps a socket inherited by a sibling distinct from a newly bound port.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PortBinding {
    pub port: u16,
    pub inode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerminationQuery {
    pub pid: u32,
    pub start_time_ms: u64,
    /// None when the process's sockets could not be established before the signal.
    pub ports: Option<Vec<u16>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub bindings: Option<Vec<PortBinding>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ProcessResolution {
    Alive,
    Exited,
    Replaced,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PortState {
    Listening,
    Released,
    Reused,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PortResolution {
    pub port: u16,
    pub state: PortState,
    pub pid: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TerminationStatus {
    pub process: ProcessResolution,
    pub ports: Option<Vec<PortResolution>>,
    pub observed_ms: i64,
}

/// Absence is useful only for complete snapshots. The ordinary port viewer
/// deliberately tolerates missing families and broken rows.
pub(crate) fn strict_tables(root: &Path) -> Option<Vec<TcpRow>> {
    let mut rows = Vec::new();
    for (file, ipv6) in [("tcp", false), ("tcp6", true)] {
        let text = read_text(&root.join("net").join(file), 4 * 1024 * 1024).ok()?;
        let mut lines = text.lines();
        let header = lines.next()?;
        if !header.contains("local_address") || !header.contains("inode") || !text.ends_with('\n') {
            return None;
        }
        let mut count = 0usize;
        for line in lines {
            let state = line.split_whitespace().nth(3)?;
            if state.len() != 2 || !state.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            if state.eq_ignore_ascii_case("0A") {
                count += 1;
            }
        }
        let family = parse_net_tcp(&text, ipv6);
        if family.len() != count || family.iter().any(|x| x.inode == 0 || x.port == 0) {
            return None;
        }
        rows.extend(family);
    }
    Some(rows)
}

fn sockets_of(proc: &ProcFs, pid: u32) -> Option<HashSet<u64>> {
    let dir = proc.root.join(pid.to_string());
    let net = fs::read_link(dir.join("ns/net")).ok()?;
    if net != fs::read_link(proc.root.join("self/ns/net")).ok()? {
        return None;
    }
    let mut sockets = HashSet::new();
    for (i, fd) in fs::read_dir(dir.join("fd")).ok()?.enumerate() {
        if i >= 65536 {
            return None;
        }
        let target = fs::read_link(fd.ok()?.path()).ok()?;
        if let Some(link) = target.to_str().and_then(|s| s.strip_prefix("socket:[")) {
            sockets.insert(link.strip_suffix(']')?.parse::<u64>().ok()?);
        }
    }
    (net == fs::read_link(dir.join("ns/net")).ok()?).then_some(sockets)
}

fn observe_ports(
    proc: &ProcFs,
    pid: u32,
    expect: Option<&crate::ExpectedListener>,
) -> Option<(crate::KillResult, bool)> {
    let sockets = sockets_of(proc, pid)?;
    let tables = if sockets.is_empty() {
        vec![]
    } else {
        strict_tables(&proc.root)?
    };
    let mut ports = BTreeSet::new();
    let mut seen = expect.is_none();
    let live = sockets_of(proc, pid)?;
    if sockets != live {
        return None;
    }
    for row in &tables {
        if live.contains(&row.inode) {
            ports.insert(row.port);
            seen |= expect.is_some_and(|e| e.port == row.port && e.addr == row.addr);
        }
    }
    if ports.len() > MAX_PORTS {
        return None;
    }
    let bindings: Vec<_> = tables
        .iter()
        .filter(|row| ports.contains(&row.port))
        .map(|row| PortBinding {
            port: row.port,
            inode: row.inode.to_string(),
        })
        .take(MAX_BINDINGS + 1)
        .collect();
    let receipt = crate::KillResult {
        pid,
        ports: Some(ports.into_iter().collect()),
        bindings: (bindings.len() <= MAX_BINDINGS).then_some(bindings),
    };
    Some((receipt, seen))
}

pub(crate) fn before_signal(
    proc: &ProcFs,
    pid: u32,
    expect: Option<&crate::ExpectedListener>,
) -> R<crate::KillResult> {
    if expect.is_some_and(|e| e.port == 0 || e.addr.parse::<std::net::IpAddr>().is_err()) {
        return Err(ObserveError::InvalidInput.into());
    }
    match observe_ports(proc, pid, expect) {
        Some((receipt, true)) => Ok(receipt),
        Some((_, false)) => Err(ObserveError::StateChanged.into()),
        None if expect.is_some() => Err(ObserveError::SourceUnavailable.into()),
        None => Ok(crate::KillResult {
            pid,
            ports: None,
            bindings: None,
        }),
    }
}
#[cfg(test)]
fn owned_ports(proc: &ProcFs, pid: u32) -> Option<Vec<u16>> {
    before_signal(proc, pid, None).ok()?.ports
}

fn process_state(proc: &ProcFs, p: &TerminationQuery, boot: Option<u64>) -> ProcessResolution {
    use ProcessResolution::{Alive, Exited, Replaced, Unknown};
    let Some(boot) = boot else { return Unknown };
    let root = proc.root.join(p.pid.to_string());
    let text = match read_text(&root.join("stat"), 65536) {
        Ok(text) => text,
        Err(error)
            if error.kind() == ErrorKind::NotFound && matches!(root.try_exists(), Ok(false)) =>
        {
            return Exited;
        }
        Err(_) => return Unknown,
    };
    let Some(stat) = parse_stat(&text) else {
        return Unknown;
    };
    if proc.start_ms(boot, stat.start_ticks) != p.start_time_ms {
        return Replaced;
    }
    match text
        .rsplit_once(')')
        .and_then(|(_, tail)| tail.split_whitespace().next())
    {
        Some("Z" | "X" | "x") => Exited,
        Some("R" | "S" | "D" | "T" | "t" | "K" | "W" | "P" | "I") => Alive,
        _ => Unknown,
    }
}

type Listeners = HashMap<u16, BTreeSet<(String, u64)>>;
fn listeners(proc: &ProcFs, ports: &[u16]) -> Option<Listeners> {
    let mut by_port = Listeners::new();
    for row in strict_tables(&proc.root)? {
        if ports.contains(&row.port) {
            by_port
                .entry(row.port)
                .or_default()
                .insert((row.addr, row.inode));
        }
    }
    Some(by_port)
}

fn port_states(
    proc: &ProcFs,
    ports: &[u16],
    query: &TerminationQuery,
    boot: Option<u64>,
) -> Vec<PortResolution> {
    if ports.is_empty() {
        return vec![];
    }
    let before = listeners(proc, ports);
    let wanted: Vec<_> = before
        .iter()
        .flat_map(|table| table.values())
        .flatten()
        .map(|(_, inode)| *inode)
        .collect();
    let owners = if wanted.is_empty() {
        None
    } else {
        socket_inode_to_pid(&proc.root, &wanted).ok()
    };
    let own = if !wanted.is_empty() && process_state(proc, query, boot) == ProcessResolution::Alive
    {
        sockets_of(proc, query.pid)
            .filter(|_| process_state(proc, query, boot) == ProcessResolution::Alive)
    } else {
        None
    };
    let after = before.as_ref().and_then(|_| listeners(proc, ports));
    ports
        .iter()
        .map(|&port| {
            let unknown = PortResolution {
                port,
                state: PortState::Unknown,
                pid: None,
            };
            let (Some(first), Some(last)) = (&before, &after) else {
                return unknown;
            };
            if first.get(&port) != last.get(&port) {
                return unknown;
            }
            let Some(live) = last.get(&port) else {
                return PortResolution {
                    port,
                    state: PortState::Released,
                    pid: None,
                };
            };
            if own
                .as_ref()
                .is_some_and(|held| live.iter().any(|(_, inode)| held.contains(inode)))
            {
                return PortResolution {
                    port,
                    state: PortState::Listening,
                    pid: Some(query.pid),
                };
            }
            let (Some(boot), Some(owners)) = (boot, owners.as_ref()) else {
                return unknown;
            };
            let mut known = None;
            for (_, inode) in live {
                let Some((pid, Some(stat))) = owners.get(inode) else {
                    return unknown;
                };
                let original = *pid == query.pid
                    && proc.start_ms(boot, stat.start_ticks) == query.start_time_ms;
                let inherited = query.bindings.as_ref().is_some_and(|list| {
                    list.iter()
                        .any(|b| b.port == port && b.inode.parse::<u64>().ok() == Some(*inode))
                });
                if original || inherited {
                    return PortResolution {
                        port,
                        state: PortState::Listening,
                        pid: Some(*pid),
                    };
                }
                known = Some(*pid);
            }
            if !query
                .bindings
                .as_ref()
                .is_some_and(|list| list.iter().any(|b| b.port == port))
            {
                return unknown;
            }
            PortResolution {
                port,
                state: PortState::Reused,
                pid: known,
            }
        })
        .collect()
}
// A shared socket can outlive the owner selected by the first descriptor scan.
fn reconcile_owner(pid: u32, state: ProcessResolution, rows: &mut [PortResolution]) {
    if matches!(
        state,
        ProcessResolution::Exited | ProcessResolution::Unknown
    ) {
        for row in rows {
            if row.pid == Some(pid) {
                row.pid = None;
            }
        }
    }
}
fn inspect(proc: &ProcFs, p: &TerminationQuery) -> R<TerminationStatus> {
    if p.pid == 0
        || p.pid > i32::MAX as u32
        || p.start_time_ms == 0
        || p.bindings.as_ref().is_some_and(|items| {
            items.len() > MAX_BINDINGS
                || items.iter().any(|b| {
                    b.inode.len() > 20
                        || b.inode.parse::<u64>().unwrap_or(0) == 0
                        || !p
                            .ports
                            .as_ref()
                            .is_some_and(|ports| ports.contains(&b.port))
                })
        })
        || p.ports.as_ref().is_some_and(|ports| {
            ports.len() > MAX_PORTS
                || ports.contains(&0)
                || ports.iter().collect::<HashSet<_>>().len() != ports.len()
        })
    {
        return Err(ObserveError::InvalidInput.into());
    }
    let boot = proc.boot_ms().ok();
    let mut ports = p
        .ports
        .as_ref()
        .map(|ports| port_states(proc, ports, p, boot));
    let process = process_state(proc, p, boot);
    if let Some(rows) = ports.as_mut() {
        reconcile_owner(p.pid, process, rows);
    }
    Ok(TerminationStatus {
        process,
        ports,
        observed_ms: chrono::Utc::now().timestamp_millis(),
    })
}
impl ObserveService {
    pub async fn termination_status(&self, p: TerminationQuery) -> R<TerminationStatus> {
        let permit = self
            .host_slots
            .clone()
            .acquire_owned()
            .await
            .internal("acquire process observation")?;
        let proc = self.proc.clone();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            inspect(&proc, &p)
        })
        .await
        .internal("observe termination")?
    }
}

#[cfg(test)]
mod tests;
