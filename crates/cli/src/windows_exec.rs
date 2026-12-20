//! Runs inside the existing exec wrapper. Only failure to spawn permits native delegation.
use crate::client::{Client, ClientError};
use devbox_protocol::{message::ClientKind, windows::*};
use std::{
    os::unix::process::ExitStatusExt,
    path::Path,
    process::{ExitStatus, Stdio},
    time::Duration,
};
use tokio::{
    io::{AsyncWrite, AsyncWriteExt},
    process::Command,
};
use zeroize::Zeroizing;

#[cfg(test)]
#[path = "windows_exec_probe_tests.rs"]
mod probe_tests;
#[cfg(test)]
#[path = "windows_exec_ready_tests.rs"]
mod ready_tests;
#[derive(Debug, PartialEq, Eq)]
enum Direct {
    Unavailable,
    Finished(i32),
    Failed,
}
async fn direct(
    request: &RunWindows,
    executable: &Path,
    started: tokio::sync::oneshot::Sender<()>,
) -> Direct {
    if !request.tracked() {
        return Direct::Failed;
    }
    let request = request.clone();
    let executable = executable.to_path_buf();
    let cancel = tokio_util::sync::CancellationToken::new();
    let _guard = cancel.clone().drop_guard();
    tokio::spawn(async move {
        let mut child=match Command::new(executable).args(["-NoProfile","-NonInteractive","-Command",POWERSHELL_BOOTSTRAP])
            .stdin(Stdio::piped()).stdout(Stdio::inherit()).stderr(Stdio::inherit()).kill_on_drop(true).spawn() {
            Ok(child)=>child,Err(_)=>return Direct::Unavailable,
        };
        let bytes=Zeroizing::new(serde_json::to_vec(&request).expect("Windows request DTO"));
        drop(request);
        let mut input=child.stdin.take().expect("Windows stdin");
        let wrote=tokio::select! {_=cancel.cancelled()=>false,result=tokio::time::timeout(Duration::from_secs(10),input.write_all(&bytes))=>matches!(result,Ok(Ok(())))};
        drop(input);drop(bytes);
        if !wrote {let _=child.kill().await;let _=child.wait().await;return Direct::Failed;}
        let _ = started.send(());
        let status=tokio::select! {_=cancel.cancelled()=>None,status=child.wait()=>status.ok()};
        match status {
            Some(status)=>Direct::Finished(status.code().unwrap_or(1)),
            None=>{let _=child.kill().await;let _=child.wait().await;Direct::Failed},
        }
    }).await.unwrap_or(Direct::Failed)
}
/// The daemon gate is the only readiness authority. Not-ready replies and failures retry
/// at the cadence; a hint (native Ready event) only wakes an earlier retry.
/// Gate polling schedule. Each not-ready probe starts PowerShell on Windows, so after the
/// service's readiness window the wrapper backs off exponentially instead of polling every
/// second for the run's whole life. Not-ready semantics are unchanged; a native Ready hint
/// still wakes the next poll immediately.
#[derive(Clone, Copy, Debug)]
struct Cadence {
    base: Duration,
    settle: Duration,
    max: Duration,
}
impl Cadence {
    fn windows(ready_timeout_sec: u32) -> Self {
        Self {
            base: Duration::from_secs(1),
            settle: Duration::from_secs(ready_timeout_sec.into()),
            max: Duration::from_secs(30),
        }
    }
    #[cfg(test)]
    fn fixed(delay: Duration) -> Self {
        Self {
            base: delay,
            settle: Duration::MAX,
            max: delay,
        }
    }
    /// Delay after a not-ready reply at `elapsed` since polling began.
    fn next(&self, previous: Option<Duration>, elapsed: Duration) -> Duration {
        if elapsed < self.settle {
            return self.base;
        }
        previous
            .map_or(self.base, |delay| delay.saturating_mul(2))
            .clamp(self.base, self.max)
    }
}
async fn poll_ready<F, P>(mut accept: F, hint: &tokio::sync::Notify, cadence: Cadence)
where
    F: FnMut() -> P,
    P: std::future::Future<Output = bool>,
{
    let started = tokio::time::Instant::now();
    let mut delay = None;
    while !accept().await {
        let next = cadence.next(delay, started.elapsed());
        delay = Some(next);
        tokio::select! {_=tokio::time::sleep(next)=>{},_=hint.notified()=>{}}
    }
}
/// One readiness question. `Ok(false)` is a not-ready reply, a refusal by the daemon included;
/// `Err` means the connection itself failed.
async fn accepted(client: &Client, id: &RunIdentity) -> Result<bool, ClientError> {
    match client.raw_call("windows.ready", id, None).await {
        Ok(reply) => Ok(serde_json::from_str::<WindowsReadiness>(&reply)
            .is_ok_and(|ready| ready == WindowsReadiness::Ready)),
        Err(ClientError::Rpc { .. } | ClientError::Decode(_)) => Ok(false),
        Err(error) => Err(error),
    }
}
/// The run's daemon connection for readiness questions. A daemon restart closes it; the next
/// question then reconnects with a new Hello, 250 ms after the loss and doubling up to 5 s
/// between tries, and asks again. Only `windows.ready` is ever asked again: the gate answers it
/// idempotently, and nothing that was in flight is re-sent. The ready poll owns this loop, so
/// it ends with the run.
struct Gate<C> {
    client: tokio::sync::Mutex<Option<Client>>,
    connect: C,
}
impl<C, F> Gate<C>
where
    C: Fn() -> F,
    F: std::future::Future<Output = Result<Client, ClientError>>,
{
    fn new(client: Option<Client>, connect: C) -> Self {
        Self {
            client: tokio::sync::Mutex::new(client),
            connect,
        }
    }
    async fn ask(&self, id: &RunIdentity) -> bool {
        let mut client = self.client.lock().await;
        let mut delay = None;
        loop {
            if let Some(connected) = client.as_ref() {
                match accepted(connected, id).await {
                    Ok(ready) => return ready,
                    Err(_) => *client = None,
                }
            }
            let next = delay.map_or(Duration::from_millis(250), |previous: Duration| {
                (previous * 2).min(Duration::from_secs(5))
            });
            delay = Some(next);
            tokio::time::sleep(next).await;
            *client = (self.connect)().await.ok();
        }
    }
    fn into_client(self) -> Option<Client> {
        self.client.into_inner()
    }
}
/// Never completes; the wrapper never asks the gate for a no-port service.
async fn readiness<F, P>(ports: &[u16], accept: F, hint: &tokio::sync::Notify, cadence: Cadence)
where
    F: FnMut() -> P,
    P: std::future::Future<Output = bool>,
{
    if !ports.is_empty() {
        poll_ready(accept, hint, cadence).await;
    }
    std::future::pending::<()>().await;
}
pub async fn run(run_id: String) -> anyhow::Result<ExitStatus> {
    let attempt_id = std::env::var("DEVBOX_RUN_ATTEMPT")
        .map_err(|_| anyhow::anyhow!("Windows attempt is unavailable"))?;
    let id = RunIdentity { run_id, attempt_id };
    let paths = crate::paths()?;
    let connect = || Client::connect(&paths.socket, ClientKind::Cli, paths.instance.as_str());
    let client = connect().await?;
    let input = client.raw_call("windows.prepare", &id, None).await?;
    let mut prepared: PreparedWindows = serde_json::from_str(&input)?;
    for key in &prepared.injected {
        let value = std::env::var(key)
            .map_err(|_| anyhow::anyhow!("Windows secret environment is unavailable"))?;
        prepared.request.env.insert(key.clone(), value);
    }
    let interop = std::path::PathBuf::from(prepared.interop);
    let cadence = Cadence::windows(prepared.ready_timeout_sec);
    let request = prepared.request;
    let (started, began) = tokio::sync::oneshot::channel();
    let direct = direct(&request, &interop, started);
    tokio::pin!(direct);
    let hint = tokio::sync::Notify::new();
    let gate = Gate::new(Some(client), connect);
    let ready = async {
        if began.await.is_ok() {
            let accept = || gate.ask(&id);
            readiness(&request.ports, accept, &hint, cadence).await;
        }
        std::future::pending::<()>().await;
    };
    let result = tokio::select! {result=&mut direct=>result,_=ready=>unreachable!()};
    let code = match result {
        Direct::Finished(code) => Some(code),
        Direct::Failed => None,
        // Unknown completion must not trigger systemd service auto-restart. A spawn failure
        // never started the ready poll, so this is still the first connection.
        Direct::Unavailable => match gate.into_client() {
            Some(client) => delegated(&client, &id, &request, cadence).await.ok(),
            None => None,
        },
    };
    if let Some(code) = code {
        let assigned =
            devbox_runtime::windows::windows_to_wsl(&request.observation.assigned_path).ok();
        if let Some(error) = bootstrap_error(code, assigned.as_deref()) {
            eprintln!("{}", observer_unavailable_line(&error));
        }
        devbox_runtime::exit_record::ExitStore::new(&paths.data_dir.join("runs"), &id.run_id)?
            .record_windows_exit(&id.attempt_id, code)?;
        Ok(known_exit(code))
    } else {
        Ok(unknown_exit())
    }
}
async fn delegated(
    client: &Client,
    id: &RunIdentity,
    request: &RunWindows,
    cadence: Cadence,
) -> anyhow::Result<i32> {
    if !request.tracked() {
        anyhow::bail!("Windows observation is unavailable");
    }
    let stream = tokio::time::timeout(
        Duration::from_secs(10),
        client.open_stream("windows.run", request),
    )
    .await
    .map_err(|_| anyhow::anyhow!("Windows execution result is unknown"))??;
    let read = || async { stream.read_chunk().await.map_err(anyhow::Error::from) };
    // The stream dies with this connection, so a lost one only ends the run as unknown.
    let accept = || async { accepted(client, id).await.unwrap_or(false) };
    // Each Tokio stdio handle owns its pending write. Reuse it for the whole run.
    relay(
        read,
        id,
        &request.ports,
        accept,
        cadence,
        tokio::io::stdout(),
        tokio::io::stderr(),
    )
    .await
}
/// Reads native events while polling the daemon gate concurrently. A not-ready reply never
/// aborts the stream, so an unrelated listener seen first cannot strand the run.
async fn relay<R, RF, C, A, AF>(
    read: R,
    id: &RunIdentity,
    ports: &[u16],
    accept: A,
    cadence: Cadence,
    mut stdout: impl AsyncWrite + Unpin,
    mut stderr: impl AsyncWrite + Unpin,
) -> anyhow::Result<i32>
where
    R: FnMut() -> RF,
    RF: std::future::Future<Output = anyhow::Result<Option<C>>>,
    C: AsRef<[u8]>,
    A: FnMut() -> AF,
    AF: std::future::Future<Output = bool>,
{
    let hint = tokio::sync::Notify::new();
    let result = tokio::select! {
        result = relay_events(read, id, &hint, &mut stdout, &mut stderr) => result,
        _ = readiness(ports, accept, &hint, cadence) => unreachable!(),
    };
    // write_all may only have submitted the last write. Drain both channels even on
    // disconnect or failure, and never report a known exit when either flush fails.
    let (out, err) = tokio::join!(stdout.flush(), stderr.flush());
    let code = result?;
    out?;
    err?;
    Ok(code)
}

async fn relay_events<R, RF, C>(
    mut read: R,
    id: &RunIdentity,
    hint: &tokio::sync::Notify,
    stdout: &mut (impl AsyncWrite + Unpin),
    stderr: &mut (impl AsyncWrite + Unpin),
) -> anyhow::Result<i32>
where
    R: FnMut() -> RF,
    RF: std::future::Future<Output = anyhow::Result<Option<C>>>,
    C: AsRef<[u8]>,
{
    let mut bytes = Zeroizing::new(Vec::new());
    while let Some(chunk) = read().await? {
        bytes.extend_from_slice(chunk.as_ref());
        loop {
            if bytes.len() < 4 {
                break;
            }
            let length = u32::from_le_bytes(bytes[..4].try_into().expect("event prefix")) as usize;
            if length > 64 * 1024 {
                anyhow::bail!("invalid Windows output");
            }
            if bytes.len() < length + 4 {
                break;
            }
            let event: WindowsEvent = serde_json::from_slice(&bytes[4..length + 4])?;
            bytes.drain(..length + 4);
            if event.run_id != id.run_id || event.attempt_id != id.attempt_id {
                anyhow::bail!("Windows attempt changed");
            }
            match event.event {
                WindowsOutput::Stdout { data } => stdout.write_all(&data).await?,
                WindowsOutput::Stderr { data } => stderr.write_all(&data).await?,
                WindowsOutput::Heartbeat => {}
                // A connect-level hint only; the gate decides ownership.
                WindowsOutput::Ready => hint.notify_one(),
                WindowsOutput::Finished { code } => return Ok(code),
                WindowsOutput::Failed => anyhow::bail!("Windows execution failed"),
            }
        }
    }
    anyhow::bail!("Windows execution result is unknown; no retry was attempted")
}

/// The run-log copy for `windows.observer_unavailable`: the screen table's exact text.
const OBSERVER_UNAVAILABLE_TITLE: &str =
    "Windows 작업을 시작하지 못했습니다(명령은 실행하지 않았습니다).";
const OBSERVER_UNAVAILABLE_ACTION: &str = "다시 실행하세요. 계속되면 설정 → 앱 진단을 확인하세요.";
/// The bootstrap exits 75 for itself only when its job holder was not ready, which is before
/// the `assigned` receipt is written. So 75 is the fixed code only with proof that no receipt
/// exists; with a receipt (or no proof either way) it is the user command's own exit code.
/// No output text is parsed.
fn bootstrap_error(code: i32, assigned: Option<&Path>) -> Option<devbox_runtime::RuntimeError> {
    if code != OBSERVER_UNAVAILABLE_EXIT {
        return None;
    }
    match std::fs::symlink_metadata(assigned?) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Some(devbox_runtime::RuntimeError::WindowsObserverUnavailable)
        }
        _ => None,
    }
}
fn observer_unavailable_line(error: &devbox_runtime::RuntimeError) -> String {
    format!("{error}: {OBSERVER_UNAVAILABLE_TITLE} {OBSERVER_UNAVAILABLE_ACTION}")
}
fn known_exit(code: i32) -> ExitStatus {
    ExitStatus::from_raw((if code == 0 { 0 } else { (code & 255).max(1) }) << 8)
}
fn unknown_exit() -> ExitStatus {
    ExitStatus::from_raw(nix::sys::signal::Signal::SIGUSR2 as i32)
}
#[cfg(test)]
mod tests {
    use super::*;

    fn fake(dir: &Path, body: &str) -> std::path::PathBuf {
        let path = dir.join("fake powershell");
        devbox_test_support::write_executable(&path, &format!("#!/usr/bin/python3\n{body}\n"));
        path
    }
    fn request() -> RunWindows {
        RunWindows {
            run_id: "owned-run".into(),
            attempt_id: "owned-attempt".into(),
            cwd: "C:\\owned path's\\repo".into(),
            command: "Write-Output $env:TOKEN".into(),
            env: [("TOKEN".into(), "owned-non-ascii-비밀".into())].into(),
            ports: vec![],
            observation: devbox_protocol::windows::ObservationControl {
                schema: 1,
                launch_id: "owned-launch".into(),
                nonce: "0123456789abcdef0123456789abcdef".into(),
                job_name: "Local\\Devbox.Observe.0123456789abcdef0123456789abcdef".into(),
                assigned_path: "C:\\owned\\control\\assigned.json".into(),
                grant_path: "C:\\owned\\control\\grant.json".into(),
                closed_path: "C:\\owned\\control\\closed.json".into(),
                holder_ready_path: Some("C:\\owned\\control\\holder-ready".into()),
                emptied_path: Some("C:\\owned\\control\\emptied.json".into()),
            },
        }
    }
    #[tokio::test]
    async fn windows_direct_spawn_failure_is_only_native_fallback_condition() {
        let temp = tempfile::tempdir().expect("fixture result");
        let (started, _) = tokio::sync::oneshot::channel();
        assert_eq!(
            direct(&request(), &temp.path().join("absent"), started).await,
            Direct::Unavailable
        );
        let path = fake(
            temp.path(),
            "import sys,json\nr=json.load(sys.stdin)\nassert r['env']['TOKEN']=='owned-non-ascii-비밀'\nassert not any('owned-non-ascii-비밀' in a for a in sys.argv)\nsys.exit(78)",
        );
        let (started, began) = tokio::sync::oneshot::channel();
        assert_eq!(
            direct(&request(), &path, started).await,
            Direct::Finished(78)
        );
        assert!(began.await.is_ok());
    }
    #[tokio::test]
    async fn windows_direct_invalid_observation_never_spawns_a_live_adapter() {
        let temp = tempfile::tempdir().expect("fixture");
        let marker = temp.path().join("executed");
        let executable = fake(
            temp.path(),
            &format!(
                "open({:?},'w').write('executed')",
                marker.to_str().expect("path")
            ),
        );
        let mut invalid = request();
        invalid.observation.nonce = "invalid".into();
        let (started, _) = tokio::sync::oneshot::channel();
        assert_eq!(direct(&invalid, &executable, started).await, Direct::Failed);
        assert!(!marker.exists());
    }
    #[tokio::test]
    async fn windows_direct_started_failure_never_becomes_unavailable() {
        let temp = tempfile::tempdir().expect("fixture result");
        let path = fake(temp.path(), "import sys\nsys.exit(9)");
        let (started, _) = tokio::sync::oneshot::channel();
        assert!(matches!(
            direct(&request(), &path, started).await,
            Direct::Finished(9) | Direct::Failed
        ));
    }
    #[test]
    fn exit_75_is_observer_unavailable_only_without_an_assigned_receipt() {
        let temp = tempfile::tempdir().expect("owned control directory");
        let receipt = temp.path().join("assigned.json");
        // No receipt: the bootstrap stopped at the holder wait, before any command ran.
        let error = bootstrap_error(OBSERVER_UNAVAILABLE_EXIT, Some(&receipt))
            .expect("fixed bootstrap failure");
        assert_eq!(error.to_string(), "windows.observer_unavailable");
        assert!(matches!(
            error,
            devbox_runtime::RuntimeError::WindowsObserverUnavailable
        ));
        // Success, the generic bootstrap failure and ordinary command results stay results.
        for code in [0, 1, 9, 78, 255, -1] {
            assert!(bootstrap_error(code, Some(&receipt)).is_none(), "{code}");
        }
        // With the receipt, 75 is the user command's own exit code.
        std::fs::write(&receipt, "{}").expect("owned receipt");
        assert!(bootstrap_error(OBSERVER_UNAVAILABLE_EXIT, Some(&receipt)).is_none());
        // A path that cannot be mapped proves nothing either way.
        assert!(bootstrap_error(OBSERVER_UNAVAILABLE_EXIT, None).is_none());
    }
    #[test]
    fn the_run_log_line_carries_the_screen_copy_next_to_the_code() {
        let line =
            observer_unavailable_line(&devbox_runtime::RuntimeError::WindowsObserverUnavailable);
        assert_eq!(
            line,
            "windows.observer_unavailable: Windows 작업을 시작하지 못했습니다(명령은 실행하지 않았습니다). 다시 실행하세요. 계속되면 설정 → 앱 진단을 확인하세요."
        );
        // The same strings as the screen's message table, so the two cannot drift.
        let table = include_str!("../../../app/src/rpc/systemMessages.ts");
        let start = table
            .find("\"windows.observer_unavailable\": {")
            .expect("screen entry");
        let entry = &table[start..start + table[start..].find("},").expect("entry end")];
        assert!(entry.contains(&format!("title: \"{OBSERVER_UNAVAILABLE_TITLE}\"")));
        assert!(entry.contains(&format!("action: \"{OBSERVER_UNAVAILABLE_ACTION}\"")));
    }
    #[test]
    fn windows_unknown_signal_is_distinct_from_known_exit_78() {
        assert_eq!(known_exit(78).code(), Some(78));
        assert_eq!(known_exit(256).code(), Some(1));
        assert_eq!(
            unknown_exit().signal(),
            Some(nix::sys::signal::Signal::SIGUSR2 as i32)
        );
        assert_eq!(unknown_exit().code(), None);
    }
}
