use super::*;
use devbox_projects::{ProjectsScan, ScanResult};
use devbox_protocol::message::{ClientKind, control_frame};
use devbox_protocol::system::{Ping, Pong};
use std::time::Duration;

type Wire = Framed<UnixStream, FrameCodec>;
fn hello() -> ClientMessage {
    ClientMessage::Hello {
        supports_lookup: true,
        version: crate::VERSION.into(),
        protocol: PROTOCOL_VERSION,
        client: ClientKind::Test,
        instance: "test-r".into(),
    }
}
fn hello_as(client: ClientKind, version: &str) -> ClientMessage {
    ClientMessage::Hello {
        supports_lookup: true,
        version: version.into(),
        protocol: PROTOCOL_VERSION,
        client,
        instance: "test-r".into(),
    }
}
fn request(id: u32, method: &str) -> ClientMessage {
    ClientMessage::Request {
        id,
        method: method.into(),
        params: RawValue::from_string("{}".into()).expect("encode fixture JSON"),
        client_request_id: None,
    }
}
async fn bounded<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(5), future)
        .await
        .expect("test deadline")
}
async fn receive(wire: &mut Wire) -> ServerMessage {
    parse_json(
        &bounded(wire.next())
            .await
            .expect("receive fixture frame")
            .expect("receive fixture frame"),
    )
    .expect("receive fixture frame")
}
fn daemon(temp: &tempfile::TempDir, started: Arc<tokio::sync::Notify>) -> Arc<Daemon> {
    let services = super::super::build_services_for_test(temp.path());
    let router = Router::new(services.clone())
        .register::<Ping, _, _>(|s, _, _| async move {
            Ok(Pong {
                daemon_id: s.daemon_id.clone(),
                version: s.version.into(),
                uptime_ms: 0,
            })
        })
        .register::<devbox_agents::AgentsListMethod, _, _>(|s, _, p| async move {
            s.agents.list(p).await
        })
        .register::<devbox_agents::AgentsTimeline, _, _>(|s, _, p| async move {
            s.agents.timeline(p).await
        })
        .register::<ProjectsScan, _, _>(move |_, _, _| {
            let started = started.clone();
            async move {
                started.notify_one();
                std::future::pending::<
                    Result<ScanResult, devbox_protocol::Fail<devbox_projects::ProjectsError>>,
                >()
                .await
            }
        });
    Arc::new(Daemon {
        router,
        services,
        topics: routes::declared().topics.into_iter().collect(),
        dedupe: Dedupe::default(),
    })
}

#[tokio::test]
async fn close_reopen_cancels_old_requests_and_subscriptions_without_old_replies() {
    let temp = tempfile::tempdir().expect("create fixture directory");
    let started = Arc::new(tokio::sync::Notify::new());
    let d = daemon(&temp, started.clone());
    let (client, server) = UnixStream::pair().expect("create fixture socket pair");
    let serving = tokio::spawn(connection(server, d.clone(), CancellationToken::new()));
    let mut wire = Wire::new(client, FrameCodec::default());
    wire.send(json_frame(7, &hello()))
        .await
        .expect("send fixture message");
    assert!(matches!(
        receive(&mut wire).await,
        ServerMessage::Welcome { .. }
    ));
    wire.send(json_frame(
        7,
        &ClientMessage::Subscribe {
            id: 2,
            topic: "projects.changed".into(),
            params: None,
        },
    ))
    .await
    .expect("send fixture message");
    assert!(matches!(
        receive(&mut wire).await,
        ServerMessage::Subscribed { .. }
    ));
    assert_eq!(d.services.hub.subscriber_count("projects.changed"), 1);
    wire.send(json_frame(7, &request(1, "projects.scan")))
        .await
        .expect("send fixture message");
    bounded(started.notified()).await;
    wire.send(control_frame(7, &Control::ChannelClose))
        .await
        .expect("send fixture message");
    wire.send(control_frame(7, &Control::ChannelOpen))
        .await
        .expect("send fixture message");
    wire.send(json_frame(7, &hello()))
        .await
        .expect("send fixture message");
    // The cancelled old request must not deliver its id=1 reply into this epoch.
    assert!(matches!(
        receive(&mut wire).await,
        ServerMessage::Welcome { .. }
    ));
    wire.send(json_frame(7, &request(1, "system.ping")))
        .await
        .expect("send fixture message");
    assert!(matches!(
        receive(&mut wire).await,
        ServerMessage::Response {
            id: 1,
            result: Some(_),
            error: None,
            ..
        }
    ));
    bounded(async {
        while d.services.hub.subscriber_count("projects.changed") != 0 {
            tokio::task::yield_now().await;
        }
    })
    .await;
    drop(wire);
    bounded(serving)
        .await
        .expect("join fixture connection")
        .expect("serve fixture connection");
    d.dedupe.tracker.close();
    bounded(d.dedupe.tracker.wait()).await;
}

#[tokio::test]
async fn inflight_request_id_collision_closes_connection_and_cleans_state() {
    let temp = tempfile::tempdir().expect("create fixture directory");
    let started = Arc::new(tokio::sync::Notify::new());
    let d = daemon(&temp, started.clone());
    let (client, server) = UnixStream::pair().expect("create fixture socket pair");
    let serving = tokio::spawn(connection(server, d.clone(), CancellationToken::new()));
    let mut wire = Wire::new(client, FrameCodec::default());
    wire.send(json_frame(0, &hello()))
        .await
        .expect("send fixture message");
    receive(&mut wire).await;
    wire.send(json_frame(0, &request(4, "projects.scan")))
        .await
        .expect("send fixture message");
    bounded(started.notified()).await;
    wire.send(json_frame(0, &request(4, "system.ping")))
        .await
        .expect("send fixture message");
    assert!(bounded(wire.next()).await.is_none());
    assert!(
        bounded(serving)
            .await
            .expect("join rejected fixture connection")
            .is_err()
    );
    d.dedupe.tracker.close();
    bounded(d.dedupe.tracker.wait()).await;
}

#[tokio::test]
async fn problems_subscription_ack_uses_memory_rev_even_when_db_rev_is_larger() {
    use devbox_observe::{Problem, ProblemRun, ProblemSeverity};
    let temp = tempfile::tempdir().expect("fixture result");
    let d = daemon(&temp, Arc::new(tokio::sync::Notify::new()));
    for _ in 0..8 {
        d.services
            .db
            .write(|_| Ok(()))
            .await
            .expect("fixture result");
    }
    let (client, server) = UnixStream::pair().expect("fixture result");
    let serving = tokio::spawn(connection(server, d.clone(), CancellationToken::new()));
    let mut wire = Wire::new(client, FrameCodec::default());
    wire.send(json_frame(0, &hello()))
        .await
        .expect("fixture result");
    receive(&mut wire).await;
    wire.send(json_frame(
        0,
        &ClientMessage::Subscribe {
            id: 1,
            topic: "observe.problems.changed".into(),
            params: None,
        },
    ))
    .await
    .expect("fixture result");
    assert!(matches!(receive(&mut wire).await,ServerMessage::Subscribed{rev,..} if rev=="0"));
    d.services
        .observe
        .apply_problem_batch(
            ProblemRun {
                run_id: "one".into(),
                project_id: "p".into(),
                root: temp.path().into(),
                source_cwd: Some(temp.path().into()),
                windows_directory: None,
                path: temp.path().join("one.log"),
                attempt_id: Some("a".into()),
                started_ms: 1,
            },
            vec![Problem {
                file: "x.ts".into(),
                line: 1,
                col: None,
                severity: ProblemSeverity::Error,
                message: "example".into(),
                source: String::new(),
            }],
            false,
            &d.services.hub,
        )
        .expect("fixture result");
    assert!(matches!(receive(&mut wire).await,ServerMessage::Event{rev,..} if rev=="1"));
    assert!(d.services.db.rev() > d.services.observe.problem_rev());
    drop(wire);
    bounded(serving)
        .await
        .expect("fixture result")
        .expect("fixture result");
    d.dedupe.tracker.close();
    bounded(d.dedupe.tracker.wait()).await;
}

#[tokio::test]
async fn windows_native_long_poll_does_not_block_renderer_ping_and_routes_are_private() {
    let temp = tempfile::tempdir().expect("fixture result");
    let d = daemon(&temp, Arc::new(tokio::sync::Notify::new()));
    let (client, server) = UnixStream::pair().expect("fixture result");
    let serving = tokio::spawn(connection(server, d, CancellationToken::new()));
    let mut wire = Wire::new(client, FrameCodec::default());
    let mut native = hello();
    if let ClientMessage::Hello { client, .. } = &mut native {
        *client = ClientKind::App;
    }
    wire.send(json_frame(0, &native))
        .await
        .expect("fixture result");
    receive(&mut wire).await;
    wire.send(json_frame(0, &request(100, "windows.next")))
        .await
        .expect("fixture result");
    wire.send(json_frame(7, &native))
        .await
        .expect("fixture result");
    assert!(matches!(
        receive(&mut wire).await,
        ServerMessage::Welcome { .. }
    ));
    for (id, method) in [
        (1, "system.ping"),
        (2, "windows.next"),
        (3, "windows.prepare"),
        (4, "windows.run"),
        (5, "windows.output"),
        (6, "windows.probe_next"),
        (7, "windows.probe_output"),
    ] {
        wire.send(json_frame(7, &request(id, method)))
            .await
            .expect("fixture result");
        let response = receive(&mut wire).await;
        assert!(
            matches!(response, ServerMessage::Response { error: None, .. }) == (id == 1),
            "{method}"
        );
    }
    drop(wire);
    bounded(serving)
        .await
        .expect("fixture result")
        .expect("fixture result");
}

#[tokio::test]
async fn cli_and_mcp_hello_accept_another_version_with_the_same_protocol() {
    for client in [ClientKind::Cli, ClientKind::Mcp] {
        assert!(hello_accepts(
            client,
            "1.0.0-rc.1",
            PROTOCOL_VERSION,
            "1.0.0-rc.2"
        ));
        assert!(hello_accepts(
            client,
            "1.0.0-rc.2",
            PROTOCOL_VERSION,
            "1.0.0-rc.2"
        ));
    }
    let temp = tempfile::tempdir().expect("fixture result");
    let d = daemon(&temp, Arc::new(tokio::sync::Notify::new()));
    let older = format!("{}-older", crate::VERSION);
    for client in [ClientKind::Cli, ClientKind::Mcp] {
        let (peer, server) = UnixStream::pair().expect("fixture result");
        let serving = tokio::spawn(connection(server, d.clone(), CancellationToken::new()));
        let mut wire = Wire::new(peer, FrameCodec::default());
        wire.send(json_frame(0, &hello_as(client, &older)))
            .await
            .expect("fixture result");
        // An older client accepts only a Welcome that repeats its own version.
        assert!(matches!(
            receive(&mut wire).await,
            ServerMessage::Welcome { version, protocol, .. }
                if version == older && protocol == PROTOCOL_VERSION
        ));
        wire.send(json_frame(0, &request(1, "system.ping")))
            .await
            .expect("fixture result");
        assert!(matches!(
            receive(&mut wire).await,
            ServerMessage::Response {
                id: 1,
                result: Some(_),
                error: None,
                ..
            }
        ));
        drop(wire);
        bounded(serving)
            .await
            .expect("fixture result")
            .expect("fixture result");
    }
    d.dedupe.tracker.close();
    bounded(d.dedupe.tracker.wait()).await;
}

/// The fields of a v1.0.5 task that a task of this version can leave empty or extend.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct TaskOf105 {
    id: String,
    #[allow(dead_code)]
    project_id: String,
    #[allow(dead_code)]
    base_branch: String,
    #[allow(dead_code)]
    closed_how: Option<ClosedHowOf105>,
}
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
enum ClosedHowOf105 {
    Merged,
    PullRequest,
    Discarded,
    Archived,
}
#[derive(Debug, serde::Deserialize)]
struct ListOf105 {
    items: Vec<TaskOf105>,
}

async fn listed_as(d: &Arc<Daemon>, version: &str) -> Box<RawValue> {
    let (peer, server) = UnixStream::pair().expect("fixture result");
    let serving = tokio::spawn(connection(server, d.clone(), CancellationToken::new()));
    let mut wire = Wire::new(peer, FrameCodec::default());
    wire.send(json_frame(0, &hello_as(ClientKind::Mcp, version)))
        .await
        .expect("fixture result");
    receive(&mut wire).await;
    wire.send(json_frame(0, &request(1, "agents.list")))
        .await
        .expect("fixture result");
    let ServerMessage::Response {
        result: Some(result),
        ..
    } = receive(&mut wire).await
    else {
        panic!("agents.list answers");
    };
    drop(wire);
    bounded(serving)
        .await
        .expect("fixture result")
        .expect("fixture result");
    result
}

#[tokio::test]
async fn an_older_mcp_still_reads_the_task_list() {
    let temp = tempfile::tempdir().expect("fixture result");
    let d = daemon(&temp, Arc::new(tokio::sync::Notify::new()));
    let task = |id: &str, project: Option<&str>, base: Option<&str>| {
        serde_json::from_value::<devbox_agents::AgentTask>(serde_json::json!({
            "id":id,"projectId":project,"title":id,"profile":"claude","baseBranch":base,
            "branch":null,"worktreePath":null,"location":if project.is_some() {"project"} else {"managed"},
            "workdir":"/owned","sessionId":null,"terminalId":null,"state":"idle","reason":null,
            "attention":null,"port":20000,"prompt":"","followUps":[],"tokens":null,"prUrl":null,
            "closedHow":null,"createdMs":0,"updatedMs":0,"closedMs":null
        }))
        .expect("fixture task")
    };
    let rows = [
        task("ordinary", Some("p"), Some("main")),
        task("unlinked", None, None),
    ];
    d.services
        .db
        .write(move |tx| {
            rows.iter()
                .try_for_each(|row| devbox_agents::store::put(tx, row))
        })
        .await
        .expect("fixture tasks");
    let ids = |list: Box<RawValue>| {
        let list: ListOf105 = serde_json::from_str(list.get()).expect("the old shape reads it all");
        list.items.into_iter().map(|t| t.id).collect::<Vec<_>>()
    };
    assert_eq!(ids(listed_as(&d, "1.0.0").await), ["ordinary"]);
    let current = listed_as(&d, crate::VERSION).await;
    let current: serde_json::Value = serde_json::from_str(current.get()).expect("answer");
    let all: Vec<_> = current["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|t| t["id"].as_str().expect("id"))
        .collect();
    assert_eq!(all, ["ordinary", "unlinked"]);
    d.dedupe.tracker.close();
    bounded(d.dedupe.tracker.wait()).await;
}

#[tokio::test]
async fn app_hello_rejects_another_version() {
    for client in [ClientKind::App, ClientKind::Dev, ClientKind::Test] {
        assert!(
            !hello_accepts(client, "1.0.0-rc.1", PROTOCOL_VERSION, "1.0.0-rc.2"),
            "{client:?}"
        );
        assert!(
            hello_accepts(client, "1.0.0-rc.2", PROTOCOL_VERSION, "1.0.0-rc.2"),
            "{client:?}"
        );
    }
    // The app redeploys from the daemon's own version, so a rejection never echoes.
    let temp = tempfile::tempdir().expect("fixture result");
    let d = daemon(&temp, Arc::new(tokio::sync::Notify::new()));
    let (peer, server) = UnixStream::pair().expect("fixture result");
    let serving = tokio::spawn(connection(server, d, CancellationToken::new()));
    let mut wire = Wire::new(peer, FrameCodec::default());
    let older = format!("{}-older", crate::VERSION);
    wire.send(json_frame(0, &hello_as(ClientKind::App, &older)))
        .await
        .expect("fixture result");
    assert!(matches!(
        receive(&mut wire).await,
        ServerMessage::Welcome { version, .. } if version == crate::VERSION
    ));
    assert!(bounded(wire.next()).await.is_none());
    assert!(bounded(serving).await.expect("fixture result").is_err());
}

#[test]
fn every_client_rejects_another_protocol() {
    for client in [
        ClientKind::App,
        ClientKind::Cli,
        ClientKind::Mcp,
        ClientKind::Dev,
        ClientKind::Test,
    ] {
        for version in ["1.0.0-rc.2", "1.0.0-rc.1"] {
            for protocol in [0, PROTOCOL_VERSION + 1] {
                assert!(
                    !hello_accepts(client, version, protocol, "1.0.0-rc.2"),
                    "{client:?} {version} {protocol}"
                );
            }
        }
    }
}

/// A conversation with one short answer and, after it, one larger than a frame can carry.
async fn oversized_chat(d: &Daemon) {
    use devbox_agents::chat::store::{ChatRow, insert, put_item};
    let task: devbox_agents::AgentTask = serde_json::from_value(serde_json::json!({
        "id":"a","projectId":null,"title":"t","profile":"codex","baseBranch":null,"branch":null,
        "worktreePath":null,"location":"directory","workdir":"/owned","sessionId":null,
        "terminalId":null,"state":"idle","reason":null,"attention":null,"port":20000,"prompt":"",
        "followUps":[],"tokens":null,"prUrl":null,"closedHow":null,"createdMs":0,"updatedMs":0,
        "closedMs":null,"mode":"chat"
    }))
    .expect("fixture task");
    let answer = |text: String| -> devbox_agents::StoredItem {
        serde_json::from_value(serde_json::json!({"item":{"kind":"answer","text":text}}))
            .expect("fixture item")
    };
    let (short, long) = (
        answer("short".into()),
        answer("x".repeat(devbox_protocol::frame::FrameKind::Json.max_body())),
    );
    d.services
        .db
        .write(move |tx| {
            devbox_agents::store::put(tx, &task)?;
            let mut chat = ChatRow {
                id: task.id,
                generation: 1,
                applied_seq: 0,
                change: 0,
                record: Default::default(),
                adapter: None,
            };
            insert(tx, &chat)?;
            put_item(tx, &mut chat, "one", false, &short)?;
            put_item(tx, &mut chat, "two", false, &long)?;
            Ok(())
        })
        .await
        .expect("fixture conversation");
}

#[tokio::test]
async fn an_oversized_item_does_not_end_the_connection() {
    let temp = tempfile::tempdir().expect("create fixture directory");
    let d = daemon(&temp, Arc::new(tokio::sync::Notify::new()));
    oversized_chat(&d).await;
    let (client, server) = UnixStream::pair().expect("create fixture socket pair");
    let _serving = tokio::spawn(connection(server, d.clone(), CancellationToken::new()));
    let mut wire = Wire::new(client, FrameCodec::default());
    wire.send(json_frame(1, &hello()))
        .await
        .expect("send fixture message");
    assert!(matches!(
        receive(&mut wire).await,
        ServerMessage::Welcome { .. }
    ));
    for (id, params) in [
        (1, r#"{"id":"a","limit":1}"#),
        (2, r#"{"id":"a","before":2}"#),
    ] {
        wire.send(json_frame(
            1,
            &ClientMessage::Request {
                id,
                method: "agents.timeline".into(),
                params: RawValue::from_string(params.into()).expect("fixture JSON"),
                client_request_id: None,
            },
        ))
        .await
        .expect("send fixture message");
        let ServerMessage::Response {
            result: Some(result),
            ..
        } = receive(&mut wire).await
        else {
            panic!("no page {id}")
        };
        let kind = if id == 1 { "hidden" } else { "answer" };
        assert!(
            result.get().contains(&format!(r#""kind":"{kind}""#)),
            "{id}: {}",
            result.get()
        );
    }
}

#[path = "replay_tests.rs"]
mod replay;
