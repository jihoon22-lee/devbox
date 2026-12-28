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

#[tokio::test]
async fn probe_shell_is_not_a_confirmation_and_cannot_repeat() {
    for response in [
        "DEVBOX-SHELL/1",
        "DEVBOX-SHELL/1\n",
        "DEVBOX-SHELL/1\nDEVBOX-PROBE/1",
        "DEVBOX-SHELL/1\nDEVBOX-SHELL/1\nDEVBOX-PROBE/1\n",
    ] {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", r#"printf '%s' "$1""#, "sh", response]);
        let observed = Mutex::new(Vec::new());
        let result = startup::run(
            cmd,
            SetupTrigger::Launch,
            true,
            CancellationToken::new(),
            async || panic!("read bundle without a complete, valid probe"),
            |phase| observed.lock().unwrap().push(phase.name()),
        )
        .await;
        assert!(matches!(
            result,
            Err(PreparationError::Probe(ShellError::Invalid(_)))
        ));
        let mut expected = vec!["probe-start", "probe-spawned"];
        if response.starts_with("DEVBOX-SHELL/1\n") {
            expected.push("probe-shell");
        }
        expected.push("probe-reaped");
        assert_eq!(*observed.lock().unwrap(), expected);
    }
}

#[tokio::test]
async fn probe_shell_alone_keeps_the_probe_deadline_and_cancellation() {
    for cancel in [false, true] {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", r"printf 'DEVBOX-SHELL/1\n'; exec sleep 30"]);
        let stop = CancellationToken::new();
        let shell = tokio::sync::Notify::new();
        let observed = Mutex::new(Vec::new());
        let work = startup::run(
            cmd,
            SetupTrigger::Launch,
            true,
            stop.clone(),
            async || panic!("the shell did not confirm the user manager"),
            |phase| {
                observed.lock().unwrap().push(phase.name());
                if phase.name() == "probe-shell" {
                    shell.notify_one();
                }
            },
        );
        tokio::pin!(work);
        tokio::select! {
            result=&mut work=>panic!("missing shell marker: {result:?}"),
            _=shell.notified()=>{},
        }
        if cancel {
            stop.cancel();
        } else {
            tokio::time::pause();
            tokio::time::advance(Duration::from_secs(3)).await;
            tokio::time::resume();
        }
        let result = tokio::time::timeout(Duration::from_secs(2), work)
            .await
            .expect("stalled probe");
        let mut expected = vec!["probe-start", "probe-spawned", "probe-shell"];
        match result {
            Err(PreparationError::Probe(ShellError::Cancelled)) if cancel => {}
            Err(PreparationError::Probe(ShellError::Timeout)) if !cancel => {
                expected.push("probe-timeout");
            }
            other => panic!("wrong probe result: {other:?}"),
        }
        expected.push("probe-reaped");
        assert_eq!(*observed.lock().unwrap(), expected);
    }
}
