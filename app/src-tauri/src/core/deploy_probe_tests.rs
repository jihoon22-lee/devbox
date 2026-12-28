use super::*;
use crate::core::supervision::PreparationError;
use std::{sync::Mutex, time::Duration};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn a_stalled_first_probe_returns_before_the_next_cold_start_window() {
    let mut cmd = Command::new("sh");
    cmd.args(["-c", "exec sleep 30"]);
    let observed = Mutex::new(Vec::new());
    let work = startup::run(
        cmd,
        SetupTrigger::Launch,
        true,
        CancellationToken::new(),
        async || panic!("no install before the systemd confirmation"),
        |phase| observed.lock().unwrap().push(phase.name()),
    );
    tokio::pin!(work);
    tokio::time::pause();
    tokio::select! {
        biased;
        result=&mut work=>panic!("unexpected return {result:?}"),
        _=std::future::ready(())=>{},
    }
    tokio::time::advance(Duration::from_secs(3)).await;
    tokio::time::resume();
    let result = tokio::time::timeout(Duration::from_secs(2), work)
        .await
        .expect("stalled probe");
    assert!(matches!(
        result,
        Err(PreparationError::Probe(ShellError::Timeout))
    ));
    assert_eq!(
        *observed.lock().unwrap(),
        [
            "probe-start",
            "probe-spawned",
            "probe-timeout",
            "probe-reaped"
        ]
    );
}

#[tokio::test]
async fn cold_probe_window_is_kept_on_a_second_attempt_and_on_explicit_choices() {
    for (trigger, first) in [
        (SetupTrigger::Launch, false),
        (SetupTrigger::DistroChoice, true),
        (SetupTrigger::Retry, true),
    ] {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "exec sleep 30"]);
        let cancel = CancellationToken::new();
        let observed = Mutex::new(Vec::new());
        let work = startup::run(
            cmd,
            trigger,
            first,
            cancel.clone(),
            async || panic!("no installation"),
            |phase| observed.lock().unwrap().push(phase.name()),
        );
        tokio::pin!(work);
        tokio::time::pause();
        tokio::select! {
            biased;
            result=&mut work=>panic!("unexpected return {result:?}"),
            _=std::future::ready(())=>{},
        }
        tokio::time::advance(Duration::from_secs(14)).await;
        tokio::select! {
            biased;
            result=&mut work=>panic!("cold probe cut short {result:?}"),
            _=std::future::ready(())=>{},
        }
        tokio::time::resume();
        cancel.cancel();
        assert!(matches!(
            work.await,
            Err(PreparationError::Probe(ShellError::Cancelled))
        ));
        assert_eq!(
            *observed.lock().unwrap(),
            ["probe-start", "probe-spawned", "probe-reaped"]
        );
    }
}
