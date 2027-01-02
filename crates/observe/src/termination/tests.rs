use super::*;
use crate::processes_tests::stat;
use std::{fs, os::unix::fs::symlink, sync::Arc};

const HEADER: &str =
    "sl local_address rem_address st tx_queue rx_queue tr tm->when retrnsmt uid timeout inode\n";
fn listener(port: u16, inode: u64) -> String {
    format!(
        "0: 0100007F:{port:04X} 00000000:0000 0A 00000000:00000000 00:00000000 00000000 1000 0 {inode}\n"
    )
}
fn fixture() -> (tempfile::TempDir, ProcFs, TerminationQuery) {
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path();
    let proc = ProcFs::fixture(root.to_owned(), Arc::new(|| 123), 100, 4096);
    fs::create_dir_all(root.join("net")).expect("net");
    fs::create_dir_all(root.join("self/ns")).expect("self");
    fs::create_dir_all(root.join("17/fd")).expect("fd");
    fs::create_dir_all(root.join("17/ns")).expect("ns");
    symlink("net:[11]", root.join("self/ns/net")).expect("self ns");
    symlink("net:[11]", root.join("17/ns/net")).expect("pid ns");
    fs::write(root.join("stat"), "btime 1000\n").expect("boot");
    fs::write(root.join("17/stat"), stat(17, 300, 400)).expect("stat");
    symlink("socket:[40]", root.join("17/fd/5")).expect("socket");
    fs::write(
        root.join("net/tcp"),
        format!("{HEADER}{}{}", listener(8000, 40), listener(8001, 41)),
    )
    .expect("tcp");
    fs::write(root.join("net/tcp6"), HEADER).expect("tcp6");
    let expected = TerminationQuery {
        pid: 17,
        start_time_ms: 1_004_000,
        ports: Some(vec![8000]),
        bindings: Some(vec![PortBinding {
            port: 8000,
            inode: "40".into(),
        }]),
    };
    (dir, proc, expected)
}

#[test]
fn receipt_lists_only_the_owned_ports_and_separates_request_from_release() {
    let (d, proc, query) = fixture();
    assert_eq!(owned_ports(&proc, 17), Some(vec![8000]));
    let before = inspect(&proc, &query).expect("live");
    assert_eq!(before.process, ProcessResolution::Alive);
    assert_eq!(before.ports.expect("ports")[0].state, PortState::Listening);
    fs::write(d.path().join("net/tcp"), HEADER).expect("released");
    let after = inspect(&proc, &query).expect("separate");
    assert_eq!(after.process, ProcessResolution::Alive);
    assert_eq!(after.ports.expect("ports")[0].state, PortState::Released);
    fs::remove_dir_all(d.path().join("17")).expect("no process");
    assert_eq!(
        inspect(&proc, &query).expect("gone").process,
        ProcessResolution::Exited
    );
}

#[test]
fn a_recycled_pid_or_a_new_listener_is_never_reported_as_the_original() {
    let (d, proc, query) = fixture();
    fs::write(d.path().join("17/stat"), stat(17, 1, 401)).expect("replacement");
    fs::remove_file(d.path().join("17/fd/5")).expect("old socket");
    symlink("socket:[42]", d.path().join("17/fd/5")).expect("rebound");
    fs::write(
        d.path().join("net/tcp"),
        format!("{HEADER}{}", listener(8000, 42)),
    )
    .expect("rebind");
    let result = inspect(&proc, &query).expect("replaced");
    assert_eq!(result.process, ProcessResolution::Replaced);
    assert_eq!(
        result.ports.expect("ports")[0],
        PortResolution {
            port: 8000,
            state: PortState::Reused,
            pid: Some(17)
        }
    );
    fs::rename(d.path().join("17"), d.path().join("19")).expect("another");
    fs::write(d.path().join("19/stat"), stat(19, 1, 410)).expect("new owner");
    let result = inspect(&proc, &query).expect("different");
    assert_eq!(result.process, ProcessResolution::Exited);
    assert_eq!(
        result.ports.expect("ports")[0],
        PortResolution {
            port: 8000,
            state: PortState::Reused,
            pid: Some(19)
        }
    );
    fs::remove_file(d.path().join("19/fd/5")).expect("owner unknown");
    assert_eq!(
        inspect(&proc, &query)
            .expect("unknown")
            .ports
            .expect("ports")[0]
            .state,
        PortState::Unknown
    );
}

#[test]
fn a_missing_table_bad_listener_or_unreadable_stat_cannot_confirm_release() {
    let (d, proc, mut query) = fixture();
    fs::write(d.path().join("17/stat"), "partial").expect("broken");
    assert_eq!(
        inspect(&proc, &query).expect("unreadable").process,
        ProcessResolution::Unknown
    );
    fs::write(
        d.path().join("net/tcp"),
        format!("{HEADER}0: not-an-address 00000000:0000 0A\n"),
    )
    .expect("partial");
    assert_eq!(owned_ports(&proc, 17), None);
    assert_eq!(
        inspect(&proc, &query)
            .expect("broken")
            .ports
            .expect("ports")[0]
            .state,
        PortState::Unknown
    );
    fs::write(d.path().join("net/tcp"), HEADER).expect("empty");
    fs::remove_file(d.path().join("net/tcp6")).expect("not observed");
    assert_eq!(
        inspect(&proc, &query)
            .expect("missing")
            .ports
            .expect("ports")[0]
            .state,
        PortState::Unknown
    );
    query.ports = None;
    query.bindings = None;
    assert_eq!(inspect(&proc, &query).expect("no baseline").ports, None);
    fs::remove_file(d.path().join("stat")).expect("no boot");
    assert_eq!(
        inspect(&proc, &query).expect("missing").process,
        ProcessResolution::Unknown
    );
}

#[test]
fn a_zombie_is_finished_but_other_namespaces_and_incomplete_file_lists_are_unknown() {
    let (d, proc, query) = fixture();
    fs::write(
        d.path().join("17/stat"),
        stat(17, 300, 400).replace(" S ", " Z "),
    )
    .expect("zombie");
    assert_eq!(
        inspect(&proc, &query).expect("zombie").process,
        ProcessResolution::Exited
    );
    fs::remove_file(d.path().join("17/ns/net")).expect("namespace");
    symlink("net:[other]", d.path().join("17/ns/net")).expect("other namespace");
    assert_eq!(owned_ports(&proc, 17), None);
    fs::remove_file(d.path().join("17/ns/net")).expect("namespace");
    symlink("net:[11]", d.path().join("17/ns/net")).expect("same namespace");
    fs::write(d.path().join("17/fd/3"), "bad").expect("unreadable fd");
    assert_eq!(owned_ports(&proc, 17), None);
}

#[test]
fn status_rejects_ambiguous_identity_or_an_unbounded_port_request() {
    let (_d, proc, base) = fixture();
    for ports in [vec![8000, 8000], vec![0], (1..=129).collect()] {
        assert!(
            inspect(
                &proc,
                &TerminationQuery {
                    ports: Some(ports),
                    ..base.clone()
                }
            )
            .is_err()
        );
    }
    assert!(
        inspect(
            &proc,
            &TerminationQuery {
                pid: 0,
                ..base.clone()
            }
        )
        .is_err()
    );
    assert!(
        inspect(
            &proc,
            &TerminationQuery {
                start_time_ms: 0,
                ..base
            }
        )
        .is_err()
    );
}

#[test]
fn a_shared_socket_is_not_a_rebind_and_the_target_owner_wins() {
    let (d, proc, query) = fixture();
    fs::create_dir_all(d.path().join("9/fd")).expect("sibling");
    fs::write(d.path().join("9/stat"), stat(9, 10, 320)).expect("sibling stat");
    symlink("socket:[40]", d.path().join("9/fd/4")).expect("same socket");
    let previous = before_signal(
        &proc,
        17,
        Some(&crate::ExpectedListener {
            addr: "127.0.0.1".into(),
            port: 8000,
        }),
    )
    .expect("identity");
    assert_eq!(previous.ports, query.ports);
    assert_eq!(previous.bindings, query.bindings);
    let checked = inspect(&proc, &query).expect("both").ports.expect("ports");
    assert_eq!(checked[0].pid, Some(17));
    assert_eq!(checked[0].state, PortState::Listening);
    fs::remove_dir_all(d.path().join("17")).expect("parent gone");
    let inherited = inspect(&proc, &query)
        .expect("same socket")
        .ports
        .expect("ports");
    assert_eq!(inherited[0].state, PortState::Listening);
    assert_eq!(inherited[0].pid, Some(9));
}

#[test]
fn choosing_a_port_also_requires_the_same_listener_immediately_before_the_signal() {
    let (d, proc, _) = fixture();
    let expected = crate::ExpectedListener {
        addr: "127.0.0.1".into(),
        port: 8000,
    };
    assert!(before_signal(&proc, 17, Some(&expected)).is_ok());
    for wrong in [
        crate::ExpectedListener {
            addr: "0.0.0.0".into(),
            port: 8000,
        },
        crate::ExpectedListener {
            addr: "127.0.0.1".into(),
            port: 8001,
        },
    ] {
        assert!(matches!(
            before_signal(&proc, 17, Some(&wrong)),
            Err(devbox_protocol::Fail::Domain(ObserveError::StateChanged))
        ));
    }
    fs::remove_file(d.path().join("17/fd/5")).expect("no longer the listener");
    assert!(matches!(
        before_signal(&proc, 17, Some(&expected)),
        Err(devbox_protocol::Fail::Domain(ObserveError::StateChanged))
    ));
    fs::remove_dir_all(d.path().join("17/fd")).expect("lost access");
    assert!(before_signal(&proc, 17, Some(&expected)).is_err());
    assert!(
        before_signal(&proc, 17, None)
            .expect("explicit pid")
            .ports
            .is_none()
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn the_owned_child_listener_releases_its_port_after_a_single_confirmed_signal() {
    use crate::{ExpectedListener, KillProcess, KillSignal, ProcessExpectation};
    use std::{
        os::fd::OwnedFd,
        process::{Command, Stdio},
    };
    struct Child(std::process::Child);
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    // Only this child owns the test listener after spawn. Don't send traffic.
    let socket = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("owned localhost socket");
    let port = socket.local_addr().expect("listener address").port();
    let mut child = Child(
        Command::new("sleep")
            .arg("30")
            .stdin(Stdio::from(OwnedFd::from(socket)))
            .spawn()
            .expect("owned test child"),
    );
    let pid = child.0.id();
    let start_time_ms = crate::processes::identity(pid)
        .expect("identity")
        .start_time_ms;
    let request = |addr: &str| KillProcess {
        pid,
        signal: KillSignal::Term,
        expect: ProcessExpectation {
            start_time_ms,
            listener: Some(ExpectedListener {
                addr: addr.into(),
                port,
            }),
        },
    };
    let service = ObserveService::default();
    let wrong = service.kill(request("0.0.0.0")).await;
    assert!(matches!(
        wrong,
        Err(devbox_protocol::Fail::Domain(ObserveError::StateChanged))
    ));
    assert!(child.0.try_wait().expect("still alive").is_none());
    let receipt = service.kill(request("127.0.0.1")).await.expect("signal");
    assert_eq!(receipt.ports, Some(vec![port]));
    assert!(!child.0.wait().expect("exited").success());
    let status = service
        .termination_status(TerminationQuery {
            pid,
            start_time_ms,
            ports: receipt.ports,
            bindings: receipt.bindings,
        })
        .await
        .expect("status");
    assert_eq!(status.process, ProcessResolution::Exited);
    assert_eq!(status.ports.expect("ports")[0].state, PortState::Released);
}

#[test]
fn callers_which_only_know_the_process_start_keep_their_existing_contract() {
    let request = serde_json::from_str::<crate::KillProcess>(
        r#"{"pid":17,"signal":"term","expect":{"startTimeMs":500}}"#,
    )
    .expect("legacy");
    assert!(request.expect.listener.is_none());
    assert!(serde_json::from_str::<crate::KillProcess>(r#"{"pid":17,"signal":"term","expect":{"startTimeMs":500,"listener":{"addr":"127.0.0.1","port":8000,"skip":true}}}"#).is_err());
}

#[test]
fn an_exit_observed_after_scanning_fds_cannot_leave_a_stale_owner_pid() {
    let mut ports = vec![
        PortResolution {
            port: 80,
            state: PortState::Listening,
            pid: Some(17),
        },
        PortResolution {
            port: 81,
            state: PortState::Reused,
            pid: Some(25),
        },
    ];
    reconcile_owner(17, ProcessResolution::Exited, &mut ports);
    assert_eq!(ports[0].pid, None);
    assert_eq!(ports[0].state, PortState::Listening);
    assert_eq!(ports[1].pid, Some(25));
}
