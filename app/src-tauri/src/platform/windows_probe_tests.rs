use super::*;
use std::fs;
fn assigned() -> ObservationAssigned {
    ObservationAssigned {
        schema: 1,
        run_id: "run".into(),
        launch_id: "launch".into(),
        attempt_id: "attempt".into(),
        nonce: "0123456789abcdef0123456789abcdef".into(),
        job_name: "Local\\Devbox.Observe.0123456789abcdef0123456789abcdef".into(),
        pid: 1234,
        creation_time: "134000000000000000".into(),
        sid: "S-1-5-21-1-2-3-1000".into(),
        session_id: 1,
    }
}
fn fake(root: &Path, body: &str) -> std::path::PathBuf {
    let file = root.join("owned-probe");
    devbox_test_support::write_executable(&file, &format!("#!/usr/bin/python3\n{body}\n"));
    file
}
#[tokio::test]
async fn windows_observation_uses_stdin_exact_identity_and_keeps_unknown_distinct_from_empty() {
    let temp = tempfile::tempdir().expect("fixture");
    for state in [
        ObservationState::Active { count: 2 },
        ObservationState::Empty,
        ObservationState::NotFound,
        ObservationState::Unavailable,
        ObservationState::IdentityMismatch,
    ] {
        let result = WindowsProbeResult::Observation {
            state: state.clone(),
        };
        let body = format!(
            "import sys,json\nr=json.load(sys.stdin)\na=r['assigned']\nassert a['creationTime']=='134000000000000000' and a['sessionId']==1\nassert a['nonce'] not in ' '.join(sys.argv)\nassert 'QueryInformationJobObject' in sys.argv[-1]\nprint({:?})",
            serde_json::to_string(&result).expect("result")
        );
        let path = fake(temp.path(), &body);
        assert_eq!(
            query(
                &path,
                WindowsProbe::Observation {
                    assigned: assigned()
                },
                CancellationToken::new()
            )
            .await,
            result
        );
    }
}
#[tokio::test]
async fn windows_observation_rejects_wrong_kind_malformed_overflow_and_failed_helpers() {
    let temp = tempfile::tempdir().expect("fixture");
    for body in [
        "print('{\"type\":\"paths\",\"state\":\"safe\"}')",
        "print('{\"type\":\"observation\",\"state\":{\"state\":\"active\",\"count\":0}}')",
        "print('not JSON')",
        "print(' '*5000)",
        "import sys\nprint('{\"type\":\"observation\",\"state\":{\"state\":\"empty\"}}')\nsys.exit(1)",
    ] {
        let path = fake(temp.path(), body);
        assert_eq!(
            query(
                &path,
                WindowsProbe::Observation {
                    assigned: assigned()
                },
                CancellationToken::new()
            )
            .await,
            WindowsProbeResult::Observation {
                state: ObservationState::Unavailable
            }
        );
    }
    assert_eq!(
        query(
            &temp.path().join("absent"),
            WindowsProbe::Observation {
                assigned: assigned()
            },
            CancellationToken::new()
        )
        .await,
        WindowsProbeResult::Observation {
            state: ObservationState::Unavailable
        }
    );
}
#[tokio::test(start_paused = true)]
async fn windows_observation_timeout_and_dropped_caller_reap_owned_probe_without_empty_result() {
    let temp = tempfile::tempdir().expect("fixture");
    let marker = temp.path().join("pid");
    let path = fake(
        temp.path(),
        &format!(
            "import os,time\nopen({:?},'w').write(str(os.getpid()))\ntime.sleep(60)",
            marker.to_str().expect("path")
        ),
    );
    // The helper is a real OS process. Wait for its PID before advancing the
    // probe clock, even when the interpreter takes longer than the deadline.
    let first = path.clone();
    let timeout = tokio::spawn(async move {
        query_with_timeout(
            &first,
            WindowsProbe::Observation {
                assigned: assigned(),
            },
            CancellationToken::new(),
            Duration::from_millis(150),
        )
        .await
    });
    let started = std::time::Instant::now();
    let pid = loop {
        if let Ok(pid) = fs::read_to_string(&marker)
            && pid.parse::<u32>().is_ok()
        {
            break pid;
        }
        assert!(started.elapsed() < Duration::from_secs(2), "probe startup");
        // Keep this task ready so the paused runtime cannot auto-advance.
        tokio::task::yield_now().await;
    };
    assert!(Path::new(&format!("/proc/{pid}")).exists());
    assert!(!timeout.is_finished());
    tokio::time::advance(Duration::from_millis(150)).await;
    tokio::time::resume();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), timeout)
            .await
            .expect("timeout reaps the helper before natural exit")
            .expect("probe"),
        WindowsProbeResult::Observation {
            state: ObservationState::Unavailable
        }
    );
    assert!(!Path::new(&format!("/proc/{pid}")).exists());
    fs::remove_file(&marker).expect("own marker");
    let task = tokio::spawn(async move {
        query_with_timeout(
            &path,
            WindowsProbe::Observation {
                assigned: assigned(),
            },
            CancellationToken::new(),
            Duration::from_secs(60),
        )
        .await
    });
    let pid = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Ok(pid) = fs::read_to_string(&marker)
                && pid.parse::<u32>().is_ok()
            {
                break pid;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("started");
    task.abort();
    let _ = task.await;
    tokio::time::timeout(Duration::from_secs(2), async {
        while Path::new(&format!("/proc/{pid}")).exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("reaped");
}
#[tokio::test]
async fn windows_path_batch_uses_one_helper_and_invalid_or_cancelled_queries_do_not_spawn() {
    let temp = tempfile::tempdir().expect("fixture");
    let marker = temp.path().join("calls");
    let path = fake(
        temp.path(),
        &format!(
            "import json,sys\nr=json.load(sys.stdin)\nassert len(r['paths'])==1024\nopen({:?},'a').write('one')\nprint('{{\"type\":\"paths\",\"state\":\"safe\"}}')",
            marker.to_str().expect("path")
        ),
    );
    let request = WindowsProbe::Paths {
        paths: (0..1024).map(|n| format!("C:\\owned\\{n}.rs")).collect(),
    };
    assert_eq!(
        query(&path, request.clone(), CancellationToken::new()).await,
        WindowsProbeResult::Paths {
            state: PathObservation::Safe
        }
    );
    assert_eq!(fs::read_to_string(&marker).expect("calls"), "one");
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert_eq!(
        query(&path, request, cancel).await,
        WindowsProbeResult::Paths {
            state: PathObservation::Unavailable
        }
    );
    assert_eq!(
        query(
            &path,
            WindowsProbe::Paths {
                paths: vec!["relative".into()]
            },
            CancellationToken::new()
        )
        .await,
        WindowsProbeResult::Paths {
            state: PathObservation::Unavailable
        }
    );
    assert_eq!(fs::read_to_string(marker).expect("calls"), "one");
}
#[tokio::test]
async fn windows_listener_probe_passes_receipt_and_ports_with_typed_bounded_results() {
    let temp = tempfile::tempdir().expect("fixture");
    let request = WindowsProbe::Listeners {
        assigned: assigned(),
        ports: vec![3000, 3001],
    };
    for state in [
        ListenerObservation::Owned,
        ListenerObservation::NotOwned,
        ListenerObservation::NotFound,
        ListenerObservation::IdentityMismatch,
    ] {
        let result = WindowsProbeResult::Listeners { state };
        let body = format!(
            "import sys,json\nr=json.load(sys.stdin)\nassert r['type']=='listeners' and r['ports']==[3000,3001]\nassert r['assigned']['pid']==1234\nassert 'GetExtendedTcpTable' in sys.argv[-1]\nprint({:?})",
            serde_json::to_string(&result).expect("result")
        );
        let path = fake(temp.path(), &body);
        assert_eq!(
            query(&path, request.clone(), CancellationToken::new()).await,
            result
        );
    }
    let unavailable = WindowsProbeResult::Listeners {
        state: ListenerObservation::Unavailable,
    };
    for body in [
        "print('{\"type\":\"observation\",\"state\":{\"state\":\"empty\"}}')",
        "print(' '*5000)",
        "import sys\nprint('{\"type\":\"listeners\",\"state\":\"owned\"}')\nsys.exit(1)",
    ] {
        let path = fake(temp.path(), body);
        assert_eq!(
            query(&path, request.clone(), CancellationToken::new()).await,
            unavailable
        );
    }
    let marker = temp.path().join("spawned");
    let path = fake(
        temp.path(),
        &format!("open({:?},'w').write('x')", marker.to_str().expect("path")),
    );
    for ports in [vec![], vec![0], vec![3000; MAX_WINDOWS_PROBE_PORTS + 1]] {
        let invalid = WindowsProbe::Listeners {
            assigned: assigned(),
            ports,
        };
        assert_eq!(
            query(&path, invalid, CancellationToken::new()).await,
            unavailable
        );
    }
    assert!(!marker.exists(), "invalid listener probes never spawn");
}
#[test]
fn the_probe_starts_powershell_without_a_console_window() {
    // Reconcile can ask the app's probe again and again while a Windows copy is held, so it
    // sets CREATE_NO_WINDOW as external.rs and wsl.rs do. The flag is Windows-only code: the
    // MSVC check compiles it, and this pins it.
    let source = include_str!("windows_probe.rs");
    let start = source
        .find("Command::new(executable)")
        .expect("the probe's spawn");
    let end = start + source[start..].find(".spawn()").expect("the probe's spawn");
    assert!(source[start..end].contains(".creation_flags(0x0800_0000)"));
}
