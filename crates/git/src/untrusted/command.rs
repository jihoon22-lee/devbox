//! The environment and prefix every command on an untrusted folder runs with.

use crate::{
    GitError,
    run::{MAX_OUTPUT, TIMEOUT, command, execute_bytes, failure, nul_records},
};
use std::{
    ffi::OsString,
    ops::ControlFlow,
    os::{fd::AsRawFd, unix::ffi::OsStrExt},
    path::PathBuf,
};
use tokio::process::Command;

pub(super) struct View {
    dir: std::fs::File,
    /// Names of the configured filters; every command after `config` empties them.
    pub(super) filters: Vec<OsString>,
}

impl View {
    pub(super) fn new(dir: std::fs::File) -> Self {
        Self {
            dir,
            filters: Vec::new(),
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        // The descriptor, not the path: a folder replaced since it was opened is not read.
        let dir = PathBuf::from(format!(
            "/proc/{}/fd/{}",
            std::process::id(),
            self.dir.as_raw_fd()
        ));
        let mut all = vec!["-c", "core.hooksPath=/dev/null"];
        all.extend_from_slice(args);
        let mut command = command(&dir, &all);
        // Every GIT_* the daemon inherited goes, whatever its name: one can bring a filter back,
        // hide the filter names or name a command.
        for (key, _) in std::env::vars_os() {
            if key.as_bytes().starts_with(b"GIT_") {
                command.env_remove(key);
            }
        }
        let disabled = [
            ("clean", ""),
            ("smudge", ""),
            ("process", ""),
            ("required", "false"),
        ];
        command
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("LC_ALL", "C")
            .env(
                "GIT_CONFIG_COUNT",
                (self.filters.len() * disabled.len()).to_string(),
            );
        // Through the environment, because `-c` cannot name a filter that holds `=`. A filter
        // left `required` would fail the listing once emptied.
        let settings = self.filters.iter().flat_map(|name| {
            disabled.map(|(variable, value)| {
                let mut key = OsString::from("filter.");
                key.push(name);
                key.push(".");
                key.push(variable);
                (key, value)
            })
        });
        for (i, (key, value)) in settings.enumerate() {
            command
                .env(format!("GIT_CONFIG_KEY_{i}"), key)
                .env(format!("GIT_CONFIG_VALUE_{i}"), value);
        }
        command
    }

    /// Exit code, stdout and stderr, within the usual time and size limits.
    pub(super) async fn run(
        &self,
        args: &[&str],
        input: Option<&[u8]>,
    ) -> Result<(i32, Vec<u8>, Vec<u8>), GitError> {
        execute_bytes(self.command(args), TIMEOUT, input, MAX_OUTPUT).await
    }

    /// A bounded read that requires a successful exit. Filtered contents and
    /// diagnostics from the repository stay out of the error.
    pub(super) async fn bytes(&self, args: &[&str], cap: usize) -> Result<Vec<u8>, GitError> {
        let (code, out, _) = execute_bytes(self.command(args), TIMEOUT, None, cap).await?;
        if code != 0 {
            return Err(GitError::InvalidOutput);
        }
        Ok(out)
    }

    pub(super) async fn records(
        &self,
        args: &[&str],
        on_entry: impl FnMut(&[u8]) -> Result<ControlFlow<()>, GitError>,
    ) -> Result<(), GitError> {
        nul_records(self.command(args), args, usize::MAX, on_entry).await?;
        Ok(())
    }
}

pub(super) fn failed(op: &str, stderr: &[u8]) -> GitError {
    failure(&[op], &String::from_utf8_lossy(stderr))
}
