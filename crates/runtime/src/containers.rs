//! Bounded Docker CLI calls. No shell and no Docker daemon ownership.
use crate::*;
use devbox_core::project_root::ProjectRoot;
use devbox_protocol::{Fail, Internal};
use serde::Deserialize;
use std::{
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio_util::sync::CancellationToken;

type R<T> = Result<T, Fail<ContainerError>>;
type WarnSlot = Option<Arc<Mutex<Option<String>>>>;
pub(crate) const OUTPUT_LIMIT: usize = 1024 * 1024;
const STDERR_LIMIT: usize = 16 * 1024;

#[derive(Clone)]
pub struct DockerContainers {
    program: PathBuf,
    // List should not stall the Runs screen. Actions allow Docker's normal stop grace.
    pub(crate) list_timeout: Duration,
    pub(crate) action_timeout: Duration,
    pub(crate) last_list_warn: Arc<Mutex<Option<String>>>,
    /// Shared by the clones: the daemon has one.
    pub(crate) cache: Arc<Mutex<crate::docker_read::Cache>>,
}
impl Default for DockerContainers {
    fn default() -> Self {
        Self::new("docker".into())
    }
}
impl DockerContainers {
    pub fn new(program: PathBuf) -> Self {
        Self {
            program,
            list_timeout: Duration::from_secs(3),
            action_timeout: Duration::from_secs(30),
            last_list_warn: Arc::default(),
            cache: Arc::default(),
        }
    }
    /// `roots` is composition input: each container is attributed to the project that holds
    /// its Compose working directory.
    pub async fn list(
        &self,
        roots: &[ProjectRoot],
        cancel: CancellationToken,
    ) -> R<ContainersResult> {
        self.list_answer(roots, &cancel).await
    }
    pub async fn action(
        &self,
        params: ContainerActionParams,
        cancel: CancellationToken,
    ) -> R<ContainerActionResult> {
        if !shown_id(&params.id) {
            return Err(ContainerError::InvalidId.into());
        }
        let cancel = cancel.child_token();
        // If the RPC future is dropped, the owned worker still kills AND reaps its child.
        let _guard = cancel.clone().drop_guard();
        let docker = self.clone();
        tokio::spawn(async move {
            let result = docker.act(params, cancel).await;
            // Refused and failed ones too: the list is read again right after either.
            docker.forget();
            result
        })
        .await
        .internal("join container CLI")?
    }
    async fn act(
        &self,
        params: ContainerActionParams,
        cancel: CancellationToken,
    ) -> R<ContainerActionResult> {
        let id = self.check_target(&params, cancel.clone()).await?;
        let args = container_args(&id, params.action)
            .map(str::to_owned)
            .to_vec();
        match self
            .execute(args, self.action_timeout, cancel, None)
            .await?
        {
            CliOutput::Missing => return Err(ContainerError::Unavailable.into()),
            CliOutput::Finished { success: false, .. } => return Err(ContainerError::Failed.into()),
            CliOutput::Finished { .. } => (),
        }
        let undo = (params.action == ContainerAction::Stop).then(|| ContainerActionParams {
            id,
            action: ContainerAction::Start,
            expect: ContainerExpectation {
                state: "exited".into(),
            },
        });
        Ok(ContainerActionResult {
            id: params.id,
            action: params.action,
            undo,
        })
    }
    /// The full ID of the shown container, if it is still there in the shown state.
    async fn check_target(
        &self,
        params: &ContainerActionParams,
        cancel: CancellationToken,
    ) -> R<String> {
        let row = self.checked_row(&params.id, cancel).await?;
        // A crash loop moves between these two faster than a list is read again.
        let looping = |state: &str| matches!(state, "running" | "restarting");
        let shown = params.expect.state.as_str();
        let same = row.state == shown
            || (params.action != ContainerAction::Start && looping(shown) && looping(&row.state));
        if !same {
            return Err(ContainerError::Changed {
                name: row.names,
                state: row.state,
            }
            .into());
        }
        Ok(row.id)
    }
    /// Resolve a retained log line only against the full ID that produced it.
    pub async fn log_project(&self, id: &str, roots: &[ProjectRoot]) -> R<Option<String>> {
        if id.len() != 64 || !shown_id(id) {
            return Err(ContainerError::InvalidId.into());
        }
        let cancel = CancellationToken::new();
        let _guard = cancel.clone().drop_guard();
        let docker = self.clone();
        let id = id.to_owned();
        let row = tokio::spawn(async move { docker.checked_row(&id, cancel).await })
            .await
            .internal("join container lookup")??;
        Ok(devbox_core::project_root::compose_project(&row.labels, roots).map(str::to_owned))
    }

    async fn checked_row(&self, id: &str, cancel: CancellationToken) -> R<DockerRow> {
        let filter = format!("id={id}");
        let args = [
            "ps",
            "-a",
            "--no-trunc",
            "--filter",
            &filter,
            "--format",
            "json",
        ]
        .map(str::to_owned)
        .to_vec();
        let rows = match self.execute(args, self.list_timeout, cancel, None).await? {
            CliOutput::Finished {
                success: true,
                stdout,
            } => parse_rows(&stdout)?,
            _ => return Err(ContainerError::Unavailable.into()),
        };
        let mut found = rows.into_iter();
        let row = found.next().ok_or(ContainerError::Gone)?;
        if found.next().is_some() || row.id.len() != 64 || !shown_id(&row.id) {
            return Err(ContainerError::InvalidId.into());
        }
        if !row.id.starts_with(id) {
            return Err(ContainerError::Gone.into());
        }
        Ok(row)
    }

    pub(crate) async fn execute(
        &self,
        args: Vec<String>,
        timeout: Duration,
        cancel: CancellationToken,
        dedupe: WarnSlot,
    ) -> R<CliOutput> {
        run_cli(self.program.clone(), args, timeout, cancel, dedupe).await
    }
}

pub(crate) fn container_args(id: &str, action: ContainerAction) -> [&str; 2] {
    [
        match action {
            ContainerAction::Start => "start",
            ContainerAction::Stop => "stop",
            ContainerAction::Restart => "restart",
        },
        id,
    ]
}
/// An action takes only an ID, never a name that another container may hold by now.
fn shown_id(id: &str) -> bool {
    (12..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit())
}
fn valid_id(id: &str) -> bool {
    // Same ID/name grammar as Task 7 Container log sources; a leading option is impossible.
    !id.is_empty()
        && id.len() <= 256
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct DockerRow {
    #[serde(rename = "ID")]
    id: String,
    names: String,
    image: String,
    state: String,
    status: String,
    ports: String,
    #[serde(default, deserialize_with = "devbox_core::project_root::docker_labels")]
    labels: String,
}
#[cfg(test)]
pub(crate) fn parse_ps(bytes: &[u8], roots: &[ProjectRoot]) -> R<ContainersResult> {
    Ok(available(&parse_rows(bytes)?, roots))
}
/// The answer of a listing that Docker gave.
pub(crate) fn available(rows: &[DockerRow], roots: &[ProjectRoot]) -> ContainersResult {
    ContainersResult {
        available: true,
        projects_unavailable: false,
        reason: None,
        items: attribute(rows, roots),
    }
}
pub(crate) fn parse_rows(bytes: &[u8]) -> R<Vec<DockerRow>> {
    if bytes.len() > OUTPUT_LIMIT {
        return Err(ContainerError::OutputLimit.into());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| ContainerError::InvalidOutput)?;
    let mut rows = vec![];
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let row: DockerRow =
            serde_json::from_str(line).map_err(|_| ContainerError::InvalidOutput)?;
        if !valid_id(&row.id) {
            return Err(ContainerError::InvalidOutput.into());
        }
        if rows.len() >= 1024 {
            return Err(ContainerError::OutputLimit.into());
        }
        rows.push(row);
    }
    Ok(rows)
}
pub(crate) fn attribute(rows: &[DockerRow], roots: &[ProjectRoot]) -> Vec<ContainerInfo> {
    rows.iter()
        .map(|row| {
            let compose_project = row.labels.split(',').find_map(|label| {
                label
                    .strip_prefix("com.docker.compose.project=")
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            });
            let project_id = devbox_core::project_root::compose_project(&row.labels, roots);
            ContainerInfo {
                id: row.id.clone(),
                name: row.names.clone(),
                image: row.image.clone(),
                state: row.state.clone(),
                status: row.status.clone(),
                ports: row.ports.clone(),
                compose_project,
                project_id: project_id.map(str::to_owned),
            }
        })
        .collect()
}
pub(crate) enum CliOutput {
    Missing,
    Finished { success: bool, stdout: Vec<u8> },
}
fn should_warn(dedupe: &WarnSlot, key: String) -> bool {
    let Some(slot) = dedupe else {
        return true;
    };
    let mut guard = slot.lock().expect("container warn dedupe");
    if guard.as_deref() == Some(key.as_str()) {
        return false;
    }
    *guard = Some(key);
    true
}
fn clear_warn(dedupe: &WarnSlot) {
    if let Some(slot) = dedupe {
        *slot.lock().expect("container warn dedupe") = None;
    }
}
async fn read_bounded(
    reader: impl AsyncRead + Unpin,
    limit: usize,
    dedupe: &WarnSlot,
) -> R<Vec<u8>> {
    let mut bytes = vec![];
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|error| {
            if should_warn(dedupe, format!("read:{error}")) {
                tracing::warn!(%error, "container CLI output read failed");
            }
            ContainerError::Failed
        })?;
    if bytes.len() > limit {
        return Err(ContainerError::OutputLimit.into());
    }
    Ok(bytes)
}
async fn run_cli(
    program: PathBuf,
    args: Vec<String>,
    timeout: Duration,
    cancel: CancellationToken,
    dedupe: WarnSlot,
) -> R<CliOutput> {
    if cancel.is_cancelled() {
        return Err(ContainerError::Cancelled.into());
    }
    let mut command = tokio::process::Command::new(program);
    #[cfg(unix)]
    command.process_group(0);
    let mut child = match command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
    {
        Ok(child) => child,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            clear_warn(&dedupe);
            return Ok(CliOutput::Missing);
        }
        Err(error) => {
            if should_warn(&dedupe, format!("spawn:{error}")) {
                tracing::warn!(%error, "container CLI spawn failed");
            }
            return Err(ContainerError::Unavailable.into());
        }
    };
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let result = tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(ContainerError::Cancelled.into()),
        _ = tokio::time::sleep(timeout) => Err(ContainerError::Timeout.into()),
        result = async {
            let (stdout, _) = tokio::try_join!(read_bounded(stdout, OUTPUT_LIMIT, &dedupe), read_bounded(stderr, STDERR_LIMIT, &dedupe))?;
            let status = child.wait().await.internal("wait container CLI")?;
            if !status.success() {
                if should_warn(&dedupe, format!("exit:{:?}", status.code())) {
                    tracing::warn!(status = ?status.code(), "container CLI failed");
                }
            } else {
                clear_warn(&dedupe);
            }
            Ok(CliOutput::Finished { success: status.success(), stdout })
        } => result,
    };
    if result.is_err() {
        // Signal only while the unreaped group leader still pins its PID.
        #[cfg(unix)]
        if let Some(pid) = child
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .filter(|id| *id > 0)
        {
            use nix::{
                sys::signal::{Signal, killpg},
                unistd::Pid,
            };
            let _ = killpg(Pid::from_raw(pid), Signal::SIGKILL);
        }
        let _ = child.start_kill();
    }
    let _ = child.wait().await;
    result
}

#[cfg(test)]
mod warn_dedupe_tests {
    use super::*;

    #[test]
    fn list_warn_dedupes_identical_errors_until_cleared_while_actions_always_warn() {
        let slot: WarnSlot = Some(Arc::default());
        assert!(should_warn(&slot, "exit:Some(1)".into()));
        assert!(!should_warn(&slot, "exit:Some(1)".into()));
        assert!(should_warn(&slot, "exit:Some(2)".into()));
        clear_warn(&slot);
        assert!(should_warn(&slot, "exit:Some(1)".into()));
        assert!(should_warn(&None, "action".into()));
        assert!(should_warn(&None, "action".into()));
    }
}
