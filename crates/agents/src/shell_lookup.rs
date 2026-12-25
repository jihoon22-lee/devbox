//! Asks about many programs at once: one interactive shell and one walk of the service `PATH`,
//! answering where each program is on both sides.
use crate::command_path::{
    CommandSource, LookupCache, ResolvedCommand, SHELL_TIMEOUT, ShellAnswer, ShellProbe,
    named_path, preferred, probe_output, search_checked, usable,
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
    /// The last complete lookup still controls task starts.
    pub cached: bool,
    /// Both paths were checked and resolve to one file.
    pub same_file: bool,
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
        let service = futures::future::join_all(programs.iter().map(|&program| {
            let name = program.to_string();
            let path = service_path.to_owned();
            check_in(slots.clone(), move || search_checked(&name, &path))
        }));
        let (shell, service) = tokio::join!(shell, service);
        let shell = shell
            .ok()
            .filter(|answers| answers.len() == programs.len())
            .unwrap_or_else(|| vec![ShellAnswer::NoAnswer; programs.len()]);
        futures::future::join_all(programs.iter().zip(shell).zip(service).map(
            |((&program, answer), service)| async move {
                let key = (program.to_owned(), service_path.to_owned());
                let shell = match answer {
                    ShellAnswer::Answered(Some(path)) => checked(move || usable(&path))
                        .await
                        .map(ShellAnswer::Answered)
                        .unwrap_or(ShellAnswer::NoAnswer),
                    other => other,
                };
                let mut places = BothPlaces {
                    service,
                    shell,
                    cached: false,
                    same_file: false,
                };
                let complete = matches!(places.shell, ShellAnswer::Answered(Some(_)))
                    || (places.shell == ShellAnswer::Answered(None) && places.service.is_ok());
                if complete {
                    self.remember(key, places.resolved());
                } else if let Some(kept) = self.cached(&key).await {
                    places.cached = true;
                    match kept {
                        Some(cmd) if cmd.source == CommandSource::InteractiveShell => {
                            places.shell = ShellAnswer::Answered(Some(cmd.program));
                        }
                        other => {
                            places.shell = ShellAnswer::Answered(None);
                            places.service = Ok(other.map(|cmd| cmd.program));
                        }
                    }
                }
                if let (Ok(Some(a)), ShellAnswer::Answered(Some(b))) =
                    (&places.service, &places.shell)
                {
                    let (a, b) = (a.clone(), b.clone());
                    match checked(move || {
                        Ok(a == b || std::fs::canonicalize(a)? == std::fs::canonicalize(b)?)
                    })
                    .await
                    {
                        Ok(same) => places.same_file = same,
                        Err(_) => places.service = Err(Unseen),
                    }
                }
                places
            },
        ))
        .await
    }
}

static SLOTS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(2)));

pub(crate) async fn checked<T: Send + 'static>(
    work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T, Unseen> {
    check_in(SLOTS.clone(), work).await
}

async fn check_in<T: Send + 'static>(
    slots: Arc<Semaphore>,
    work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T, Unseen> {
    let job = async {
        let permit = slots.acquire_owned().await.map_err(|_| Unseen)?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            work().map_err(|_| Unseen)
        })
        .await
        .map_err(|_| Unseen)?
    };
    tokio::time::timeout(SEARCH_TIMEOUT, job)
        .await
        .map_err(|_| Unseen)?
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
