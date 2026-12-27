//! One short-lived WSL command for the read-only probe, installation and
//! setup. The long-lived bridge still has its own pipes, job and retry loop.
use super::{BundledBinary, SYSTEMD_OFF_EXIT, SetupTrigger, Transfer, split_setup_doctor_error};
use crate::core::{
    diagnostics::describe,
    paint_trace::StartPhase,
    process::{self, ShellError},
    supervision::PreparationError,
};
use std::time::Duration;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{ChildStdin, ChildStdout, Command},
    sync::watch,
    time::Instant,
};
use tokio_util::sync::CancellationToken;

const PROBE: Duration = Duration::from_secs(15);
const INSTALL: Duration = Duration::from_secs(120);
const SETUP: Duration = Duration::from_secs(120);

enum Step {
    Probe,
    Install,
    Setup,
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
) -> Result<Vec<u8>, ShellError> {
    let remaining = process::OUTPUT_LIMIT + 1 - bytes.len();
    out.take(remaining as u64).read_to_end(&mut bytes).await?;
    if bytes.len() > process::OUTPUT_LIMIT {
        return Err(ShellError::OutputLimit);
    }
    Ok(bytes)
}

impl Progress {
    async fn exchange(
        &mut self,
        mut input: ChildStdin,
        output: ChildStdout,
        bundle: impl FnOnce() -> Result<BundledBinary, ShellError>,
        mark: &impl Fn(StartPhase),
    ) -> Result<Vec<u8>, ShellError> {
        let mut output = BufReader::new(output);
        let ready = line(&mut output).await?;
        if reply(&ready) != Some(b"DEVBOX-PROBE/1") {
            drop(input);
            return unexpected(ready, output).await;
        }
        // From here on, even a vsock error must not run the installer again.
        self.step = Step::Install;
        self.deadline.send_replace(Instant::now() + INSTALL);
        mark(StartPhase::Systemd);
        mark(StartPhase::UserManager);
        let binary = bundle()?;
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
        let send = async {
            if transfer == Transfer::Sent {
                let bytes = binary.into_bytes().await?;
                input.write_all(&bytes).await?;
                input.shutdown().await?;
            }
            drop(input);
            Ok::<(), ShellError>(())
        };
        // Keep draining stdout while a large binary is in flight. 'send'
        // alone doesn't mean that publishing and verification succeeded.
        let confirm = async {
            let installed = line(&mut output).await?;
            if reply(&installed) != Some(b"DEVBOX-INSTALLED/1") {
                return unexpected(installed, output).await;
            }
            self.step = Step::Setup;
            self.deadline.send_replace(Instant::now() + SETUP);
            mark(transfer.phase());
            process::read_bounded(output).await
        };
        let ((), report) = tokio::try_join!(send, confirm)?;
        Ok(report)
    }
}

pub async fn run(
    command: Command,
    trigger: SetupTrigger,
    cancel: CancellationToken,
    bundle: impl FnOnce() -> Result<BundledBinary, ShellError>,
    mark: impl Fn(StartPhase),
) -> Result<(), PreparationError> {
    let (timer, mut deadline) = watch::channel(Instant::now() + PROBE);
    let stop = cancel.child_token();
    let mut progress = Progress {
        step: Step::Probe,
        trigger,
        deadline: timer,
        cancel,
    };
    let result = {
        let work = process::drive(
            command,
            PROBE + INSTALL + SETUP,
            stop.clone(),
            |input, output| progress.exchange(input, output, bundle, &mark),
        );
        tokio::pin!(work);
        loop {
            let due = *deadline.borrow_and_update();
            tokio::select! {
                biased;
                result=&mut work=>break result,
                _=deadline.changed()=>continue,
                _=tokio::time::sleep_until(due)=>{
                    // drive owns the job and both pipes. Wait for it to reap
                    // the child before any retry can start.
                    stop.cancel();
                    let _=work.await;
                    break Err(ShellError::Timeout);
                }
            }
        }
    };
    let error = match result {
        Ok(output)
            if matches!(progress.step, Step::Setup)
                && output
                    .stdout
                    .split_inclusive(|&byte| byte == b'\n')
                    .any(|line| line == super::SETUP_DOCTOR_MARKER.as_bytes()) =>
        {
            mark(StartPhase::Setup);
            mark(StartPhase::Doctor);
            return Ok(());
        }
        Ok(_) => ShellError::Invalid("WSL 시작 단계를 확인하지 못했습니다".into()),
        Err(error) => error,
    };
    Err(match progress.step {
        Step::Probe => PreparationError::Probe(match error {
            ShellError::Exit {
                code: Some(SYSTEMD_OFF_EXIT),
                ..
            } => ShellError::SystemdOff,
            other => other,
        }),
        Step::Install => PreparationError::Deployment(error),
        Step::Setup => {
            let (error, kind) = split_setup_doctor_error(error);
            PreparationError::Deployment(describe(error, kind))
        }
    })
}
