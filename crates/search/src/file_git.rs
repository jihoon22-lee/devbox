//! Bound the Git subprocess and parse its complete output in first-seen order.
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncReadExt;

#[derive(Debug, Clone)]
pub struct GitConfig {
    /// `git` (tests point it at a script).
    pub program: PathBuf,
    pub timeout: Duration,
    /// Names kept per project; more set `truncated`.
    pub max_files: usize,
    /// `ls-files` stdout bytes read at most.
    pub max_output: usize,
    pub ttl: Duration,
}
impl Default for GitConfig {
    fn default() -> Self {
        Self {
            program: "git".into(),
            timeout: Duration::from_secs(3),
            max_files: 100_000,
            max_output: 16 << 20,
            ttl: Duration::from_secs(30),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Listed {
    /// Paths as `ls-files` printed them, and whether a cap cut them.
    Files(Vec<String>, bool),
    /// No Git list. The fallback walker checks whether this is a work tree.
    NotRepo,
    TimedOut,
}

/// Kills the command's own process group (helpers that inherited its pipes too).
struct Group(Option<rustix::process::Pid>);
impl Drop for Group {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
        }
    }
}

pub(super) enum Failure {
    NotRepo,
    TimedOut,
}

pub(super) struct Output {
    bytes: Vec<u8>,
    max_files: usize,
    truncated: bool,
}

/// Runs `git ls-files -z` in `root`, returning the unfiltered names.
pub async fn ls_files(git: &GitConfig, root: &Path) -> Listed {
    let output = match read(git, root).await {
        Ok(output) => output,
        Err(Failure::NotRepo) => return Listed::NotRepo,
        Err(Failure::TimedOut) => return Listed::TimedOut,
    };
    let mut names = Vec::with_capacity(output.capacity());
    let truncated = output
        .parse(|batch| {
            names.extend(batch);
            std::future::ready(true)
        })
        .await
        .expect("in-memory collection always accepts the next batch");
    Listed::Files(names, truncated)
}

/// Repository configuration cannot run a command here: `core.fsmonitor` is
/// forced off (it is a hook path otherwise), no optional index lock is taken,
/// and the caller's `GIT_*` location variables are removed. Output and time
/// are bounded; the process group is killed on exit.
pub(super) async fn read(git: &GitConfig, root: &Path) -> Result<Output, Failure> {
    let mut command = tokio::process::Command::new(&git.program);
    command
        .arg("--literal-pathspecs")
        .arg("-C")
        .arg(root)
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.quotepath=false",
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .kill_on_drop(true);
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_NAMESPACE",
        "GIT_CEILING_DIRECTORIES",
        "GIT_DISCOVERY_ACROSS_FILESYSTEM",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
    ] {
        command.env_remove(key);
    }
    let Ok(mut child) = command.spawn() else {
        return Err(Failure::NotRepo);
    };
    let group = Group(
        child
            .id()
            .and_then(|id| rustix::process::Pid::from_raw(id as i32)),
    );
    let Some(stdout) = child.stdout.take() else {
        return Err(Failure::NotRepo);
    };
    let mut out = Vec::new();
    let run = async {
        stdout
            .take((git.max_output as u64).saturating_add(1))
            .read_to_end(&mut out)
            .await?;
        if out.len() > git.max_output {
            return Ok(None);
        }
        child.wait().await.map(Some)
    };
    let status = match tokio::time::timeout(git.timeout, run).await {
        Err(_) => return Err(Failure::TimedOut),
        Ok(Err(_)) => return Err(Failure::NotRepo),
        Ok(Ok(status)) => status,
    };
    drop(group);
    drop(child);
    let truncated = status.is_none();
    if status.is_some_and(|s| !s.success()) {
        return Err(Failure::NotRepo);
    }
    if truncated {
        // Drop the name cut by the byte cap.
        let keep = out[..git.max_output]
            .iter()
            .rposition(|b| *b == 0)
            .map_or(0, |i| i + 1);
        out.truncate(keep);
    }
    Ok(Output {
        bytes: out,
        max_files: git.max_files,
        truncated,
    })
}

const BATCH: usize = 1024;

impl Output {
    // Keep small outputs from reserving the full per-project budget.
    pub(super) fn capacity(&self) -> usize {
        self.max_files.min(self.bytes.len() / 32)
    }

    /// Both callers count distinct valid names before any visibility filters.
    /// A closed consumer stops the parse and cannot yield a successful prefix.
    pub(super) async fn parse<Fut>(self, mut accept: impl FnMut(Vec<String>) -> Fut) -> Option<bool>
    where
        Fut: Future<Output = bool>,
    {
        let mut seen = HashSet::with_capacity(self.max_files.min(self.bytes.len() / 64));
        let mut names = Vec::with_capacity(BATCH.min(self.capacity()));
        let mut truncated = self.truncated;
        for (i, name) in self.bytes.split(|b| *b == 0).enumerate() {
            // Stay cancellable even through long runs of invalid or duplicate names.
            if i > 0 && i.is_multiple_of(BATCH) {
                tokio::task::yield_now().await;
            }
            if !name.is_empty()
                && let Ok(name) = std::str::from_utf8(name)
                && seen.insert(name)
            {
                if seen.len() > self.max_files {
                    truncated = true;
                    break;
                }
                names.push(name.to_owned());
                if names.len() == BATCH {
                    if !accept(names).await {
                        return None;
                    }
                    names = Vec::with_capacity(BATCH.min(self.max_files - seen.len()));
                }
            }
        }
        if !names.is_empty() && !accept(names).await {
            return None;
        }
        Some(truncated)
    }
}
