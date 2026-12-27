//! The Linux tests replace PID 1 and systemctl with a fixed probe and only
//! install a local script in a temporary HOME. No running user unit is touched.
use super::*;
use crate::core::supervision::PreparationError;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

const PAYLOAD: &[u8] = br#"#!/bin/sh
set -eu
[ "$DEVBOX_INSTANCE" = test-start ]
if [ "$1" = bridge ]; then
 printf '%s\n' "$$" > "$HOME/bridge.pid"
 printf 'DEVBOX-BRIDGE/1\n'
 exec cat
fi
if IFS= read -r unexpected; then exit 92; fi
printf '%s\n' "$*" >> "$HOME/calls"
if [ -f "$HOME/fail-setup" ]; then
 printf '%s\n' '{"steps":[{"id":"env","ok":false,"message":"mock setup"}]}'
 exit 77
fi
if [ "$1" = doctor ] && [ -f "$HOME/fail-doctor" ]; then
 printf '%s\n' '{"checks":[{"id":"tmux","status":"fail","message":"mock doctor"}]}'
 exit 77
fi
printf '%s\n' '{}'
"#;

fn binary(path: &Path, bytes: Option<Vec<u8>>) -> BundledBinary {
    BundledBinary {
        path: path.to_owned(),
        sha: digest(PAYLOAD),
        size: PAYLOAD.len() as u64,
        bytes,
    }
}

fn command(home: &Path, trigger: SetupTrigger, probe: &str) -> Command {
    let script = startup_script().replace(SYSTEMD_SCRIPT, probe);
    assert!(!script.contains("systemctl"));
    assert!(!script.contains("/proc/"));
    let mut cmd = Command::new("sh");
    cmd.env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("DEVBOX_INSTANCE", "test-start")
        .args(["-c", &script, "sh", &setup_args(trigger).len().to_string()])
        .args(setup_args(trigger))
        .args(STARTUP_DOCTOR_ARGS);
    cmd
}

#[tokio::test]
async fn kept_script_requires_ack_then_execs_the_bridge_with_the_original_pipes() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let trigger = SetupTrigger::Launch;
    startup::run(
        command(home, trigger, ":"),
        trigger,
        true,
        CancellationToken::new(),
        async || Ok(binary(home, Some(PAYLOAD.to_vec()))),
        |_| {},
    )
    .await
    .unwrap();
    let pid = home.join("bridge.pid");
    assert!(!pid.exists());
    for ack in [
        "",
        "DEVBOX-START-BRIDGE/1",
        "DEVBOX-BRIDGE/1\n",
        "DEVBOX-START-BRIDGE/1\n",
    ] {
        let mut input = format!("{}\n{}\n{ack}", digest(PAYLOAD), PAYLOAD.len()).into_bytes();
        let valid = ack == "DEVBOX-START-BRIDGE/1\n";
        if valid {
            input.extend_from_slice(b"\x00\xff\x01frame");
        }
        let result = process::run(
            command(home, trigger, ":"),
            input,
            Duration::from_secs(3),
            CancellationToken::new(),
        )
        .await;
        assert_eq!(pid.exists(), valid, "bridge started only on a complete ACK");
        if valid {
            let out = result.unwrap();
            assert!(
                out.stdout
                    .ends_with(b"DEVBOX-STARTED/1\nDEVBOX-BRIDGE/1\n\x00\xff\x01frame")
            );
        }
    }
}

#[tokio::test]
async fn startup_installs_then_rechecks_the_same_binary_without_loading_it_again() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let source = home.join("bundle");
    std::fs::write(&source, PAYLOAD).unwrap();
    let mut expected = String::new();
    for (trigger, transfer) in [
        (SetupTrigger::Launch, StartPhase::InstallSent),
        (SetupTrigger::Launch, StartPhase::InstallKept),
        (SetupTrigger::DistroChoice, StartPhase::InstallKept),
        (SetupTrigger::Retry, StartPhase::InstallKept),
    ] {
        let phases = Mutex::new(Vec::new());
        let work = startup::run(
            command(
                home,
                trigger,
                "if IFS= read -r data; then exit 91; fi; printf 'manager ready\\n'",
            ),
            trigger,
            true,
            CancellationToken::new(),
            async || Ok(binary(&source, None)),
            |phase| phases.lock().unwrap().push(phase),
        );
        fn send<T: Send>(v: T) -> T {
            v
        }
        let ready = send(work).await.unwrap();
        assert_eq!(
            ready.is_some(),
            trigger == SetupTrigger::Launch && transfer == StartPhase::InstallKept
        );
        if let Some(bridge) = ready {
            let pid = home.join("bridge.pid");
            assert!(!pid.exists(), "must wait until the supervisor agrees");
            let mut owned = bridge.start(&CancellationToken::new()).await.unwrap();
            let child = &mut owned.child;
            crate::core::bridge::handshake(child.stdout.as_mut().unwrap())
                .await
                .unwrap();
            assert_eq!(
                std::fs::read_to_string(pid).unwrap().trim(),
                child.id().unwrap().to_string()
            );
            owned.reap().await;
        }
        if transfer == StartPhase::InstallSent {
            std::fs::remove_file(&source).unwrap();
        }
        expected.push_str(if trigger == SetupTrigger::Retry {
            "setup --json --restart\n"
        } else {
            "setup --json\n"
        });
        expected.push_str("doctor --json --launch-check\n");
        assert_eq!(
            std::fs::read_to_string(home.join("calls")).unwrap(),
            expected
        );
        assert_eq!(
            *phases.lock().unwrap(),
            [
                StartPhase::Systemd,
                StartPhase::UserManager,
                StartPhase::BundleRead,
                StartPhase::BundleHash,
                transfer,
                StartPhase::Setup,
                StartPhase::Doctor
            ]
        );
    }
}

#[tokio::test]
async fn cancelling_or_discarding_a_prepared_launch_reaps_it_without_executing_a_bridge() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let trigger = SetupTrigger::Launch;
    let launch = || {
        startup::run(
            command(home, trigger, "printf '%s' \"$$\" > \"$HOME/launch.pid\""),
            trigger,
            true,
            CancellationToken::new(),
            async || Ok(binary(home, Some(PAYLOAD.to_vec()))),
            |_| {},
        )
    };
    assert!(launch().await.unwrap().is_none());
    for discard in [true, false] {
        let ready = launch().await.unwrap().unwrap();
        let pid = std::fs::read_to_string(home.join("launch.pid")).unwrap();
        if cfg!(target_os = "linux") {
            assert!(Path::new(&format!("/proc/{pid}")).exists());
        }
        if discard {
            ready.discard().await;
        } else {
            let stop = CancellationToken::new();
            stop.cancel();
            assert!(matches!(
                ready.start(&stop).await,
                Err(ShellError::Cancelled)
            ));
        }
        if cfg!(target_os = "linux") {
            assert!(!Path::new(&format!("/proc/{pid}")).exists());
        }
        assert!(!home.join("bridge.pid").exists());
    }
}

#[tokio::test]
async fn failed_probe_or_bundle_never_approves_deployment() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let trigger = SetupTrigger::Launch;
    for probe in ["exit 67", "printf 'vsock failed' >&2; exit 1"] {
        let error = startup::run(
            command(home, trigger, probe),
            trigger,
            true,
            CancellationToken::new(),
            async || panic!("read before probe"),
            |_| {},
        )
        .await
        .unwrap_err();
        match error {
            PreparationError::Probe(ShellError::SystemdOff) => assert_eq!(probe, "exit 67"),
            PreparationError::Probe(ShellError::Exit { stderr, .. }) => {
                assert!(stderr.contains("vsock"))
            }
            _ => panic!("wrong error phase"),
        }
    }
    let result = startup::run(
        command(home, trigger, ":"),
        trigger,
        true,
        CancellationToken::new(),
        async || Err(std::io::Error::from(ErrorKind::NotFound).into()),
        |_| {},
    )
    .await;
    assert!(matches!(
        result,
        Err(PreparationError::Deployment(ShellError::Io(_)))
    ));
    assert!(!home.join(".local").exists());
    assert!(!home.join("calls").exists());
}

#[tokio::test]
async fn wrong_install_identity_prevents_setup_and_retry_still_checks_full_digest() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let launch = |trigger| {
        startup::run(
            command(home, trigger, ":"),
            trigger,
            true,
            CancellationToken::new(),
            async || Ok(binary(home, Some(PAYLOAD.to_vec()))),
            |_| {},
        )
    };
    launch(SetupTrigger::Launch).await.unwrap();
    let old = std::fs::read(home.join("calls")).unwrap();
    let dir = home
        .join(".local/share")
        .join(CHANNEL.config().storage_name)
        .join("bin");
    let mut altered = PAYLOAD.to_vec();
    *altered.last_mut().unwrap() = b' ';
    std::fs::write(dir.join("devbox"), altered).unwrap();
    assert!(matches!(
        launch(SetupTrigger::Retry).await,
        Err(PreparationError::Deployment(ShellError::Exit {
            code: Some(64),
            ..
        }))
    ));
    std::fs::write(dir.join(".owner"), "other").unwrap();
    assert!(matches!(
        launch(SetupTrigger::Launch).await,
        Err(PreparationError::Deployment(ShellError::Exit {
            code: Some(63),
            ..
        }))
    ));
    assert_eq!(std::fs::read(home.join("calls")).unwrap(), old);
}

#[tokio::test]
async fn startup_preserves_setup_and_doctor_diagnostics() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let trigger = SetupTrigger::Launch;
    for (step, message) in [
        ("setup", "로그인 환경 읽기 실패: mock setup"),
        ("doctor", "진단 실패 (tmux): mock doctor"),
    ] {
        let flag = home.join(format!("fail-{step}"));
        std::fs::write(&flag, "").unwrap();
        let result = startup::run(
            command(home, trigger, ":"),
            trigger,
            true,
            CancellationToken::new(),
            async || Ok(binary(home, Some(PAYLOAD.to_vec()))),
            |_| {},
        )
        .await;
        let Err(PreparationError::Deployment(error)) = result else {
            panic!("failed {step} must stop startup")
        };
        assert!(error.to_string().contains(message), "{error}");
        std::fs::remove_file(flag).unwrap();
    }
}

#[tokio::test]
async fn malformed_or_cancelled_handshakes_do_not_advance_the_install() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    for script in [
        r"printf 'DEVBOX-PROBE/1\n'; read -r h; read -r size; printf 'kept\nDEVBOX-INSTALLED/1\n---DEVBOX-PHASE-DOCTOR---\n{}\n'",
        r"printf 'DEVBOX-PROBE/1\n'; read -r h; read -r size; printf 'kept\nDEVBOX-INSTALLED/1\n\000DEVBOX-STARTED/1\n'",
        r"printf 'DEVBOX-PROBE/1\n'; read -r h; read -r size; printf 'kept\nDEVBOX-INSTALLED/1\n---DEVBOX-PHASE-DOCTOR---\nDEVBOX-BRIDGE/1\n'",
        r"printf 'DEVBOX-PROBE/1\n'; read -r h; read -r size; printf 'kept\nDEVBOX-INSTALLED/1\n---DEVBOX-PHASE-DOCTOR---\n\000DEVBOX-STARTED/1'",
        "printf 'DEVBOX-PROBE/1'",
        "printf 'unrecognized\\n'; cat > incoming",
        "printf 'DEVBOX-PROBE/1\\n'; read -r h; read -r size; printf 'unexpected\\n'; cat > incoming",
        "printf 'DEVBOX-PROBE/1\\n'; read -r h; read -r size; printf 'kept\\n'",
        "printf 'DEVBOX-PROBE/1\\n'; read -r h; read -r size; printf 'kept\\nDEVBOX-INSTALLED/1\\n'",
        "printf 'DEVBOX-PROBE/1\\n'; read -r h; read -r size; printf 'kept\\nDEVBOX-INSTALLED/1\\n---DEVBOX-PHASE-DOCTOR---'",
    ] {
        let mut cmd = Command::new("sh");
        cmd.current_dir(home).args(["-c", script]);
        let result = startup::run(
            cmd,
            SetupTrigger::Launch,
            true,
            CancellationToken::new(),
            async || Ok(binary(home, None)),
            |_| {},
        )
        .await;
        assert!(result.is_err());
        if let Ok(bytes) = std::fs::read(home.join("incoming")) {
            assert!(bytes.is_empty());
        }
    }
    let stop = CancellationToken::new();
    let mut cmd = Command::new("sh");
    cmd.args(["-c", "printf 'DEVBOX-PROBE/1\\n'; exec sleep 30"]);
    let result = tokio::time::timeout(
        Duration::from_secs(3),
        startup::run(
            cmd,
            SetupTrigger::Launch,
            true,
            stop.clone(),
            async || {
                stop.cancel();
                Ok(binary(home, None))
            },
            |_| {},
        ),
    )
    .await
    .unwrap();
    assert!(matches!(
        result,
        Err(PreparationError::Deployment(ShellError::Cancelled))
    ));
}

#[tokio::test]
async fn a_large_unexpected_response_cannot_deadlock_a_transfer() {
    let temp = tempfile::tempdir().unwrap();
    let mut cmd = Command::new("sh");
    cmd.current_dir(temp.path()).args(["-c",
        "printf 'DEVBOX-PROBE/1\\n'; read -r h; read -r n; printf 'send\\n'; exec head -c 1048577 /dev/zero"
    ]);
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        startup::run(
            cmd,
            SetupTrigger::Launch,
            true,
            CancellationToken::new(),
            async || {
                Ok(binary(
                    temp.path(),
                    Some(vec![0; process::OUTPUT_LIMIT * 2]),
                ))
            },
            |_| {},
        ),
    )
    .await
    .unwrap();
    assert!(matches!(
        result,
        Err(PreparationError::Deployment(
            ShellError::OutputLimit | ShellError::Io(_)
        ))
    ));
}

#[tokio::test]
async fn a_stalled_first_probe_returns_before_the_next_cold_start_window() {
    let mut cmd = Command::new("sh");
    cmd.args(["-c", "exec sleep 30"]);
    let work = startup::run(
        cmd,
        SetupTrigger::Launch,
        true,
        CancellationToken::new(),
        async || panic!("no install before the systemd confirmation"),
        |_| panic!("no completed phases"),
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
        let work = startup::run(
            cmd,
            trigger,
            first,
            cancel.clone(),
            async || panic!("no installation"),
            |_| panic!("no completed phases"),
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
    }
}

#[tokio::test]
async fn the_install_has_its_own_deadline_and_a_timeout_is_final() {
    let temp = tempfile::tempdir().unwrap();
    let mut cmd = Command::new("sh");
    cmd.current_dir(temp.path()).args([
        "-c",
        "printf 'DEVBOX-PROBE/1\\n'; read -r h; read -r n; exec sleep 30",
    ]);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let work = startup::run(
        cmd,
        SetupTrigger::Launch,
        true,
        CancellationToken::new(),
        async || Ok(binary(temp.path(), None)),
        |phase| {
            if phase == StartPhase::BundleHash {
                tx.send(()).unwrap();
            }
        },
    );
    tokio::pin!(work);
    tokio::select! {
        result=&mut work=>panic!("unexpected return {result:?}"),
        ready=rx.recv()=>ready.unwrap(),
    }
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(16)).await;
    tokio::select! {
        biased;
        result=&mut work=>panic!("probe deadline leaked into install: {result:?}"),
        _=std::future::ready(())=>{},
    }
    tokio::time::advance(Duration::from_secs(105)).await;
    tokio::time::resume();
    let result = tokio::time::timeout(Duration::from_secs(3), work)
        .await
        .unwrap();
    assert!(matches!(
        result,
        Err(PreparationError::Deployment(ShellError::Timeout))
    ));
}

#[tokio::test]
async fn handoff_guard_waits_after_the_probe_and_releases_after_doctor() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let trigger = SetupTrigger::Launch;
    let maintenance = tokio::sync::Mutex::new(());
    for cancel in [true, false, false] {
        let busy = maintenance.lock().await;
        let stop = CancellationToken::new();
        let (offered, waiting) = tokio::sync::oneshot::channel();
        let launch = async {
            let mut guard = None;
            let result = startup::run(
                command(home, trigger, ":"),
                trigger,
                true,
                stop.clone(),
                async || {
                    offered.send(()).unwrap();
                    guard = Some(maintenance.lock().await);
                    Ok(binary(home, Some(PAYLOAD.to_vec())))
                },
                |phase| {
                    if matches!(
                        phase,
                        StartPhase::BundleRead | StartPhase::Setup | StartPhase::Doctor
                    ) {
                        assert!(maintenance.try_lock().is_err());
                    }
                },
            )
            .await;
            drop(guard);
            result
        };
        fn send<T: Send>(work: T) -> T {
            work
        }
        let work = send(launch);
        tokio::pin!(work);
        tokio::select! {
            done=&mut work=>panic!("unexpected return {done:?}"),
            started=waiting=>started.unwrap(),
        }
        let first = !home.join("calls").exists();
        if first {
            assert!(!home.join(".local").exists());
        }
        if cancel {
            stop.cancel();
            assert!(matches!(
                work.await,
                Err(PreparationError::Deployment(ShellError::Cancelled))
            ));
            assert!(!home.join(".local").exists());
            continue;
        }
        drop(busy);
        let prepared = work.await.unwrap();
        assert_eq!(prepared.is_some(), !first);
        assert!(maintenance.try_lock().is_ok());
        if let Some(bridge) = prepared {
            bridge.discard().await;
        }
    }
}
