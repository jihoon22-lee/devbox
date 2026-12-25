//! Finds an agent CLI the way the user's terminal does.
//!
//! Version managers usually add their folders to `PATH` in `~/.bashrc`, which the login-shell
//! capture behind the service `PATH` never reads, so the interactive shell is asked first. It is
//! a login shell too, like the one Devbox's terminal and WSL terminals start, because
//! `~/.profile` can put folders before what `~/.bashrc` adds. Its output is whatever the user's
//! shell prints: only the absolute path between the last pair of `\x1e` markers is used, and
//! nothing else of it is logged, kept or returned.
//!
//! A lookup never starts the program it finds. [`version`] does: the environment check asks the
//! agent CLIs it knows for theirs, and conversations ask a tool that does not say its own.
mod words;
pub(crate) use words::{end_reaches, leans_on_folder, plain_words};

use futures::future::BoxFuture;
use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tokio::{process::Command, time::Instant};

/// The interactive shell gets this long, and at most this much of its output is read.
pub(crate) const SHELL_TIMEOUT: Duration = Duration::from_secs(5);
const OUTPUT_LIMIT: usize = 64 * 1024;
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
/// How long [`LookupCache::resolve`] reuses a lookup the shell answered, found or not. Each
/// environment check looks again with [`LookupCache::refresh`], and a lookup the shell did not
/// answer is never kept.
const CACHE_FOR: Duration = Duration::from_secs(5 * 60);
pub(crate) const MARKER: u8 = 0x1e;
/// The program name stays `$1`; it is never part of the script.
const SCRIPT: &str = r#"printf "\036%s\036" "$(command -v -- "$1")""#;
/// Shell keywords and builtins: a command starting with one is shell syntax, not a program.
const SHELL_WORDS: &[&str] = &[
    ".",
    "alias",
    "bg",
    "bind",
    "break",
    "builtin",
    "caller",
    "case",
    "cd",
    "command",
    "compgen",
    "complete",
    "compopt",
    "continue",
    "coproc",
    "declare",
    "dirs",
    "disown",
    "do",
    "done",
    "echo",
    "elif",
    "else",
    "enable",
    "esac",
    "eval",
    "exec",
    "exit",
    "export",
    "false",
    "fc",
    "fg",
    "fi",
    "for",
    "function",
    "getopts",
    "hash",
    "help",
    "history",
    "if",
    "in",
    "jobs",
    "kill",
    "let",
    "local",
    "logout",
    "mapfile",
    "popd",
    "printf",
    "pushd",
    "pwd",
    "read",
    "readarray",
    "readonly",
    "return",
    "select",
    "set",
    "shift",
    "shopt",
    "source",
    "suspend",
    "test",
    "then",
    "time",
    "times",
    "trap",
    "true",
    "type",
    "typeset",
    "ulimit",
    "umask",
    "unalias",
    "unset",
    "until",
    "wait",
    "while",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandSource {
    InteractiveShell,
    /// The daemon's `PATH`, which systemd reads from the settings env file. An explicit path in
    /// a profile command counts as this too: no shell is asked about it.
    ServicePath,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedCommand {
    pub program: PathBuf,
    pub source: CommandSource,
    /// Always `None` from a lookup, which never starts the program. [`version`] asks a CLI for
    /// it: only the version token of `--version`, never its other output.
    pub version: Option<String>,
}

impl ResolvedCommand {
    /// The folder a start script puts on `PATH` for this CLI, the way [`version`] does: first, so
    /// that `#!/usr/bin/env node` tools find the interpreter installed next to them, or last
    /// for a shared folder such as `/usr/bin`. `None` when `PATH` cannot hold it.
    pub fn dir(&self) -> Option<&str> {
        folder(&self.program)
    }
}

/// What the interactive shell answered about one program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellAnswer {
    /// The shell ran the lookup and printed both markers. Between them: an absolute path, or
    /// `None` when `command -v` found nothing or something that is not a file (an alias, a
    /// function, a builtin).
    Answered(Option<PathBuf>),
    /// No answer: the shell timed out, could not start, printed more than 64 KiB, or ended
    /// without its markers.
    NoAnswer,
}

/// Asks the user's interactive login shell where a command is.
pub trait ShellProbe: Send + Sync {
    /// The shell's answer for `command -v -- <program>`. Nothing else of what the shell prints
    /// leaves the probe.
    fn command_v<'a>(&'a self, program: &'a str) -> BoxFuture<'a, ShellAnswer>;

    /// [`ShellProbe::command_v`] for each of `programs`, in their order.
    fn command_v_all<'a>(&'a self, programs: &'a [&'a str]) -> BoxFuture<'a, Vec<ShellAnswer>> {
        Box::pin(futures::future::join_all(
            programs.iter().map(|program| self.command_v(program)),
        ))
    }
}

impl<T: ShellProbe + ?Sized> ShellProbe for Arc<T> {
    fn command_v<'a>(&'a self, program: &'a str) -> BoxFuture<'a, ShellAnswer> {
        (**self).command_v(program)
    }

    fn command_v_all<'a>(&'a self, programs: &'a [&'a str]) -> BoxFuture<'a, Vec<ShellAnswer>> {
        (**self).command_v_all(programs)
    }
}

/// Runs `bash -lic 'printf "\036%s\036" "$(command -v -- "$1")"' devbox-probe <program>` and
/// nothing else: stdin `/dev/null`, stderr discarded, 5 seconds, 64 KiB of stdout. It has the
/// daemon's environment, plus `MOTD_SHOWN`, so Ubuntu's once-a-day login notice is neither run
/// nor marked as shown by a lookup.
pub struct InteractiveShell;

impl ShellProbe for InteractiveShell {
    fn command_v<'a>(&'a self, program: &'a str) -> BoxFuture<'a, ShellAnswer> {
        Box::pin(ask(probe_command(program)))
    }

    /// One shell for all of them, with the same limits.
    fn command_v_all<'a>(&'a self, programs: &'a [&'a str]) -> BoxFuture<'a, Vec<ShellAnswer>> {
        let command = crate::shell_lookup::probe_command(programs);
        Box::pin(crate::shell_lookup::ask(command, programs.len()))
    }
}

/// The probe's command: an interactive (`-i`) login (`-l`) shell, like the ones the user's
/// terminals start, in the daemon's environment. A test sets its own `HOME` and `PATH` on it
/// before it is [asked](ask), which adds `MOTD_SHOWN`.
fn probe_command(program: &str) -> Command {
    let mut command = Command::new("bash");
    command.args(["-lic", SCRIPT, "devbox-probe", program]);
    command
}

/// Runs the probe's command and reads its answer.
async fn ask(command: Command) -> ShellAnswer {
    answer(probe_output(command).await)
}

/// The stdout of a probe's command, `None` without a usable one. Whatever environment the command
/// has, it gets `MOTD_SHOWN` too, so a login shell leaves Ubuntu's once-a-day notice alone.
pub(crate) async fn probe_output(mut command: Command) -> Option<Vec<u8>> {
    // `/etc/profile.d/update-motd.sh` runs `update-motd` and touches `~/.motd_shown` in an
    // interactive shell unless `MOTD_SHOWN` is set: a lookup must not write to the user's home or
    // use up the notice their next terminal would show.
    command.env("MOTD_SHOWN", "devbox-probe");
    // The exit status says nothing here: the markers are the answer.
    crate::bounded::run(command, SHELL_TIMEOUT, OUTPUT_LIMIT)
        .await
        .map(|(_, stdout)| stdout)
}

/// The answer in the shell's stdout: the value between its last two markers, passed on only
/// when it is an absolute path. Output without both markers is no answer; so is none at all (a
/// timeout, a failed start, more than 64 KiB).
fn answer(stdout: Option<Vec<u8>>) -> ShellAnswer {
    let Some(stdout) = stdout.filter(|stdout| stdout.len() <= OUTPUT_LIMIT) else {
        return ShellAnswer::NoAnswer;
    };
    let Some(end) = stdout.iter().rposition(|&b| b == MARKER) else {
        return ShellAnswer::NoAnswer;
    };
    let Some(start) = stdout[..end].iter().rposition(|&b| b == MARKER) else {
        return ShellAnswer::NoAnswer;
    };
    ShellAnswer::Answered(named_path(&stdout[start + 1..end]))
}

/// The text between two markers, when it is an absolute path.
pub(crate) fn named_path(value: &[u8]) -> Option<PathBuf> {
    std::str::from_utf8(value)
        .ok()
        .filter(|text| !text.chars().any(char::is_control))
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// The program a profile command starts, when it can be found the way a shell would: a plain
/// name or an absolute path as the first word. Anything else (assignments, quotes, expansions,
/// relative paths, shell keywords and builtins) runs as written, unresolved.
pub fn program_of(command: &str) -> Option<&str> {
    let word = command.split_ascii_whitespace().next()?;
    let plain = word
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"._+-/".contains(&b));
    let absolute_or_name = !word.contains('/') || word.starts_with('/');
    (plain && absolute_or_name && !word.starts_with('-') && !SHELL_WORDS.contains(&word))
        .then_some(word)
}

/// Where `program` is, kept in the process's [shared](LookupCache::shared) cache: see
/// [`LookupCache::resolve`].
pub async fn resolve(
    program: &str,
    service_path: &OsStr,
    probe: &impl ShellProbe,
) -> Option<ResolvedCommand> {
    LookupCache::shared()
        .resolve(program, service_path, probe)
        .await
}

/// Lookups already made, each reused for 5 minutes. The daemon keeps one for the whole process,
/// [`LookupCache::shared`]: task starts read it and the environment check refreshes it. A test
/// makes its own, with its own clock.
pub struct LookupCache {
    entries: Mutex<HashMap<Key, Entry>>,
    clock: Clock,
}

impl Default for LookupCache {
    fn default() -> Self {
        Self::new()
    }
}

impl LookupCache {
    /// An empty cache on the runtime's clock.
    pub fn new() -> Self {
        Self {
            entries: Mutex::default(),
            clock: Clock::Runtime,
        }
    }

    /// The process's cache. Task starts and the environment check both use it, so a check's
    /// fresh look is what the next start finds.
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<LookupCache>> = OnceLock::new();
        SHARED.get_or_init(|| Arc::new(Self::new())).clone()
    }

    /// Where `program` is. A path is only checked; a name is asked of the interactive shell
    /// first and looked up in `service_path` after. The result is reused for 5 minutes, unless
    /// the shell gave no answer (it timed out, say): then the service `PATH`'s result serves this
    /// call only, and the next one asks the shell again.
    pub async fn resolve(
        &self,
        program: &str,
        service_path: &OsStr,
        probe: &impl ShellProbe,
    ) -> Option<ResolvedCommand> {
        self.for_start(program, service_path, probe)
            .await
            .ok()
            .flatten()
    }

    pub(crate) async fn for_start(
        &self,
        program: &str,
        service_path: &OsStr,
        probe: &impl ShellProbe,
    ) -> Result<Option<ResolvedCommand>, crate::shell_lookup::Unseen> {
        if let Some(found) = self
            .cached(&(program.to_owned(), service_path.to_owned()))
            .await
        {
            return Ok(found);
        }
        self.lookup(program, service_path, probe).await
    }

    /// Refresh through the same lookup as the doctor. Keep a usable cached
    /// answer if the interactive shell cannot reply.
    pub async fn refresh(
        &self,
        program: &str,
        service_path: &OsStr,
        probe: &impl ShellProbe,
    ) -> Option<ResolvedCommand> {
        self.lookup(program, service_path, probe)
            .await
            .ok()
            .flatten()
    }
}

/// The first executable in the absolute folders of the service PATH.
pub fn search_path(program: &str, path: &OsStr) -> Option<PathBuf> {
    if program.is_empty() || program.contains('/') {
        return None;
    }
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .find_map(|dir| usable(&dir.join(program)).ok().flatten())
}

fn found(program: PathBuf, source: CommandSource) -> ResolvedCommand {
    ResolvedCommand {
        program,
        source,
        version: None,
    }
}

/// What gets started: the interactive shell's answer, else what the service `PATH` has.
pub(crate) fn preferred(
    shell: Option<PathBuf>,
    service: impl FnOnce() -> Option<PathBuf>,
) -> Option<ResolvedCommand> {
    match shell {
        Some(path) => Some(found(path, CommandSource::InteractiveShell)),
        None => service().map(|path| found(path, CommandSource::ServicePath)),
    }
}

pub(crate) fn usable(path: &Path) -> std::io::Result<Option<PathBuf>> {
    if !path.is_absolute()
        || path
            .to_str()
            .is_none_or(|text| text.chars().any(char::is_control))
    {
        return Ok(None);
    }
    Ok(executable(path)?.then(|| path.to_path_buf()))
}

fn executable(path: &Path) -> std::io::Result<bool> {
    use std::io::ErrorKind;
    match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() => (),
        Ok(_) => return Ok(false),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(false);
        }
        Err(error) => return Err(error),
    }
    #[cfg(unix)]
    nix::unistd::access(path, nix::unistd::AccessFlags::X_OK)?;
    Ok(true)
}

/// Folders that hold many unrelated programs. One of them first on `PATH` would change which
/// `systemd-run`, `node` or other program is found next, so a CLI found in one runs by its path
/// with the folder last on `PATH`, where it shadows nothing.
const SHARED_FOLDERS: &[&str] = &[
    "/usr/local/sbin",
    "/usr/local/bin",
    "/usr/sbin",
    "/usr/bin",
    "/sbin",
    "/bin",
    "/snap/bin",
    "/home/linuxbrew/.linuxbrew/bin",
];

/// Whether a CLI found in `dir` runs by its path with `dir` last on `PATH`, instead of by name
/// with `dir` first. The start script and every other run of a found CLI ([`tool_path`]) follow
/// it.
pub(crate) fn shared_folder(dir: &str) -> bool {
    SHARED_FOLDERS.contains(&dir)
}

/// The folder of `program`, when `PATH` can hold it.
fn folder(program: &Path) -> Option<&str> {
    program
        .parent()?
        .to_str()
        .filter(|dir| !dir.is_empty() && !dir.contains(':'))
}

/// `service_path` with `program`'s folder where the start script puts it: last in a
/// [shared folder](shared_folder), first otherwise. Empty entries are left out.
pub(crate) fn tool_path(program: &Path, service_path: &OsStr) -> OsString {
    let Some(dir) = folder(program) else {
        return service_path.to_owned();
    };
    let rest = std::env::split_paths(service_path).filter(|p| !p.as_os_str().is_empty());
    let own = std::iter::once(PathBuf::from(dir));
    let paths: Vec<PathBuf> = if shared_folder(dir) {
        rest.chain(own).collect()
    } else {
        own.chain(rest).collect()
    };
    std::env::join_paths(paths).unwrap_or_else(|_| service_path.to_owned())
}

/// The version token of `<program> --version`, run now with the `PATH` the start script gives
/// the program: its folder first, or last for a shared folder such as `/usr/bin`. The caller says
/// it is the tool's own program: a wrapper would answer with a version of its own.
pub async fn version(program: &Path, service_path: &OsStr) -> Option<String> {
    let command = version_command(program, service_path);
    let (success, stdout) = crate::bounded::run(command, VERSION_TIMEOUT, OUTPUT_LIMIT).await?;
    success
        .then(|| version_token(&String::from_utf8_lossy(&stdout)))
        .flatten()
}

/// `<program> --version` with the start script's `PATH` ([`tool_path`]). In no folder of the user:
/// a tool may load files of the one it is started in, and `devbox doctor` runs in any.
fn version_command(program: &Path, service_path: &OsStr) -> Command {
    let mut command = Command::new(program);
    command
        .arg("--version")
        .current_dir("/")
        .env("PATH", tool_path(program, service_path))
        .env("NO_COLOR", "1")
        .env("DISABLE_AUTOUPDATER", "1")
        .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1");
    command
}

/// The first `1.2.3`-like word, without anything around it. It may stand behind the name of the
/// tool, as in `omp/19.8.0`.
fn version_token(text: &str) -> Option<String> {
    let of_name = |c: char| c.is_ascii_alphabetic() || matches!(c, '-' | '_' | '.');
    let names =
        |tool: &str| tool.chars().all(of_name) && tool.contains(|c: char| c.is_ascii_alphabetic());
    text.split_whitespace().find_map(|word| {
        let word = match word.split_once('/') {
            Some((tool, rest)) if names(tool) => rest,
            _ => word,
        };
        let word = word.strip_prefix('v').unwrap_or(word);
        let number: String = word
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        let number = number.trim_end_matches('.');
        let parts: Vec<_> = number.split('.').collect();
        (number.len() <= 32 && parts.len() >= 2 && parts.iter().all(|part| !part.is_empty()))
            .then(|| number.to_owned())
    })
}

pub(crate) type Key = (String, OsString);

struct Entry {
    at: Instant,
    found: Option<ResolvedCommand>,
}

/// Where a [`LookupCache`] reads the time.
enum Clock {
    /// The tokio runtime's clock.
    Runtime,
    /// A clock that stands still until the test moves it with [`LookupCache::advance`].
    #[cfg(test)]
    Stopped(Mutex<Instant>),
}

impl LookupCache {
    fn now(&self) -> Instant {
        match &self.clock {
            Clock::Runtime => Instant::now(),
            #[cfg(test)]
            Clock::Stopped(now) => *now.lock().expect("owned test clock"),
        }
    }

    pub(crate) async fn cached(&self, key: &Key) -> Option<Option<ResolvedCommand>> {
        // Never hold the shared cache lock across a filesystem call.
        let found = {
            let entries = self.entries.lock().ok()?;
            let entry = entries.get(key)?;
            if self.now().saturating_duration_since(entry.at) >= CACHE_FOR {
                return None;
            }
            entry.found.clone()
        };
        if let Some(command) = &found {
            crate::shell_lookup::check_file(command.program.clone())
                .await
                .ok()??;
        }
        Some(found)
    }

    /// A failed recheck no longer supports a cached absence. Never discard a
    /// usable program another check found in the meantime.
    pub(crate) fn forget_miss(&self, key: &Key) {
        if let Ok(mut entries) = self.entries.lock()
            && entries.get(key).is_some_and(|entry| entry.found.is_none())
        {
            entries.remove(key);
        }
    }

    pub(crate) fn remember(&self, key: Key, found: Option<ResolvedCommand>) {
        let now = self.now();
        if let Ok(mut entries) = self.entries.lock() {
            entries.retain(|_, entry| now.saturating_duration_since(entry.at) < CACHE_FOR);
            entries.insert(key, Entry { at: now, found });
        }
    }
}

#[cfg(test)]
impl LookupCache {
    /// An empty cache whose clock stands still until [`LookupCache::advance`] moves it.
    pub(crate) fn stopped() -> Self {
        Self {
            entries: Mutex::default(),
            clock: Clock::Stopped(Mutex::new(Instant::now())),
        }
    }

    /// Moves this cache's stopped clock, and no other.
    pub(crate) fn advance(&self, by: Duration) {
        if let Clock::Stopped(now) = &self.clock {
            *now.lock().expect("owned test clock") += by;
        }
    }
}

/// Unit tests answer every lookup with an owned executable; they never run the user's shell.
#[cfg(test)]
pub(crate) fn fixture_shell(home: &Path) -> Arc<dyn ShellProbe> {
    struct Fixed(PathBuf);
    impl ShellProbe for Fixed {
        fn command_v<'a>(&'a self, _: &'a str) -> BoxFuture<'a, ShellAnswer> {
            Box::pin(async move { ShellAnswer::Answered(Some(self.0.clone())) })
        }
    }
    let dir = home.join("fixture-bin");
    std::fs::create_dir_all(&dir).expect("owned fixture folder");
    let tool = dir.join("agent-cli");
    // A lookup must never start it: running it leaves `agent-cli.invoked` behind.
    let script = "#!/bin/sh\n: > \"$0.invoked\"\n";
    #[cfg(unix)]
    devbox_test_support::write_executable(&tool, script);
    #[cfg(not(unix))]
    std::fs::write(&tool, script).expect("owned fixture tool");
    Arc::new(Fixed(tool))
}

#[cfg(all(test, unix))]
#[path = "command_path_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "command_path/version_tests.rs"]
mod version_tests;
