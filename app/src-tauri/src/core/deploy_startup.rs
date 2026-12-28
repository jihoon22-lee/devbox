//! Keep the verified launch process and its pipes for the first bridge.
//! A binary transfer ends at EOF and still needs a separate bridge.
use super::{BundledBinary, SYSTEMD_OFF_EXIT, SetupTrigger, Transfer, split_setup_doctor_error};
use crate::core::{
    diagnostics::describe,
    paint_trace::StartPhase,
    process::{self, PipedChild, ShellError},
    supervision::PreparationError,
};
use std::time::Duration;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::watch,
    time::Instant,
};
use tokio_util::sync::CancellationToken;

// A stalled first wsl.exe has not seen a digest and cannot install.
// Subsequent attempts and explicit choices keep the full cold boot window.
const FIRST_PROBE: Duration = Duration::from_secs(3);
const COLD_PROBE: Duration = Duration::from_secs(15);
const INSTALL: Duration = Duration::from_secs(120);
const SETUP: Duration = Duration::from_secs(120);
// The JSON reports cannot contain a literal NUL. The shell emits this
// record only after both commands returned zero, then waits for the ACK.
const STARTED: &[u8] = b"\0DEVBOX-STARTED/1\n";
const ACK: &[u8] = b"DEVBOX-START-BRIDGE/1\n";

enum Exchange {
    Report(Vec<u8>),
    Ready(ChildStdin, ChildStdout),
}

#[derive(Debug)]
pub struct ReadyBridge(PipedChild);

async fn acknowledge(input: &mut (impl AsyncWrite + Unpin)) -> std::io::Result<()> {
    // Windows may finish write_all when the pipe write has only been queued.
    input.write_all(ACK).await?;
    input.flush().await
}

impl ReadyBridge {
    pub async fn discard(mut self) {
        self.0.reap().await;
    }

    /// Only the first bridge attempt can use this shell. A broken pipe here
    /// belongs to bridge reconnection, never to the installer retry policy.
    pub async fn start(mut self, cancel: &CancellationToken) -> Result<PipedChild, ShellError> {
        let input = self.0.child.stdin.as_mut().expect("verified startup stdin");
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(ShellError::Cancelled),
            sent = tokio::time::timeout(Duration::from_secs(10), acknowledge(input)) =>
                sent.map_err(|_| ShellError::Timeout).and_then(|r| r.map_err(ShellError::Io)),
        };
        if let Err(error) = result {
            self.discard().await;
            return Err(error);
        }
        Ok(self.0)
    }
}

enum Step {
    Probe,
    Install,
    Setup { reuse: bool },
}

struct Progress {
    step: Step,
    trigger: SetupTrigger,
    deadline: watch::Sender<Instant>,
    cancel: CancellationToken,
}

// A partial line at EOF is never permission to send data. Unexpected text
// still reaches the WSL error decoder, including UTF-16 diagnostics.
async fn line(out: &mut BufReader<ChildStdout>) -> Result<Vec<u8>, ShellError> {
    let mut bytes = Vec::new();
    out.take(process::OUTPUT_LIMIT as u64 + 1)
        .read_until(b'\n', &mut bytes)
        .await?;
    if bytes.len() > process::OUTPUT_LIMIT {
        return Err(ShellError::OutputLimit);
    }
    Ok(bytes)
}

fn reply(bytes: &[u8]) -> Option<&[u8]> {
    bytes.ends_with(b"\n").then(|| process::first_line(bytes))
}

async fn unexpected(
    mut bytes: Vec<u8>,
    out: BufReader<ChildStdout>,
) -> Result<Exchange, ShellError> {
    let remaining = process::OUTPUT_LIMIT + 1 - bytes.len();
    out.take(remaining as u64).read_to_end(&mut bytes).await?;
    if bytes.len() > process::OUTPUT_LIMIT {
        return Err(ShellError::OutputLimit);
    }
    Ok(Exchange::Report(bytes))
}

fn has_doctor(report: &[u8]) -> bool {
    report
        .split_inclusive(|&byte| byte == b'\n')
        .any(|line| line == super::SETUP_DOCTOR_MARKER.as_bytes())
}

async fn ready_bridge(
    input: ChildStdin,
    mut output: BufReader<ChildStdout>,
) -> Result<Exchange, ShellError> {
    let mut report = Vec::new();
    loop {
        let start = report.len();
        let n = (&mut output)
            .take((process::OUTPUT_LIMIT + 1 - start) as u64)
            .read_until(b'\n', &mut report)
            .await?;
        if report.len() > process::OUTPUT_LIMIT {
            return Err(ShellError::OutputLimit);
        }
        if n == 0 {
            // Setup or doctor failed. Keep the original status and diagnostics.
            return Ok(Exchange::Report(report));
        }
        if &report[start..] == STARTED {
            if !has_doctor(&report[..start]) || !output.buffer().is_empty() {
                return Err(ShellError::Invalid(
                    "WSL 시작 단계를 확인하지 못했습니다".into(),
                ));
            }
            return Ok(Exchange::Ready(input, output.into_inner()));
        }
    }
}

impl Progress {
    async fn exchange(
        &mut self,
        mut input: ChildStdin,
        output: ChildStdout,
        bundle: impl AsyncFnOnce() -> Result<BundledBinary, ShellError>,
        mark: &impl Fn(StartPhase),
    ) -> Result<Exchange, ShellError> {
        let mut output = BufReader::new(output);
        let mut ready = line(&mut output).await?;
        // Optional timing marker only. Keep the same probe deadline and require
        // a complete user-manager confirmation before offering any data.
        if reply(&ready) == Some(b"DEVBOX-SHELL/1") {
            mark(StartPhase::ProbeShell);
            ready = line(&mut output).await?;
        }
        if reply(&ready) != Some(b"DEVBOX-PROBE/1") {
            drop(input);
            return unexpected(ready, output).await;
        }
        // From here on, even a vsock error must not run the installer again.
        self.step = Step::Install;
        self.deadline.send_replace(Instant::now() + INSTALL);
        mark(StartPhase::Systemd);
        mark(StartPhase::UserManager);
        let binary = bundle().await?;
        mark(StartPhase::BundleRead);
        mark(StartPhase::BundleHash);
        if self.cancel.is_cancelled() {
            return Err(ShellError::Cancelled);
        }
        let size = if self.trigger.forces_restart() {
            String::new()
        } else {
            binary.size.to_string()
        };
        input
            .write_all(format!("{}\n{size}\n", binary.sha).as_bytes())
            .await?;
        let answer = line(&mut output).await?;
        let Some(transfer) = reply(&answer).and_then(Transfer::parse) else {
            drop(input);
            return unexpected(answer, output).await;
        };
        let reuse = transfer == Transfer::Kept && self.trigger == SetupTrigger::Launch;
        let (sending, retained) = match (transfer, reuse) {
            (Transfer::Sent, _) => (Some(input), None),
            (_, true) => (None, Some(input)),
            _ => {
                drop(input);
                (None, None)
            }
        };
        let send = async {
            if let Some(mut input) = sending {
                let bytes = binary.into_bytes().await?;
                input.write_all(&bytes).await?;
                input.shutdown().await?;
            }
            Ok::<_, ShellError>(())
        };
        // Keep draining stdout while a large binary is in flight. 'send'
        // alone doesn't mean that publishing and verification succeeded.
        let confirm = async {
            let installed = line(&mut output).await?;
            if reply(&installed) != Some(b"DEVBOX-INSTALLED/1") {
                drop(retained);
                return unexpected(installed, output).await;
            }
            self.step = Step::Setup { reuse };
            self.deadline.send_replace(Instant::now() + SETUP);
            mark(transfer.phase());
            match retained {
                Some(input) => ready_bridge(input, output).await,
                None => process::read_bounded(output).await.map(Exchange::Report),
            }
        };
        let ((), report) = tokio::try_join!(send, confirm)?;
        Ok(report)
    }

    async fn prepare(
        &mut self,
        child: &mut Child,
        bundle: impl AsyncFnOnce() -> Result<BundledBinary, ShellError>,
        mark: &impl Fn(StartPhase),
    ) -> Result<bool, ShellError> {
        let input = child.stdin.take().expect("piped stdin");
        let output = child.stdout.take().expect("piped stdout");
        // Drain startup diagnostics concurrently. On handoff the same stderr
        // remains open for the bounded bridge diagnostics reader.
        let (report, diagnostics) = {
            let exchange = self.exchange(input, output, bundle, mark);
            let errors = process::read_bounded(child.stderr.as_mut().expect("piped stderr"));
            tokio::pin!(exchange, errors);
            tokio::select! {
                biased;
                result = &mut errors => {
                    let bytes = result?;
                    (exchange.await?, bytes)
                }
                result = &mut exchange => match result? {
                    held @ Exchange::Ready(..) => (held, Vec::new()),
                    done => (done, errors.await?),
                }
            }
        };
        match report {
            Exchange::Ready(input, output) => {
                child.stdin = Some(input);
                child.stdout = Some(output);
                Ok(true)
            }
            Exchange::Report(stdout) => {
                let status = child.wait().await?;
                if !status.success() {
                    return Err(ShellError::Exit {
                        code: status.code(),
                        stdout: crate::core::wsl::decode_output(&stdout),
                        stderr: crate::core::wsl::decode_output(&diagnostics),
                    });
                }
                if !matches!(self.step, Step::Setup { reuse: false }) || !has_doctor(&stdout) {
                    return Err(ShellError::Invalid(
                        "WSL 시작 단계를 확인하지 못했습니다".into(),
                    ));
                }
                Ok(false)
            }
        }
    }
}

pub async fn run(
    command: Command,
    trigger: SetupTrigger,
    first_probe: bool,
    cancel: CancellationToken,
    bundle: impl AsyncFnOnce() -> Result<BundledBinary, ShellError>,
    mark: impl Fn(StartPhase),
) -> Result<Option<ReadyBridge>, PreparationError> {
    if cancel.is_cancelled() {
        return Err(PreparationError::Probe(ShellError::Cancelled));
    }
    let probe = if first_probe && trigger == SetupTrigger::Launch {
        FIRST_PROBE
    } else {
        COLD_PROBE
    };
    let (timer, mut deadline) = watch::channel(Instant::now() + probe);
    mark(StartPhase::ProbeStart);
    let mut owned = PipedChild::spawn(command)
        .await
        .map_err(PreparationError::Probe)?;
    mark(StartPhase::ProbeSpawned);
    let mut progress = Progress {
        step: Step::Probe,
        trigger,
        deadline: timer,
        cancel: cancel.clone(),
    };
    let result = {
        let work = tokio::time::timeout(
            probe + INSTALL + SETUP,
            progress.prepare(&mut owned.child, bundle, &mark),
        );
        tokio::pin!(work);
        loop {
            let due = *deadline.borrow_and_update();
            tokio::select! {
                biased;
                _=cancel.cancelled()=>break Err(ShellError::Cancelled),
                result=&mut work=>break result.unwrap_or(Err(ShellError::Timeout)),
                _=deadline.changed()=>continue,
                _=tokio::time::sleep_until(due)=>break Err(ShellError::Timeout),
            }
        }
    };
    let error = match result {
        Ok(reuse) => {
            mark(StartPhase::Setup);
            mark(StartPhase::Doctor);
            return Ok(reuse.then_some(ReadyBridge(owned)));
        }
        Err(error) => error,
    };
    let probing = matches!(progress.step, Step::Probe);
    if probing && matches!(error, ShellError::Timeout) {
        mark(StartPhase::ProbeTimeout);
    }
    // A failed or cancelled generation never leaves a child for its successor.
    owned.reap().await;
    if probing {
        mark(StartPhase::ProbeReaped);
    }
    Err(match progress.step {
        Step::Probe => PreparationError::Probe(match error {
            ShellError::Exit {
                code: Some(SYSTEMD_OFF_EXIT),
                ..
            } => ShellError::SystemdOff,
            other => other,
        }),
        Step::Install => PreparationError::Deployment(error),
        Step::Setup { .. } => {
            let (error, kind) = split_setup_doctor_error(error);
            PreparationError::Deployment(describe(error, kind))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{BufWriter, duplex};

    #[tokio::test]
    async fn handoff_guard_checks_a_buffered_ack_before_reporting_success() {
        // A Windows ChildStdin may accept the entire ACK before its write completes.
        let (pipe, reader) = duplex(64);
        let mut input = BufWriter::new(pipe);
        drop(reader);
        assert_eq!(
            acknowledge(&mut input).await.unwrap_err().kind(),
            std::io::ErrorKind::BrokenPipe
        );

        let (pipe, mut reader) = duplex(64);
        let mut input = BufWriter::new(pipe);
        acknowledge(&mut input).await.unwrap();
        assert!(input.buffer().is_empty());
        let mut bytes = [0; ACK.len()];
        reader.read_exact(&mut bytes).await.unwrap();
        assert_eq!(bytes, ACK);
    }
}
