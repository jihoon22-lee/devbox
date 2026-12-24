//! The environment check's look at the tools: every name is looked up once, the five agent CLIs
//! first, and each agent CLI found is asked for its version.
use super::{OsProbe, runner};
use devbox_agents::{
    command_path::{self, CommandSource, LookupCache, ShellAnswer, ShellProbe},
    shell_lookup::BothPlaces,
};
use devbox_protocol::system::ToolPlace;
use devbox_tools::doctor::{AgentCommand, AgentTool, ProbeIssue, Probed};
use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

/// The tools of the other `tool.*` rows. Rust is two programs.
const OTHERS: [&str; 8] = [
    "git", "gh", "node", "pnpm", "tmux", "cargo", "rustc", "docker",
];

/// One check's look.
pub(super) struct Look {
    /// In the order of [`names`]; `None` for a program this check does not look for.
    pub(super) places: Vec<Option<BothPlaces>>,
    /// In the order of [`AgentTool::ALL`].
    pub(super) agents: Vec<Option<AgentCommand>>,
}

fn names() -> Vec<&'static str> {
    AgentTool::ALL
        .map(AgentTool::binary)
        .into_iter()
        .chain(OTHERS)
        .collect()
}

impl OsProbe {
    /// This check's look, made once, on first use. One check uses one `PATH`.
    fn look(&self, path: &str) -> Probed<&Look> {
        self.look
            .get_or_init(|| {
                let wanted = self.wanted.get().cloned().unwrap_or_else(names);
                look_up(&wanted, path, &self.shell, &self.lookups)
            })
            .as_ref()
            .map_err(|issue| *issue)
    }

    pub(super) fn agent_cli(&self, agent: AgentTool, path: &str) -> Probed<Option<AgentCommand>> {
        let index = AgentTool::ALL
            .iter()
            .position(|tool| *tool == agent)
            .ok_or(ProbeIssue::Unavailable)?;
        let look = self.look(path)?;
        match look.agents.get(index).cloned().flatten() {
            Some(found) => Ok(Some(found)),
            // Not in the shell, and the service `PATH` was not seen: nothing is known.
            None if look
                .places
                .get(index)
                .and_then(Option::as_ref)
                .is_some_and(|p| p.service.is_err()) =>
            {
                Err(ProbeIssue::Timeout)
            }
            None => Ok(None),
        }
    }

    /// Narrows this check's look to `programs`.
    pub(super) fn only_look_for(&self, programs: &[&str]) {
        let wanted = names()
            .into_iter()
            .filter(|name| programs.contains(name))
            .collect();
        let _ = self.wanted.set(wanted);
    }

    /// The service `PATH`'s and the interactive shell's places of `program`. One file under two
    /// names is written on both sides as the one Devbox runs.
    pub(super) fn places(&self, program: &str, path: &str) -> Probed<(ToolPlace, ToolPlace)> {
        let index = names()
            .iter()
            .position(|name| *name == program)
            .ok_or(ProbeIssue::Unavailable)?;
        let found = self
            .look(path)?
            .places
            .get(index)
            .and_then(Option::as_ref)
            .ok_or(ProbeIssue::Unavailable)?;
        let mut login = found.service.clone().map_err(|_| ProbeIssue::Timeout)?;
        let mut shell = found.shell.clone();
        if let (Some(service), ShellAnswer::Answered(Some(interactive))) = (&mut login, &mut shell)
            && same_file(service, interactive)
        {
            if AgentTool::ALL.iter().any(|a| a.binary() == program) {
                service.clone_from(interactive);
            } else {
                interactive.clone_from(service);
            }
        }
        let place = |path: Option<PathBuf>| match path {
            Some(path) => ToolPlace::Found {
                path: path.display().to_string(),
            },
            None => ToolPlace::Missing,
        };
        let interactive = match shell {
            ShellAnswer::Answered(path) => place(path),
            ShellAnswer::NoAnswer => ToolPlace::NoAnswer,
        };
        Ok((place(login), interactive))
    }
}

/// Looks `wanted`, in the order of [`names`], up afresh with one shell, and asks each agent CLI for
/// its version. The shell's fresh answers replace the ones in `cache`, so the next task start uses
/// a CLI installed since; a lookup the shell did not answer leaves the cached one as it was.
pub(super) fn look_up(
    wanted: &[&str],
    path: &str,
    shell: &impl ShellProbe,
    cache: &LookupCache,
) -> Probed<Look> {
    let path = OsString::from(path);
    runner::block_on(async {
        let mut found = cache.look_all(wanted, &path, shell).await.into_iter();
        let places: Vec<_> = names()
            .iter()
            .map(|name| wanted.contains(name).then(|| found.next()).flatten())
            .collect();
        let agents = places.iter().take(AgentTool::ALL.len());
        let agents = futures::future::join_all(agents.map(|places| async {
            match places {
                Some(places) => one(places, &path).await,
                None => None,
            }
        }))
        .await;
        Ok(Look { places, agents })
    })
}

async fn one(places: &BothPlaces, path: &OsStr) -> Option<AgentCommand> {
    let found = places.resolved()?;
    let version = command_path::version(&found.program, path).await;
    let login = places
        .service
        .clone()
        .ok()
        .flatten()
        .filter(|login| !same_file(login, &found.program));
    Some(AgentCommand {
        path: found.program.display().to_string(),
        interactive: found.source == CommandSource::InteractiveShell,
        version,
        login_path: login.map(|login| login.display().to_string()),
    })
}

/// Two names for one installed CLI (a symlink, say) are not two different CLIs.
fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

#[cfg(test)]
#[path = "agent_cli_tests.rs"]
mod tests;
