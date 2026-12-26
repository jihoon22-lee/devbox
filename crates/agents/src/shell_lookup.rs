//! Asks about many programs at once: one interactive shell and one walk of the service `PATH`,
//! answering where each program is on both sides.
use crate::command_path::{
    CommandSource, LookupCache, ResolvedCommand, SHELL_TIMEOUT, ShellAnswer, ShellProbe,
    named_path, preferred, probe_output, usable,
};
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
    time::Duration,
};
use tokio::{process::Command, sync::Semaphore};

/// The service `PATH`'s folders get this long to be searched: one of them can hang.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(2);
/// The program names stay `$@`; they are never part of the script.
const SCRIPT: &str = r#"for program; do printf "\036%s\036" "$(command -v -- "$program")"; done"#;

/// A filesystem or shell check was inconclusive.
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
    /// A fresh check that distinguishes absence from an inconclusive read.
    pub(crate) async fn lookup(
        &self,
        program: &str,
        service_path: &OsStr,
        probe: &impl ShellProbe,
    ) -> Result<Option<ResolvedCommand>, Unseen> {
        if program.is_empty() || program.chars().any(char::is_control) {
            return Ok(None);
        }
        if program.contains('/') {
            let key = (program.to_owned(), service_path.to_owned());
            let usable = check_file(PathBuf::from(program))
                .await
                .inspect_err(|_| self.forget_miss(&key))?;
            let resolved = preferred(None, || usable);
            self.remember(key, resolved.clone());
            return Ok(resolved);
        }
        let places = self.look_all(&[program], service_path, probe).await;
        let place = &places[0];
        let resolved = place.resolved();
        if resolved.is_none() && (place.service.is_err() || place.shell == ShellAnswer::NoAnswer) {
            return Err(Unseen);
        }
        Ok(resolved)
    }

    /// Looks every one of `programs` (plain names) up afresh, asking one shell about all of
    /// them. Like [`LookupCache::refresh`], only what the shell answered replaces a kept result.
    pub async fn look_all(
        &self,
        programs: &[&str],
        service_path: &OsStr,
        probe: &impl ShellProbe,
    ) -> Vec<BothPlaces> {
        self.look_all_in(&PROBES, programs, service_path, probe)
            .await
    }

    /// [`LookupCache::look_all`] with the slots of the folder search, which a test owns.
    async fn look_all_in(
        &self,
        probes: &Probes,
        programs: &[&str],
        service_path: &OsStr,
        probe: &impl ShellProbe,
    ) -> Vec<BothPlaces> {
        let shell = tokio::time::timeout(SHELL_TIMEOUT, probe.command_v_all(programs));
        let service = probes.search(programs, service_path);
        let (shell, service) = tokio::join!(shell, service);
        let shell = shell
            .ok()
            .filter(|answers| answers.len() == programs.len())
            .unwrap_or_else(|| vec![ShellAnswer::NoAnswer; programs.len()]);
        futures::future::join_all(programs.iter().zip(shell).zip(service).map(
            |((&program, answer), service)| async move {
                let key = (program.to_owned(), service_path.to_owned());
                let shell = match answer {
                    ShellAnswer::Answered(Some(path)) => probes
                        .file(path, usable)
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
                        Some(cmd) => {
                            places.shell = ShellAnswer::Answered(None);
                            places.service = Ok(Some(cmd.program));
                        }
                        None => {
                            // A cached miss cannot answer for a silent shell or unreadable PATH.
                            self.forget_miss(&key);
                            places.service = places.service.map(|_| None);
                        }
                    }
                }
                if let (Ok(Some(a)), ShellAnswer::Answered(Some(b))) =
                    (&places.service, &places.shell)
                {
                    if a == b {
                        places.same_file = true;
                    } else {
                        let canonical = |path: &Path| std::fs::canonicalize(path);
                        match probes.file(a.clone(), canonical).await {
                            Ok(login) => match probes.file(b.clone(), canonical).await {
                                Ok(shell) => places.same_file = login == shell,
                                Err(_) => places.service = Err(Unseen),
                            },
                            Err(_) => places.service = Err(Unseen),
                        }
                    }
                }
                places
            },
        ))
        .await
    }
}

static PROBES: LazyLock<Probes> = LazyLock::new(|| Probes::new(2));

pub(crate) async fn check_file(path: PathBuf) -> Result<Option<PathBuf>, Unseen> {
    PROBES.file(path, usable).await
}

/// Only the caller holds an active permit. A detached worker owns the
/// directory until it really finishes, even after cancellation or timeout.
const MAX_WORKERS: usize = 8;
const DIRECTORY_WAIT: Duration = Duration::from_millis(500);
type Busy = std::collections::HashMap<PathBuf, (tokio::time::Instant, Arc<tokio::sync::Notify>)>;
struct Probes {
    slots: Semaphore,
    busy: Arc<std::sync::Mutex<Busy>>,
}
struct Worker {
    busy: Arc<std::sync::Mutex<Busy>>,
    dir: PathBuf,
}
impl Drop for Worker {
    fn drop(&mut self) {
        if let Some((_, done)) = self
            .busy
            .lock()
            .expect("directory checks")
            .remove(&self.dir)
        {
            done.notify_waiters();
        }
    }
}

impl Probes {
    fn new(slots: usize) -> Self {
        Self {
            slots: Semaphore::new(slots),
            busy: Arc::default(),
        }
    }

    async fn file<T: Send + 'static>(
        &self,
        path: PathBuf,
        work: impl FnOnce(&Path) -> std::io::Result<T> + Send + 'static,
    ) -> Result<T, Unseen> {
        let dir = path.parent().ok_or(Unseen)?.to_owned();
        self.check(dir, move || work(&path)).await
    }

    async fn check<T: Send + 'static>(
        &self,
        dir: PathBuf,
        work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
    ) -> Result<T, Unseen> {
        use tokio::time::{Instant, timeout_at};
        let deadline = Instant::now() + SEARCH_TIMEOUT;
        let (_permit, until) = loop {
            let permit = timeout_at(deadline, self.slots.acquire())
                .await
                .map_err(|_| Unseen)?
                .map_err(|_| Unseen)?;
            let (until, wait) = {
                let mut busy = self.busy.lock().expect("directory checks");
                if let Some((until, done)) = busy.get(&dir) {
                    if Instant::now() >= *until {
                        return Err(Unseen);
                    }
                    (*until, done.clone().notified_owned())
                } else {
                    if busy.len() >= MAX_WORKERS {
                        return Err(Unseen);
                    }
                    let until = deadline.min(Instant::now() + DIRECTORY_WAIT);
                    busy.insert(dir.clone(), (until, Arc::default()));
                    break (permit, until);
                }
            };
            drop(permit);
            timeout_at(until.min(deadline), wait)
                .await
                .map_err(|_| Unseen)?;
        };
        let worker = Worker {
            dir,
            busy: self.busy.clone(),
        };
        let (send, result) = tokio::sync::oneshot::channel();
        // Tokio waits for spawn_blocking on shutdown. A stalled mount may
        // never return, so use an independently bounded OS thread instead.
        std::thread::Builder::new()
            .name("tool-path".into())
            .spawn(move || {
                let answer = work();
                drop(worker);
                let _ = send.send(answer);
            })
            .map_err(|_| Unseen)?;
        timeout_at(until, result)
            .await
            .map_err(|_| Unseen)?
            .map_err(|_| Unseen)?
            .map_err(|_| Unseen)
    }

    /// Probe each PATH directory once for all still missing tools. A bad
    /// directory makes misses uncertain, but never hides a later executable.
    async fn search(
        &self,
        programs: &[&str],
        path: &OsStr,
    ) -> Vec<Result<Option<PathBuf>, Unseen>> {
        let mut results = vec![Ok(None); programs.len()];
        let scan = async {
            for dir in std::env::split_paths(path).filter(|dir| dir.is_absolute()) {
                let wanted: Vec<_> = programs
                    .iter()
                    .enumerate()
                    .filter(|(i, name)| {
                        !name.is_empty()
                            && !name.contains('/')
                            && !matches!(results[*i], Ok(Some(_)))
                    })
                    .map(|(i, name)| (i, dir.join(name)))
                    .collect();
                if wanted.is_empty() {
                    break;
                }
                let answers = self
                    .check(dir, move || {
                        Ok(wanted
                            .into_iter()
                            .map(|(i, file)| (i, usable(&file)))
                            .collect::<Vec<_>>())
                    })
                    .await;
                match answers {
                    Ok(rows) => {
                        for (index, result) in rows {
                            match result {
                                Ok(None) => (),
                                Ok(Some(path)) => results[index] = Ok(Some(path)),
                                Err(_) => results[index] = Err(Unseen),
                            }
                        }
                    }
                    Err(_) => mark_unseen(&mut results),
                }
            }
        };
        if tokio::time::timeout(SEARCH_TIMEOUT, scan).await.is_err() {
            mark_unseen(&mut results);
        }
        results
    }
}
fn mark_unseen(results: &mut [Result<Option<PathBuf>, Unseen>]) {
    for place in results {
        if matches!(place, Ok(None)) {
            *place = Err(Unseen);
        }
    }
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
