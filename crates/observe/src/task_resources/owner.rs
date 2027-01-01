//! Only the daemon constructs these inputs. They are never deserialized from the RPC request.
use super::{ResourceAttribution, ResourceStatus, TaskResourceKind, TaskResourcesQuery};
use crate::{UserUnitKind, units};
use devbox_core::agent_scope::AgentScope;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::time::Instant;

#[derive(Clone)]
pub struct ResourceAccounting {
    pub unit: String,
    pub control_group: String,
    pub invocation: String,
    pub cpu_ns: Option<u64>,
    pub memory_bytes: Option<u64>,
}

type PaneCheck = std::pin::Pin<Box<dyn Future<Output = bool> + Send>>;

pub enum ResourceOwner {
    Scope(ResourceAccounting),
    Run { unit: String, attempt: String },
    Session { pane_pid: u32, confirm: PaneCheck },
    UserUnit { directory: PathBuf },
    Inactive,
    Unavailable,
}

pub(super) enum Target {
    Group(ResourceAttribution, ResourceAccounting),
    Pane(u32),
}

pub(super) enum Recheck {
    Pane(PaneCheck),
    Group(Option<(PathBuf, Option<PathBuf>)>),
}

impl Recheck {
    /// Commit only a scan bracketed by two observations of the same host identity.
    pub(super) async fn finish(
        self,
        mut reading: super::Reading,
        systemctl: &Path,
        proc: &crate::ProcFs,
    ) -> Option<super::Reading> {
        reading.epoch.as_ref()?;
        match self {
            Self::Pane(confirm) => confirm.await.then_some(reading),
            Self::Group(dirs) => {
                let earlier = reading.accounting.as_ref()?;
                let text = show(systemctl, &earlier.unit).await?;
                let at = (proc.clock)();
                let dirs = dirs
                    .as_ref()
                    .map(|(dir, real)| (dir.as_path(), real.as_deref()));
                let Target::Group(_, current) =
                    from_show(&earlier.unit, &text, Some(&earlier.invocation), dirs).ok()?
                else {
                    return None;
                };
                if earlier.control_group != current.control_group {
                    return None;
                }
                if current.cpu_ns.is_none() || current.memory_bytes.is_none() {
                    reading.status = ResourceStatus::Partial;
                }
                reading.counter_ms = Some(at);
                reading.accounting = Some(current);
                Some(reading)
            }
        }
    }
}

type Read = Result<Target, ResourceStatus>;

fn group(attribution: ResourceAttribution, accounting: ResourceAccounting) -> Read {
    let invocation = &accounting.invocation;
    let path = &accounting.control_group;
    if invocation.len() != 32
        || !invocation.bytes().all(|b| b.is_ascii_hexdigit())
        || invocation.bytes().all(|b| b == b'0')
        || path.len() > 4096
        || path.chars().any(char::is_control)
        || !path.starts_with('/')
        || path.rsplit('/').next() != Some(accounting.unit.as_str())
        || path[1..]
            .split('/')
            .any(|part| matches!(part, "" | "." | ".."))
    {
        return Err(ResourceStatus::Unavailable);
    }
    Ok(Target::Group(attribution, accounting))
}

impl ResourceOwner {
    pub(super) async fn resolve(
        self,
        query: &TaskResourcesQuery,
        systemctl: &Path,
    ) -> Result<(Target, Recheck), ResourceStatus> {
        use ResourceStatus::Unavailable;
        match (self, query.kind) {
            (Self::Inactive, _) => Err(ResourceStatus::Inactive),
            (Self::Session { pane_pid, confirm }, TaskResourceKind::Terminal)
                if (2..=i32::MAX as u32).contains(&pane_pid) =>
            {
                Ok((Target::Pane(pane_pid), Recheck::Pane(confirm)))
            }
            (Self::Scope(accounting), TaskResourceKind::Agent)
                if AgentScope::parse(&accounting.unit).is_some_and(|s| s.id == query.id) =>
            {
                group(ResourceAttribution::Scope, accounting)
                    .map(|target| (target, Recheck::Group(None)))
            }
            (Self::Run { unit, attempt }, TaskResourceKind::Run)
                if units::unit_kind(&unit) == Some(UserUnitKind::Service)
                    && unit.ends_with(&format!("-run-{}.service", query.id)) =>
            {
                let text = show(systemctl, &unit).await.ok_or(Unavailable)?;
                from_show(&unit, &text, Some(&attempt), None)
                    .map(|target| (target, Recheck::Group(None)))
            }
            (Self::UserUnit { directory }, TaskResourceKind::Unit)
                if units::unit_kind(&query.id) == Some(UserUnitKind::Service)
                    && !units::devbox_unit(&query.id) =>
            {
                let text = show(systemctl, &query.id).await.ok_or(Unavailable)?;
                let canonical = tokio::fs::canonicalize(&directory).await.ok();
                let target = from_show(
                    &query.id,
                    &text,
                    None,
                    Some((&directory, canonical.as_deref())),
                )?;
                Ok((target, Recheck::Group(Some((directory, canonical)))))
            }
            _ => Err(Unavailable),
        }
    }
}

async fn show(systemctl: &Path, name: &str) -> Option<String> {
    let args = [
        "--user",
        "show",
        "--no-pager",
        "--property=Id,LoadState,ActiveState,FragmentPath,ControlGroup,InvocationID,CPUUsageNSec,MemoryCurrent",
        "--",
        name,
    ];
    let deadline = Instant::now() + Duration::from_secs(2);
    match units::run(systemctl, &args, deadline, 16 * 1024)
        .await
        .ok()?
    {
        units::Cli::Finished {
            success: true,
            stdout,
        } => String::from_utf8(stdout).ok(),
        _ => None,
    }
}

/// The current invocation and control group are read together. A restart with the
/// same service name must not inherit the previous run's counters.
pub(super) fn from_show(
    name: &str,
    text: &str,
    attempt: Option<&str>,
    directories: Option<(&Path, Option<&Path>)>,
) -> Read {
    use ResourceStatus::Unavailable;
    let mut fields = HashMap::new();
    for line in text.lines().filter(|line| !line.is_empty()) {
        let (key, value) = line.split_once('=').ok_or(Unavailable)?;
        if fields.insert(key, value).is_some() {
            return Err(Unavailable);
        }
    }
    if fields.get("Id") != Some(&name) || fields.get("LoadState") != Some(&"loaded") {
        return Err(Unavailable);
    }
    if let Some((dir, canonical)) = directories {
        let owned = units::parse_show_with_canonical(text, dir, canonical, &[], None);
        if !matches!(owned.as_slice(),[u] if u.name==name && u.kind==UserUnitKind::Service) {
            return Err(Unavailable);
        }
    }
    match fields.get("ActiveState").copied() {
        Some("active") => {}
        Some("inactive" | "failed") if directories.is_some() => {
            return Err(ResourceStatus::Inactive);
        }
        _ => return Err(Unavailable),
    }
    let invocation = *fields.get("InvocationID").ok_or(Unavailable)?;
    if attempt.is_some_and(|expected| expected != invocation) {
        return Err(Unavailable);
    }
    let counter = |key: &str| {
        fields
            .get(key)?
            .parse::<u64>()
            .ok()
            .filter(|v| *v != u64::MAX)
    };
    group(
        ResourceAttribution::Unit,
        ResourceAccounting {
            unit: name.into(),
            control_group: fields.get("ControlGroup").ok_or(Unavailable)?.to_string(),
            invocation: invocation.into(),
            cpu_ns: counter("CPUUsageNSec"),
            memory_bytes: counter("MemoryCurrent"),
        },
    )
}
