//! One worker owns each attempt until cancellation cleanup has finished. The first attempt is
//! the automatic start; every later one answers `gate_retry`: a distro choice when it carries a
//! distro, [다시 시도] otherwise. The attempt gets that as its `SetupTrigger`.
use super::{
    deploy::{SetupTrigger, startup::ReadyBridge},
    process::ShellError,
};
use std::future::Future;
use std::time::Duration;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
pub async fn run<F, Fut>(
    mut retries: watch::Receiver<Option<String>>,
    stop: CancellationToken,
    mut attempt: F,
) where
    F: FnMut(u64, Option<String>, SetupTrigger, CancellationToken) -> Fut,
    Fut: Future<Output = ()>,
{
    let mut generation = 0u64;
    let mut retried = false;
    loop {
        if stop.is_cancelled() {
            return;
        }
        generation = generation.checked_add(1).expect("generation exhausted");
        let forced = retries.borrow_and_update().clone();
        let trigger = match (retried, &forced) {
            (false, _) => SetupTrigger::Launch,
            (true, Some(_)) => SetupTrigger::DistroChoice,
            (true, None) => SetupTrigger::Retry,
        };
        let cancel = stop.child_token();
        let work = attempt(generation, forced, trigger, cancel.clone());
        tokio::pin!(work);
        tokio::select! {
            // A pending user action wins even when the probe delay expires in the same poll.
            biased;
            _=stop.cancelled()=>{cancel.cancel();work.await;return;}
            changed=retries.changed()=>{cancel.cancel();work.await;if changed.is_err(){return;}}
            _=&mut work=>{tokio::select!{_=stop.cancelled()=>return,changed=retries.changed()=>{if changed.is_err(){return;}}}}
        }
        // Only a retry request (`gate_retry`) gets here.
        retried = true;
    }
}

/// A timeout or transport failure after installation was authorized is
/// ambiguous. Never repeat that attempt automatically.
#[derive(Debug)]
pub enum PreparationError {
    Probe(ShellError),
    Deployment(ShellError),
}

impl PreparationError {
    fn retryable(&self) -> bool {
        matches!(self, Self::Probe(error) if transient_probe_error(error))
    }
}

pub async fn prepare_wsl<P, W>(
    trigger: SetupTrigger,
    cancel: &CancellationToken,
    mut attempt: impl FnMut() -> P,
    reconnecting: impl FnOnce(),
    mut sleep: impl FnMut(Duration) -> W,
) -> Result<Option<ReadyBridge>, ShellError>
where
    P: Future<Output = Result<Option<ReadyBridge>, PreparationError>>,
    W: Future<Output = ()>,
{
    let mut started = tokio::time::Instant::now();
    let mut result = attempt().await;
    if trigger == SetupTrigger::Launch && result.as_ref().is_err_and(PreparationError::retryable) {
        reconnecting();
        for seconds in [2, 5, 10] {
            // Space out starts. A probe that already timed out and reaped
            // its child has usually consumed the whole interval.
            let remaining = Duration::from_secs(seconds).saturating_sub(started.elapsed());
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(ShellError::Cancelled),
                _ = sleep(remaining) => {}
            }
            started = tokio::time::Instant::now();
            result = attempt().await;
            if !result.as_ref().is_err_and(PreparationError::retryable) {
                break;
            }
        }
    }
    result.map_err(|error| match error {
        PreparationError::Probe(error) | PreparationError::Deployment(error) => error,
    })
}

fn transient_probe_error(error: &ShellError) -> bool {
    match error {
        ShellError::Timeout => true,
        ShellError::Exit {
            code,
            stdout,
            stderr,
        } => {
            *code == Some(0x8007274c_u32 as i32)
                || [stdout, stderr].iter().any(|text| {
                    text.split(|c: char| !c.is_ascii_alphanumeric())
                        .any(|word| {
                            word.eq_ignore_ascii_case("0x8007274c")
                                || word.eq_ignore_ascii_case("UtilAcceptVsock")
                                || word.eq_ignore_ascii_case("UtilConnectVsock")
                                || word.eq_ignore_ascii_case("vsock")
                        })
                })
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    #[tokio::test]
    async fn retries_are_coalesced_and_cleanup_precedes_next_generation() {
        let (tx, rx) = watch::channel(None);
        let stop = CancellationToken::new();
        let active = Arc::new(AtomicUsize::new(0));
        let count = active.clone();
        let cancel = stop.clone();
        let task = tokio::spawn(run(rx, cancel, move |_, _, _, token| {
            let active = count.clone();
            async move {
                assert_eq!(active.fetch_add(1, Ordering::SeqCst), 0);
                token.cancelled().await;
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                assert_eq!(active.fetch_sub(1, Ordering::SeqCst), 1);
            }
        }));
        tokio::task::yield_now().await;
        for i in 0..50 {
            tx.send_replace(Some(format!("distro-{i}")));
            tokio::task::yield_now().await;
        }
        stop.cancel();
        task.await.unwrap();
        assert_eq!(active.load(Ordering::SeqCst), 0);
    }
    #[tokio::test]
    async fn each_run_names_what_started_it() {
        let (tx, rx) = watch::channel(None);
        let stop = CancellationToken::new();
        let (seen, mut runs) = tokio::sync::mpsc::unbounded_channel();
        let task = tokio::spawn(run(rx, stop.clone(), move |generation, _, trigger, _| {
            seen.send((generation, trigger)).unwrap();
            async {}
        }));
        // The automatic start, a distro chosen on the connection screen, then [다시 시도].
        assert_eq!(runs.recv().await, Some((1, SetupTrigger::Launch)));
        tx.send_replace(Some("distro".into()));
        assert_eq!(runs.recv().await, Some((2, SetupTrigger::DistroChoice)));
        tx.send_replace(None);
        assert_eq!(runs.recv().await, Some((3, SetupTrigger::Retry)));
        stop.cancel();
        task.await.unwrap();
    }
    #[tokio::test]
    async fn a_retry_during_a_running_attempt_forces_the_restart() {
        // [다시 시도] usually arrives while the bridge loop still runs: the attempt is still
        // waiting on its token, so the loop takes its `changed` arm, not the finished one.
        let (tx, rx) = watch::channel(None);
        let stop = CancellationToken::new();
        let (seen, mut runs) = tokio::sync::mpsc::unbounded_channel();
        let task = tokio::spawn(run(
            rx,
            stop.clone(),
            move |generation, _, trigger: SetupTrigger, token: CancellationToken| {
                seen.send((generation, trigger.forces_restart())).unwrap();
                async move { token.cancelled().await }
            },
        ));
        assert_eq!(runs.recv().await, Some((1, false)));
        tx.send_replace(None);
        assert_eq!(runs.recv().await, Some((2, true)));
        stop.cancel();
        task.await.unwrap();
    }
    #[tokio::test(start_paused = true)]
    async fn a_timeout_then_a_success_deploys_once_without_a_restart() {
        let trigger = SetupTrigger::Launch;
        let mut calls = 0;
        let mut delays = vec![];
        let mut notices = 0;
        let mut installs = vec![];
        prepare_wsl(
            trigger,
            &CancellationToken::new(),
            || {
                calls += 1;
                std::future::ready(if calls == 1 {
                    Err(PreparationError::Probe(ShellError::Timeout))
                } else {
                    installs.push(trigger.forces_restart());
                    Ok(None)
                })
            },
            || notices += 1,
            |delay| {
                delays.push(delay);
                std::future::ready(())
            },
        )
        .await
        .unwrap();
        assert_eq!(calls, 2);
        assert_eq!(delays, [Duration::from_secs(2)]);
        assert_eq!(notices, 1);
        assert_eq!(installs, [false]);
    }

    fn exit(stdout: &str, stderr: &str) -> ShellError {
        ShellError::Exit {
            code: Some(1),
            stdout: stdout.into(),
            stderr: stderr.into(),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn waiting_for_the_probe_and_reaping_its_child_count_towards_backoff() {
        let mut attempts = [3_000, 15_000, 250, 40].into_iter();
        let mut delays = Vec::new();
        prepare_wsl(
            SetupTrigger::Launch,
            &CancellationToken::new(),
            || {
                let elapsed = Duration::from_millis(attempts.next().unwrap());
                async move {
                    tokio::time::advance(elapsed).await;
                    match elapsed.as_millis() {
                        40 => Ok(None),
                        250 => Err(PreparationError::Probe(exit("", "vsock"))),
                        _ => Err(PreparationError::Probe(ShellError::Timeout)),
                    }
                }
            },
            || {},
            |delay| {
                delays.push(delay.as_millis());
                std::future::ready(())
            },
        )
        .await
        .unwrap();
        assert_eq!(attempts.len(), 0);
        assert_eq!(delays, [0, 0, 9750]);
    }

    #[tokio::test(start_paused = true)]
    async fn cancellation_during_cleanup_wins_when_no_backoff_remains() {
        let cancel = CancellationToken::new();
        let mut calls = 0;
        let result = prepare_wsl(
            SetupTrigger::Launch,
            &cancel,
            || {
                calls += 1;
                let token = cancel.clone();
                async move {
                    tokio::time::advance(Duration::from_secs(3)).await;
                    token.cancel();
                    Err(PreparationError::Probe(ShellError::Timeout))
                }
            },
            || {},
            |_| std::future::ready(()),
        )
        .await;
        assert!(matches!(result, Err(ShellError::Cancelled)));
        assert_eq!(calls, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn three_failed_retries_return_the_last_error_for_setup_failed() {
        let mut failures = [
            ShellError::Timeout,
            exit("Wsl/Service/0x8007274C", ""),
            exit(
                "",
                "<3>WSL (123 - ) ERROR: UtilAcceptVsock:273: accept4 failed 110",
            ),
            ShellError::Timeout,
        ]
        .into_iter();
        let mut delays = vec![];
        let mut notices = 0;
        let result = prepare_wsl(
            SetupTrigger::Launch,
            &CancellationToken::new(),
            || std::future::ready(Err(PreparationError::Probe(failures.next().unwrap()))),
            || notices += 1,
            |delay| {
                delays.push(delay.as_secs());
                std::future::ready(())
            },
        )
        .await;
        assert!(matches!(result, Err(ShellError::Timeout)));
        assert_eq!(delays, [2, 5, 10]);
        assert_eq!(notices, 1);
        assert_eq!(failures.len(), 0);
    }

    #[tokio::test]
    async fn deployment_timeout_is_final_even_after_a_probe_retry() {
        let mut calls = 0;
        let mut installs = 0;
        let result = prepare_wsl(
            SetupTrigger::Launch,
            &CancellationToken::new(),
            || {
                calls += 1;
                std::future::ready(if calls == 1 {
                    Err(PreparationError::Probe(ShellError::Timeout))
                } else {
                    installs += 1;
                    Err(PreparationError::Deployment(ShellError::Timeout))
                })
            },
            || {},
            |_| std::future::ready(()),
        )
        .await;
        assert!(matches!(result, Err(ShellError::Timeout)));
        assert_eq!((calls, installs), (2, 1));
    }

    #[tokio::test]
    async fn a_vsock_error_after_installation_was_authorized_is_final() {
        let mut calls = 0;
        let result = prepare_wsl(
            SetupTrigger::Launch,
            &CancellationToken::new(),
            || {
                calls += 1;
                std::future::ready(Err(PreparationError::Deployment(exit("", "vsock"))))
            },
            || panic!("deployment must not be retried"),
            |_| std::future::ready(()),
        )
        .await;
        assert!(matches!(result, Err(ShellError::Exit { .. })));
        assert_eq!(calls, 1);
    }

    #[test]
    fn the_connection_hresult_can_be_the_exit_code_or_the_diagnostic() {
        assert!(transient_probe_error(&ShellError::Exit {
            code: Some(0x8007274c_u32 as i32),
            stdout: String::new(),
            stderr: String::new(),
        }));
        assert!(transient_probe_error(&exit("", "Wsl/Service/0x8007274c")));
        assert!(transient_probe_error(&exit("", "VSock connection failed")));
    }

    #[tokio::test]
    async fn permanent_failures_and_explicit_attempts_do_not_wait() {
        for (trigger, error) in [
            (
                SetupTrigger::Launch,
                exit("Wsl/Service/WSL_E_DISTRO_NOT_FOUND", ""),
            ),
            (SetupTrigger::Launch, exit("", "Failed to connect to bus")),
            (SetupTrigger::Launch, exit("", "Wsl/Service/0x8007274ca")),
            (SetupTrigger::Launch, ShellError::Invalid("vsock".into())),
            (SetupTrigger::Launch, ShellError::Cancelled),
            (SetupTrigger::Launch, ShellError::SystemdOff),
            (SetupTrigger::Retry, ShellError::Timeout),
            (SetupTrigger::DistroChoice, ShellError::Timeout),
        ] {
            let mut failure = Some(error);
            let result = prepare_wsl(
                trigger,
                &CancellationToken::new(),
                || std::future::ready(Err(PreparationError::Probe(failure.take().unwrap()))),
                || panic!("unexpected reconnect"),
                |_| std::future::ready(()),
            )
            .await;
            assert!(result.is_err());
        }
    }

    #[tokio::test]
    async fn retry_choice_or_exit_interrupts_the_wait_without_an_extra_attempt() {
        for action in [
            Some(SetupTrigger::Retry),
            Some(SetupTrigger::DistroChoice),
            None,
        ] {
            let (tx, rx) = watch::channel(None);
            let stop = CancellationToken::new();
            let choice = (action == Some(SetupTrigger::DistroChoice)).then(|| "Debian".to_owned());
            let mut seen = vec![];
            let task = run(rx, stop.clone(), |generation, distro, trigger, cancel| {
                seen.push((generation, distro, trigger));
                let tx = tx.clone();
                let stop = stop.clone();
                let choice = choice.clone();
                async move {
                    if generation == 2 {
                        stop.cancel();
                        return;
                    }
                    let result = prepare_wsl(
                        trigger,
                        &cancel,
                        || std::future::ready(Err(PreparationError::Probe(ShellError::Timeout))),
                        || {},
                        |_| {
                            if action.is_none() {
                                stop.cancel();
                            } else {
                                tx.send_replace(choice.clone());
                            }
                            std::future::pending()
                        },
                    )
                    .await;
                    assert!(matches!(result, Err(ShellError::Cancelled)));
                }
            });
            tokio::time::timeout(Duration::from_secs(1), task)
                .await
                .unwrap();
            let mut expected = vec![(1, None, SetupTrigger::Launch)];
            if let Some(action) = action {
                expected.push((2, choice, action));
            }
            assert_eq!(seen, expected);
        }
    }
}
