use crate::{
    host::{ProcFs, pids, read_text},
    ports::unit_from_cgroup,
    *,
};
use nix::unistd::Uid;
use rustix::process::{Pid, Signal};
use std::{collections::HashMap, fs, os::unix::fs::MetadataExt, path::Path};

#[derive(Clone)]
pub(crate) struct Stat {
    pub name: String,
    pub cpu_ticks: u64,
    pub start_ticks: u64,
    pub rss_pages: u64,
}
pub(crate) fn parse_stat(text: &str) -> Option<Stat> {
    let begin = text.find('(')?;
    let end = text.rfind(')')?;
    let fields: Vec<_> = text.get(end + 1..)?.split_whitespace().collect();
    Some(Stat {
        name: text.get(begin + 1..end)?.to_owned(),
        cpu_ticks: fields
            .get(11)?
            .parse::<u64>()
            .ok()?
            .saturating_add(fields.get(12)?.parse().ok()?),
        start_ticks: fields.get(19)?.parse().ok()?,
        rss_pages: fields.get(21)?.parse::<i64>().ok()?.max(0) as u64,
    })
}
pub(crate) fn project_for<'a>(cwd: Option<&Path>, projects: &'a [ProjectRoot]) -> Option<&'a str> {
    devbox_core::project_root::owning_root(cwd?, projects)
}
#[derive(Default)]
pub(crate) struct ProcessSampler {
    previous: HashMap<u32, (u64, u64)>,
    sampled_ms: Option<u64>,
}
impl ProcessSampler {
    pub(crate) fn sample(
        &mut self,
        proc: &ProcFs,
        projects: &[ProjectRoot],
        runs: &[UnitRun],
        selected: Option<&str>,
    ) -> R<Vec<ProcessInfo>> {
        if selected.is_some_and(|id| !projects.iter().any(|p| p.id == id)) {
            return Err(ObserveError::ProjectNotFound.into());
        }
        let boot = proc.boot_ms()?;
        let now = (proc.clock)();
        let elapsed = self
            .sampled_ms
            .map(|before| now.saturating_sub(before))
            .unwrap_or(0);
        let mut next = HashMap::new();
        let mut result = vec![];
        for pid in pids(&proc.root)? {
            let dir = proc.root.join(pid.to_string());
            let Some(stat) = read_text(&dir.join("stat"), 65536)
                .ok()
                .and_then(|s| parse_stat(&s))
            else {
                continue;
            };
            let Ok(meta) = fs::metadata(&dir) else {
                continue;
            };
            let cwd = fs::read_link(dir.join("cwd")).ok();
            let unit = read_text(&dir.join("cgroup"), 65536)
                .ok()
                .and_then(|s| unit_from_cgroup(&s));
            let run = runs
                .iter()
                .find(|r| Some(r.unit.as_str()) == unit.as_deref());
            let delta = self
                .previous
                .get(&pid)
                .filter(|(start, _)| *start == stat.start_ticks)
                .map_or(0, |(_, ticks)| stat.cpu_ticks.saturating_sub(*ticks));
            let cpu_percent = if elapsed == 0 {
                0.0
            } else {
                delta as f64 * 100_000.0 / proc.ticks_per_second as f64 / elapsed as f64
            };
            let project_id = match run {
                // A run says who owns it: a personal one is not guessed from its folder.
                Some(run) => run.project_id.clone(),
                None => project_for(cwd.as_deref(), projects).map(str::to_owned),
            };
            next.insert(pid, (stat.start_ticks, stat.cpu_ticks));
            result.push(ProcessInfo {
                pid,
                name: stat.name,
                uid: meta.uid(),
                cwd: cwd.map(|p| p.to_string_lossy().into_owned()),
                start_time_ms: proc.start_ms(boot, stat.start_ticks),
                cpu_percent,
                rss_bytes: stat.rss_pages.saturating_mul(proc.page_size),
                unit,
                run_id: run.map(|r| r.run_id.clone()),
                project_id,
                label: run.map(|r| r.def_id.clone()),
            });
        }
        self.previous = next;
        self.sampled_ms = Some(now);
        // First the rows somebody asks for: those of the selected project, or without one those of
        // the personal runs, whose pane has no project to select.
        let asked = |p: &ProcessInfo| match selected {
            Some(_) => p.project_id.as_deref() == selected,
            None => p.run_id.is_some() && p.project_id.is_none(),
        };
        result.sort_by(|a, b| {
            asked(b)
                .cmp(&asked(a))
                .then_with(|| b.cpu_percent.total_cmp(&a.cpu_percent))
                .then(a.pid.cmp(&b.pid))
        });
        // A project's rows all stay, before the 50 busiest others. Personal ones are among the 50.
        let kept = match selected {
            Some(_) => result.partition_point(asked),
            None => 0,
        };
        result.truncate(kept + 50);
        // Keep query responses below the existing transport budget; never silently drop project rows.
        if serde_json::to_vec(&result)
            .map_err(|e| devbox_protocol::Fail::Internal(e.to_string()))?
            .len()
            > 768 * 1024
        {
            return Err(ObserveError::LimitExceeded.into());
        }
        Ok(result)
    }
}
pub(crate) struct Identity {
    pub start_time_ms: u64,
    start_ticks: u64,
    uid: u32,
}
pub(crate) fn identity(pid: u32) -> R<Identity> {
    let proc = ProcFs::default();
    let path = proc.root.join(pid.to_string());
    let stat = read_text(&path.join("stat"), 65536)
        .ok()
        .and_then(|s| parse_stat(&s))
        .ok_or(ObserveError::StateChanged)?;
    let uid = fs::metadata(path)
        .map_err(|_| ObserveError::StateChanged)?
        .uid();
    Ok(Identity {
        start_time_ms: proc.start_ms(proc.boot_ms()?, stat.start_ticks),
        start_ticks: stat.start_ticks,
        uid,
    })
}
pub(crate) fn kill_process(p: KillProcess) -> R<KillResult> {
    if p.pid == 0 || p.pid > i32::MAX as u32 {
        return Err(ObserveError::InvalidInput.into());
    }
    // Never signal init, even when the daemon itself happens to run as root.
    if p.pid == 1 {
        return Err(ObserveError::PermissionDenied.into());
    }
    let before = identity(p.pid)?;
    if before.uid != Uid::effective().as_raw() {
        return Err(ObserveError::PermissionDenied.into());
    }
    if before.start_time_ms != p.expect.start_time_ms {
        return Err(ObserveError::StateChanged.into());
    }
    let pid = Pid::from_raw(p.pid as i32).ok_or(ObserveError::InvalidInput)?;
    let signal = match p.signal {
        KillSignal::Term => Signal::TERM,
        KillSignal::Kill => Signal::KILL,
    };
    // The checked Linux task remains the target even if its number is
    // immediately reused. An unavailable handle is never retried by PID.
    let target = process_handle(pid)?;
    let receipt =
        crate::termination::before_signal(&ProcFs::default(), p.pid, p.expect.listener.as_ref())?;
    // Re-read live proc immediately before signaling. Fixture roots cannot redirect this check.
    let current = identity(p.pid)?;
    if current.uid != Uid::effective().as_raw() {
        return Err(ObserveError::PermissionDenied.into());
    }
    if current.start_ticks != before.start_ticks || current.start_time_ms != p.expect.start_time_ms
    {
        return Err(ObserveError::StateChanged.into());
    }
    send_signal(&target, signal)?;
    Ok(receipt)
}

#[cfg(target_os = "linux")]
fn signal_error(error: rustix::io::Errno) -> ObserveError {
    match error {
        rustix::io::Errno::SRCH => ObserveError::StateChanged,
        rustix::io::Errno::PERM | rustix::io::Errno::ACCESS => ObserveError::PermissionDenied,
        _ => ObserveError::SourceUnavailable,
    }
}

#[cfg(target_os = "linux")]
fn process_handle(pid: Pid) -> Result<std::os::fd::OwnedFd, ObserveError> {
    rustix::process::pidfd_open(pid, rustix::process::PidfdFlags::empty()).map_err(signal_error)
}

#[cfg(target_os = "linux")]
fn send_signal(target: &std::os::fd::OwnedFd, signal: Signal) -> Result<(), ObserveError> {
    rustix::process::pidfd_send_signal(target, signal).map_err(signal_error)
}

#[cfg(not(target_os = "linux"))]
fn process_handle(_pid: Pid) -> Result<std::os::fd::OwnedFd, ObserveError> {
    Err(ObserveError::SourceUnavailable)
}
#[cfg(not(target_os = "linux"))]
fn send_signal(_target: &std::os::fd::OwnedFd, _signal: Signal) -> Result<(), ObserveError> {
    Err(ObserveError::SourceUnavailable)
}
