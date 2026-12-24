//! Asks about many programs at once: one interactive shell and one walk of the service `PATH`,
//! answering where each program is on both sides.
use crate::command_path::{
    LookupCache, ResolvedCommand, SHELL_TIMEOUT, ShellAnswer, ShellProbe, named_path, preferred,
    probe_output, search_path, usable,
};
use std::{
    ffi::OsStr,
    path::PathBuf,
    sync::{Arc, LazyLock},
    time::Duration,
};
use tokio::{process::Command, sync::Semaphore};

/// The service `PATH`'s folders get this long to be searched: one of them can hang.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(2);
/// The program names stay `$@`; they are never part of the script.
const SCRIPT: &str = r#"for program; do printf "\036%s\036" "$(command -v -- "$program")"; done"#;

/// The folders of the service `PATH` were not all searched in time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unseen;

/// Where one program is for the service and for the interactive shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BothPlaces {
    /// The first executable in the service `PATH`.
    pub service: Result<Option<PathBuf>, Unseen>,
    /// The shell's answer. A path in it can be run.
    pub shell: ShellAnswer,
}

impl BothPlaces {
    /// What a lookup of this program starts: the interactive shell's, else the service's.
    pub fn resolved(&self) -> Option<ResolvedCommand> {
        let shell = match &self.shell {
            ShellAnswer::Answered(path) => path.clone(),
            ShellAnswer::NoAnswer => None,
        };
        preferred(shell, || self.service.clone().ok().flatten())
    }
}

impl LookupCache {
    /// Looks every one of `programs` (plain names) up afresh, asking one shell about all of
    /// them. Like [`LookupCache::refresh`], only what the shell answered replaces a kept result.
    pub async fn look_all(
        &self,
        programs: &[&str],
        service_path: &OsStr,
        probe: &impl ShellProbe,
    ) -> Vec<BothPlaces> {
        // A search that hangs keeps its slot, so repeated checks cannot pile up stuck threads.
        static SLOTS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(2)));
        self.look_all_in(SLOTS.clone(), programs, service_path, probe)
            .await
    }

    /// [`LookupCache::look_all`] with the slots of the folder search, which a test owns.
    async fn look_all_in(
        &self,
        slots: Arc<Semaphore>,
        programs: &[&str],
        service_path: &OsStr,
        probe: &impl ShellProbe,
    ) -> Vec<BothPlaces> {
        let shell = tokio::time::timeout(SHELL_TIMEOUT, probe.command_v_all(programs));
        let (shell, service) = tokio::join!(shell, search_all(slots, programs, service_path));
        let shell = shell
            .ok()
            .filter(|answers| answers.len() == programs.len())
            .unwrap_or_else(|| vec![ShellAnswer::NoAnswer; programs.len()]);
        programs
            .iter()
            .zip(shell)
            .enumerate()
            .map(|(index, (program, answer))| {
                let places = BothPlaces {
                    service: match &service {
                        Some(found) => Ok(found[index].clone()),
                        None => Err(Unseen),
                    },
                    shell: match answer {
                        ShellAnswer::Answered(path) => {
                            ShellAnswer::Answered(path.and_then(|path| usable(&path)))
                        }
                        ShellAnswer::NoAnswer => ShellAnswer::NoAnswer,
                    },
                };
                let complete = matches!(places.shell, ShellAnswer::Answered(Some(_)))
                    || places.service.is_ok();
                if complete && places.shell != ShellAnswer::NoAnswer {
                    self.remember(
                        ((*program).to_owned(), service_path.to_owned()),
                        places.resolved(),
                    );
                }
                places
            })
            .collect()
    }
}

/// [`search_path`] for each program, off the async threads. `None` when it did not finish.
async fn search_all(
    slots: Arc<Semaphore>,
    programs: &[&str],
    service_path: &OsStr,
) -> Option<Vec<Option<PathBuf>>> {
    let programs: Vec<String> = programs
        .iter()
        .map(|program| (*program).to_owned())
        .collect();
    let path = service_path.to_owned();
    let search = async {
        let permit = slots.acquire_owned().await.ok()?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            programs
                .iter()
                .map(|program| search_path(program, &path))
                .collect()
        })
        .await
        .ok()
    };
    tokio::time::timeout(SEARCH_TIMEOUT, search).await.ok()?
}

/// `bash -lic '<script>' devbox-probe <program>...`, the shell of
/// [`InteractiveShell`](crate::command_path::InteractiveShell) asked about every program.
pub(crate) fn probe_command(programs: &[&str]) -> Command {
    let mut command = Command::new("bash");
    command
        .args(["-lic", SCRIPT, "devbox-probe"])
        .args(programs);
    command
}

pub(crate) async fn ask(command: Command, count: usize) -> Vec<ShellAnswer> {
    answers(probe_output(command).await, count)
}

/// The values between the last `count` pairs of markers, which the script prints back to back:
/// the user's startup files can print markers too. Anything less answers for no program.
fn answers(stdout: Option<Vec<u8>>, count: usize) -> Vec<ShellAnswer> {
    let silent = || vec![ShellAnswer::NoAnswer; count];
    let Some(stdout) = stdout else {
        return silent();
    };
    let markers: Vec<usize> = stdout
        .iter()
        .enumerate()
        .filter_map(|(at, &byte)| (byte == crate::command_path::MARKER).then_some(at))
        .collect();
    let Some(first) = markers.len().checked_sub(2 * count) else {
        return silent();
    };
    let markers = &markers[first..];
    if markers
        .windows(2)
        .skip(1)
        .step_by(2)
        .any(|gap| gap[0] + 1 != gap[1])
    {
        return silent();
    }
    markers
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| ShellAnswer::Answered(named_path(&stdout[pair[0] + 1..pair[1]])))
        .collect()
}

#[cfg(all(test, unix))]
#[path = "shell_lookup_tests.rs"]
mod tests;
