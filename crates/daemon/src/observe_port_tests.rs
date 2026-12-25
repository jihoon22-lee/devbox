//! The port list: host listeners beside the containers of the one shared Docker read.
use crate::state::Services;
use devbox_observe::{ContainerFreshness, ContainerReadState, PortListQuery};
use std::{path::Path, sync::Arc, time::Duration};

fn services(home: &Path, docker: Option<&str>) -> Arc<Services> {
    let path = home.join("fake-docker");
    if let Some(body) = docker {
        devbox_test_support::write_executable(
            &path,
            &format!("#!/bin/sh\ncd -- \"${{0%/*}}\" || exit 91\n{body}\n"),
        );
    }
    let mut services = crate::build_services_for_test(home);
    Arc::get_mut(&mut services)
        .expect("owned fixture")
        .containers = devbox_runtime::DockerContainers::new(path);
    services
}
fn now() -> PortListQuery {
    PortListQuery {
        containers: ContainerFreshness::Now,
    }
}
fn listener() -> (std::net::TcpListener, u16) {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("owned listener");
    let port = listener.local_addr().expect("listener address").port();
    (listener, port)
}

#[tokio::test]
async fn the_port_list_says_why_container_ports_are_missing() {
    use ContainerReadState::*;
    let (_listener, port) = listener();
    for (docker, state) in [
        (None, NotInstalled),
        (Some("echo down >&2; exit 1"), NotAnswering),
        (Some("exec /bin/sleep 60"), TooSlow),
        (Some("exit 0"), Read),
        (Some("echo nonsense"), Unreadable),
        (
            Some(
                r#"printf '{"ID":"abc","Names":"%0300d","Image":"i","State":"running","Status":"Up","Ports":"0.0.0.0:1-4096->1-4096/tcp"}\n' 0"#,
            ),
            Unreadable,
        ),
        // The rows are readable, their port text is not: only the port list says so.
        (
            Some(
                r#"printf '%s\n' '{"ID":"abc","Names":"web","Image":"i","State":"running","Status":"Up","Ports":"nonsense->80/tcp","Labels":""}'"#,
            ),
            Unreadable,
        ),
    ] {
        let home = tempfile::tempdir().expect("owned fixture");
        let listed = super::port_list(services(home.path(), docker), now())
            .await
            .expect("host ports without Docker");
        assert_eq!(listed.containers.state, state, "{docker:?}");
        assert!(!listed.projects_unavailable);
        assert!(listed.items.iter().all(|row| row.container_id.is_none()));
        assert!(
            listed
                .items
                .iter()
                .any(|row| row.port == port && row.pid == Some(std::process::id())),
            "{docker:?}"
        );
        let wire = serde_json::to_value(&listed.containers).expect("wire");
        assert_eq!(wire.get("readMs").is_some(), state == Read);
    }
}

#[tokio::test]
async fn only_containers_that_hold_their_ports_give_port_rows() {
    let home = tempfile::tempdir().expect("owned fixture");
    let states = [
        "running",
        "paused",
        "restarting",
        "exited",
        "created",
        "dead",
    ];
    let rows: String = states
        .iter()
        .map(|state| {
            format!(
                "{{\"ID\":\"{state}\",\"Names\":\"c-{state}\",\"Image\":\"i\",\"State\":\"{state}\",\"Status\":\"-\",\"Ports\":\"0.0.0.0:61000->80/tcp\",\"Labels\":\"\"}}\n"
            )
        })
        .collect();
    std::fs::write(home.path().join("rows"), rows).expect("fixture rows");
    let listed = super::port_list(services(home.path(), Some("exec /bin/cat rows")), now())
        .await
        .expect("port list");
    // Sorted by container ID on the same endpoint.
    let found: Vec<_> = listed
        .items
        .iter()
        .filter_map(|row| Some((row.container_id.as_deref()?, row.label.as_deref()?)))
        .collect();
    assert_eq!(
        found,
        [
            ("paused", "c-paused"),
            ("restarting", "c-restarting"),
            ("running", "c-running")
        ]
    );
}

#[tokio::test]
async fn a_slow_docker_does_not_hold_up_processes() {
    let home = tempfile::tempdir().expect("owned fixture");
    let services = services(home.path(), Some("printf . >> calls; exec /bin/sleep 60"));
    // As many port lists as there are host query slots.
    let held: Vec<_> = (0..2)
        .map(|_| tokio::spawn(super::port_list(services.clone(), now())))
        .collect();
    tokio::time::timeout(Duration::from_secs(2), async {
        while !home.path().join("calls").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("Docker is being read");
    tokio::time::sleep(Duration::from_millis(300)).await;
    tokio::time::timeout(Duration::from_secs(1), async {
        for _ in 0..2 {
            super::processes(services.clone(), Default::default())
                .await
                .expect("processes");
        }
    })
    .await
    .expect("the process list does not wait for Docker");
    assert!(held.iter().all(|task| !task.is_finished()));
    for task in held {
        task.abort();
    }
}

#[tokio::test]
async fn the_port_list_answers_without_the_projects() {
    let home = tempfile::tempdir().expect("owned fixture");
    let services = services(home.path(), Some("exit 0"));
    services
        .db
        .write(|tx| tx.execute("ALTER TABLE projects_projects RENAME TO gone", []))
        .await
        .expect("owned fixture");
    let listed = super::port_list(services, Default::default())
        .await
        .expect("the port list survives the failed read");
    assert!(listed.projects_unavailable);
    assert_eq!(listed.containers.state, ContainerReadState::Read);
}

#[tokio::test]
async fn a_cancelled_port_list_ends_the_docker_read_nobody_else_waits_for() {
    // The status bar's kind and the port list's.
    for params in [r#"{"containers":"recent"}"#, r#"{"containers":"now"}"#] {
        let home = tempfile::tempdir().expect("owned fixture");
        let services = services(home.path(), Some("echo $$ > pid; exec /bin/sleep 60"));
        let router = crate::routes::router(services);
        let cancel = tokio_util::sync::CancellationToken::new();
        let call = tokio::spawn(router.dispatch(
            "observe.port_list",
            devbox_protocol::Ctx {
                channel: 1,
                cancel: cancel.clone(),
                streams: None,
            },
            serde_json::value::RawValue::from_string(params.into()).expect("params"),
        ));
        let pid = until_some(Duration::from_secs(2), || {
            std::fs::read_to_string(home.path().join("pid"))
                .ok()
                .filter(|pid| pid.ends_with('\n'))
        })
        .await;
        cancel.cancel();
        call.await.expect("task").expect_err("cancelled");
        // Well under the 3 seconds of the read's own limit.
        until_some(Duration::from_secs(1), || {
            (!Path::new("/proc").join(pid.trim()).exists()).then_some(())
        })
        .await;
    }
}
async fn until_some<T>(limit: Duration, ready: impl Fn() -> Option<T>) -> T {
    tokio::time::timeout(limit, async {
        loop {
            if let Some(value) = ready() {
                return value;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("within the limit")
}
