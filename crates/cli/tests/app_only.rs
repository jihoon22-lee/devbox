mod support;
use devbox_cli::client::{Client, ClientError};
use devbox_protocol::frame::FrameCodec;
use devbox_protocol::message::{ClientKind, ClientMessage, ServerMessage, json_frame, parse_json};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use support::{TestDaemon, bounded};

fn fixture() -> TestDaemon {
    let mut d = TestDaemon::fixture();
    d.paths.ensure_dirs().expect("owned fixture");
    std::fs::write(
        d.paths.instance_config_dir.join("tmux.conf"),
        devbox_terminal::TMUX_CONF,
    )
    .expect("owned fixture");
    d.write_config("[[agents.profiles]]\nid='idle'\nlabel='I'\ncommand='sleep 60'\nhooks='none'\n");
    d.launch();
    d
}

async fn title(c: &Client, id: &str) -> String {
    let body = bounded(c.raw_call("agents.get", json!({"id":id}), None))
        .await
        .expect("agents.get");
    serde_json::from_str::<Value>(&body).expect("task")["title"]
        .as_str()
        .expect("title")
        .into()
}

/// The renderer: an App hello and one request, both on channel 1.
async fn renderer(d: &TestDaemon, method: &str, params: Value) -> ServerMessage {
    let stream = tokio::net::UnixStream::connect(&d.socket)
        .await
        .expect("renderer socket");
    let mut wire = tokio_util::codec::Framed::new(stream, FrameCodec::default());
    wire.send(json_frame(
        1,
        &ClientMessage::Hello {
            version: devbox_cli::VERSION.into(),
            protocol: devbox_protocol::PROTOCOL_VERSION,
            client: ClientKind::App,
            instance: d.instance.clone(),
        },
    ))
    .await
    .expect("renderer hello");
    let _ = bounded(wire.next()).await.expect("welcome").expect("frame");
    wire.send(json_frame(
        1,
        &ClientMessage::Request {
            id: 1,
            method: method.into(),
            params: serde_json::value::to_raw_value(&params).expect("params"),
            client_request_id: Some(uuid::Uuid::new_v4().simple().to_string()),
        },
    ))
    .await
    .expect("renderer request");
    let frame = bounded(wire.next())
        .await
        .expect("response")
        .expect("frame");
    parse_json::<ServerMessage>(&frame).expect("reply")
}

#[tokio::test]
async fn a_shell_client_cannot_rename_a_task() {
    let d = fixture();
    let repo = d.git_repo("projects/app");
    let test = d.client().await;
    let project = d.add_project(&test, &repo).await;
    let id = d.create_agent(&test, &project, "idle", false).await;
    let rename = json!({"id":id,"title":"Renamed","expect":{"title":"Fix login"}});
    for kind in [ClientKind::Cli, ClientKind::Mcp] {
        let other = bounded(Client::connect(&d.socket, kind, &d.instance))
            .await
            .expect("fixture client");
        let result = bounded(other.raw_call("agents.set_title", rename.clone(), None)).await;
        assert!(
            matches!(&result, Err(ClientError::Rpc { code, .. }) if code == "method_not_found"),
            "{kind:?}: {result:?}"
        );
        assert_eq!(title(&test, &id).await, "Fix login", "{kind:?}");
    }
    let reply = renderer(&d, "agents.set_title", rename).await;
    assert!(
        matches!(&reply, ServerMessage::Response { error: None, .. }),
        "{reply:?}"
    );
    assert_eq!(title(&test, &id).await, "Renamed");
}

#[tokio::test]
async fn only_the_app_searches_and_deletes_past_tasks() {
    let d = fixture();
    let words = json!({"text":"past"});
    let ids = json!({"ids":["past"]});
    let one = json!({"id":"past"});
    let outside = json!({"profile":"pi","folder":"/"});
    let take = json!({
        "requestId":"r","profile":"pi","folder":"/","conversation":"c","projectId":null
    });
    let days = json!({"days":30});
    let moves = json!({"id":"past","generation":1,"plan":"old","stopRunning":false});
    let set = json!({"days":30,"expect":null,"count":0});
    for kind in [ClientKind::Cli, ClientKind::Mcp] {
        let other = bounded(Client::connect(&d.socket, kind, &d.instance))
            .await
            .expect("fixture client");
        for (method, params) in [
            ("agents.history", &words),
            ("agents.past", &one),
            ("agents.turn_changes", &one),
            ("agents.terminal_plan", &one),
            ("agents.to_terminal", &moves),
            ("agents.import_candidates", &outside),
            ("agents.import_session", &take),
            ("agents.history_delete", &ids),
            ("agents.deleted", &ids),
            ("agents.history_keep", &days),
            ("agents.history_keep_set", &set),
        ] {
            let result = bounded(other.raw_call(method, params, None)).await;
            assert!(
                matches!(&result, Err(ClientError::Rpc { code, .. }) if code == "method_not_found"),
                "{kind:?} {method}: {result:?}"
            );
        }
    }
    // A daemon that has not opened its index answers with an error.
    let reply = renderer(&d, "agents.history", words).await;
    let ServerMessage::Response {
        result: Some(page), ..
    } = &reply
    else {
        panic!("{reply:?}");
    };
    let page: Value = serde_json::from_str(page.get()).expect("page");
    assert_eq!(page["items"], json!([]));
    let reply = renderer(&d, "agents.past", one).await;
    let ServerMessage::Response {
        error: Some(error), ..
    } = &reply
    else {
        panic!("{reply:?}");
    };
    assert_eq!(error.code, "agents.not_found");
    let reply = renderer(&d, "agents.import_candidates", outside).await;
    let ServerMessage::Response {
        result: Some(no), ..
    } = &reply
    else {
        panic!("{reply:?}");
    };
    let no: Value = serde_json::from_str(no.get()).expect("answer");
    assert_eq!(no, json!({"state":"no","reason":"changes"}));
    let reply = renderer(&d, "agents.import_session", take).await;
    let ServerMessage::Response {
        error: Some(error), ..
    } = &reply
    else {
        panic!("{reply:?}");
    };
    assert_eq!(error.code, "agents.import_refused");
    let reply = renderer(&d, "agents.history_delete", ids).await;
    let ServerMessage::Response {
        result: Some(answer),
        ..
    } = &reply
    else {
        panic!("{reply:?}");
    };
    let answer: Value = serde_json::from_str(answer.get()).expect("answer");
    let kept = json!([{"id":"past","reason":"missing"}]);
    assert_eq!(answer, json!({"deleted":[],"kept":kept}));
    // Nobody else chose a time above.
    for (method, params, chosen) in [
        ("agents.history_keep", json!({}), Value::Null),
        ("agents.history_keep_set", set, json!(30)),
        ("agents.history_keep", json!({}), json!(30)),
    ] {
        let reply = renderer(&d, method, params).await;
        let ServerMessage::Response {
            result: Some(keep), ..
        } = &reply
        else {
            panic!("{reply:?}");
        };
        let keep: Value = serde_json::from_str(keep.get()).expect("keep");
        assert_eq!(keep, json!({"days":chosen,"count":0,"skipped":0}));
    }
}

#[tokio::test]
async fn only_the_app_hands_over_images() {
    let d = fixture();
    let image = "0b8f3c1e-5a52-4c39-9d57-0f4b1f3a7c11";
    let id = format!("a{}", "0".repeat(32));
    let named = json!({"id":id,"image":image});
    let piece = json!({
        "id":id,"image":image,"name":"a.png","size":8,"sha256":"0".repeat(64),"offset":0,
        "data":"iVBORw0KGgo="
    });
    let task = json!({"id":id});
    let methods = [
        ("agents.attachments", &task, "agents.not_found"),
        ("agents.attach", &piece, "agents.not_found"),
        ("agents.attachment", &named, "agents.image_missing"),
        ("agents.attachment_remove", &named, ""),
    ];
    for kind in [ClientKind::Cli, ClientKind::Mcp] {
        let other = bounded(Client::connect(&d.socket, kind, &d.instance))
            .await
            .expect("fixture client");
        for (method, params, _) in methods {
            let result = bounded(other.raw_call(method, params, None)).await;
            assert!(
                matches!(&result, Err(ClientError::Rpc { code, .. }) if code == "method_not_found"),
                "{kind:?} {method}: {result:?}"
            );
        }
    }
    // The app gets an answer. An image that is not there counts as removed.
    for (method, params, refused) in methods {
        let reply = renderer(&d, method, params.clone()).await;
        let ServerMessage::Response { error, .. } = &reply else {
            panic!("{reply:?}");
        };
        let code = error.as_ref().map_or("", |error| error.code.as_str());
        assert_eq!(code, refused, "{method}");
    }
}

/// The answer tells whether a text is a stored value.
#[tokio::test]
async fn only_the_app_masks_a_text() {
    let d = fixture();
    let app = bounded(Client::connect(&d.socket, ClientKind::App, &d.instance))
        .await
        .expect("fixture client");
    let key = devbox_secrets::crypto::Key::from_bytes([7; 32]);
    for (method, params) in [
        ("secrets.bootstrap", json!({"keyId":key.id(),"blob":[1]})),
        ("secrets.unlock", json!({"key":vec![7; 32]})),
        (
            "secrets.set",
            json!({"name":"TOKEN","value":"owned-secret-value"}),
        ),
    ] {
        let done = bounded(app.raw_call(method, params, None)).await;
        assert!(done.is_ok(), "{method}: {done:?}");
    }
    let text = json!({"text":"picked owned-\u{1b}[31msecret-value"});
    for kind in [ClientKind::Cli, ClientKind::Mcp] {
        let other = bounded(Client::connect(&d.socket, kind, &d.instance))
            .await
            .expect("fixture client");
        let result = bounded(other.raw_call("secrets.mask", &text, None)).await;
        assert!(
            matches!(&result, Err(ClientError::Rpc { code, .. }) if code == "method_not_found"),
            "{kind:?}: {result:?}"
        );
    }
    let reply = renderer(&d, "secrets.mask", text).await;
    let ServerMessage::Response {
        result: Some(masked),
        ..
    } = &reply
    else {
        panic!("{reply:?}");
    };
    let masked: Value = serde_json::from_str(masked.get()).expect("masked");
    assert_eq!(masked, json!({"text":"picked [REDACTED]","count":1}));
    let log = std::fs::read_to_string(d.home.path().join("stderr.log")).expect("daemon log");
    assert!(!log.contains("picked") && !log.contains("secret-value"));
}

/// One Hello and one subscription on `channel`.
async fn subscribe(d: &TestDaemon, client: ClientKind, channel: u32, topic: &str) -> ServerMessage {
    let stream = tokio::net::UnixStream::connect(&d.socket)
        .await
        .expect("subscriber socket");
    let mut wire = tokio_util::codec::Framed::new(stream, FrameCodec::default());
    wire.send(json_frame(
        channel,
        &ClientMessage::Hello {
            version: devbox_cli::VERSION.into(),
            protocol: devbox_protocol::PROTOCOL_VERSION,
            client,
            instance: d.instance.clone(),
        },
    ))
    .await
    .expect("hello");
    let _ = bounded(wire.next()).await.expect("welcome").expect("frame");
    wire.send(json_frame(
        channel,
        &ClientMessage::Subscribe {
            id: 1,
            topic: topic.into(),
            params: None,
        },
    ))
    .await
    .expect("subscribe");
    let frame = bounded(wire.next()).await.expect("reply").expect("frame");
    parse_json::<ServerMessage>(&frame).expect("reply")
}

/// Nor is anybody else told which past tasks were deleted.
#[tokio::test]
async fn the_text_of_answers_goes_only_to_the_app() {
    let d = fixture();
    for topic in ["agents.timeline_changed", "agents.history_deleted"] {
        for (client, channel) in [
            (ClientKind::Cli, 0),
            (ClientKind::Mcp, 0),
            (ClientKind::App, 0),
        ] {
            let reply = subscribe(&d, client, channel, topic).await;
            assert!(
                matches!(&reply, ServerMessage::Response { error: Some(error), .. }
                    if error.code == "method_not_found"),
                "{client:?} {channel} {topic}: {reply:?}"
            );
        }
        let reply = subscribe(&d, ClientKind::App, 1, topic).await;
        assert!(
            matches!(&reply, ServerMessage::Subscribed { .. }),
            "{topic}: {reply:?}"
        );
    }
    for (client, channel) in [
        (ClientKind::Cli, 0),
        (ClientKind::Mcp, 0),
        (ClientKind::App, 0),
        (ClientKind::App, 1),
    ] {
        let reply = subscribe(&d, client, channel, "agents.changed").await;
        assert!(
            matches!(&reply, ServerMessage::Subscribed { .. }),
            "{client:?} {channel}: {reply:?}"
        );
    }
}

#[tokio::test]
async fn a_shell_cannot_ask_for_a_quote() {
    let d = TestDaemon::start();
    let source = json!({"kind":"run","runId":"run-1"});
    let request = json!({
        "lines":[{"source":source,"at":"10:00","stream":"stdout","text":"ready"}],
        "titles":[{"source":source,"title":"web"}],
        "skipped":0,
    });
    for kind in [ClientKind::Cli, ClientKind::Mcp] {
        let other = bounded(Client::connect(&d.socket, kind, &d.instance))
            .await
            .expect("fixture client");
        let result = bounded(other.raw_call("logs.quote", request.clone(), None)).await;
        assert!(
            matches!(&result, Err(ClientError::Rpc { code, .. }) if code == "method_not_found"),
            "{kind:?}: {result:?}"
        );
    }
    let ServerMessage::Response {
        result: Some(quote),
        error: None,
        ..
    } = renderer(&d, "logs.quote", request).await
    else {
        panic!("the app may ask for a quote");
    };
    assert_eq!(
        serde_json::from_str::<Value>(quote.get()).expect("quote"),
        json!({"text":"출처: web\n> 10:00 stdout ready","lines":1,"omitted":0,"masked":0})
    );
}

async fn assert_hidden(d: &TestDaemon, kind: ClientKind, method: &str, params: &Value) {
    let client = bounded(Client::connect(&d.socket, kind, &d.instance))
        .await
        .expect("fixture client");
    let result = bounded(client.raw_call(method, params, None)).await;
    assert!(
        matches!(&result, Err(ClientError::Rpc { code, .. }) if code == "method_not_found"),
        "{kind:?} {method}: {result:?}"
    );
}

#[tokio::test]
async fn a_shell_client_cannot_preview_a_note_insert() {
    let d = fixture();
    let params = json!({
        "place":{"kind":"new","folder":"","title":"Trouble","template":null},
        "text":"one line",
        "sources":[{"kind":"log","label":"web"}],
    });
    for kind in [ClientKind::Cli, ClientKind::Mcp] {
        assert_hidden(&d, kind, "notes.insert_preview", &params).await;
    }
    let reply = renderer(&d, "notes.insert_preview", params).await;
    let ServerMessage::Response {
        error: None,
        result: Some(result),
        ..
    } = &reply
    else {
        panic!("{reply:?}");
    };
    let preview: Value = serde_json::from_str(result.get()).expect("preview");
    assert_eq!(preview["path"], "Trouble.md");
    assert_eq!(preview["rev"], Value::Null);
}

#[tokio::test]
async fn a_shell_client_cannot_insert_into_a_note() {
    let d = fixture();
    let vault = d.home.path().join("notes");
    std::fs::create_dir_all(&vault).expect("owned vault");
    std::fs::write(vault.join("chosen.md"), "original note\n").expect("owned note");
    let test = d.client().await;
    let read = json!({"path":"chosen.md"});
    let read = bounded(test.raw_call("notes.read", read, None)).await;
    let note: Value = serde_json::from_str(&read.expect("notes.read")).expect("note");
    let preview = renderer(
        &d,
        "notes.insert_preview",
        json!({
            "place":{"kind":"existing","path":"chosen.md"},
            "text":"one line", "sources":[],
        }),
    )
    .await;
    let ServerMessage::Response {
        result: Some(preview),
        ..
    } = preview
    else {
        panic!("missing preview");
    };
    let preview: Value = serde_json::from_str(preview.get()).expect("preview");
    let params = json!({
        "vault":preview["vault"], "checkOnly":false,
        "target":{"kind":"existing","path":"chosen.md","rev":note["rev"]},
        "text":"one line",
        "operationId":"10000000000000000000000000000001",
    });
    for kind in [ClientKind::Cli, ClientKind::Mcp] {
        assert_hidden(&d, kind, "notes.insert", &params).await;
        let saved = std::fs::read(vault.join("chosen.md")).expect("note");
        assert_eq!(saved, b"original note\n", "{kind:?}");
    }
    let reply = renderer(&d, "notes.insert", params).await;
    assert!(
        matches!(&reply, ServerMessage::Response { error: None, .. }),
        "{reply:?}"
    );
    let saved = std::fs::read_to_string(vault.join("chosen.md")).expect("note");
    assert!(saved.starts_with("original note\n\n<!-- devbox:insert:"));
    assert!(saved.ends_with(" -->\none line\n"), "{saved}");
}

/// A shell may save a personal schedule and look at it, but only the app can put it in use.
#[tokio::test]
async fn a_shell_cannot_confirm_a_schedule() {
    let d = TestDaemon::start();
    let test = d.client().await;
    let work = d.home.path().join("work");
    std::fs::create_dir(&work).expect("owned folder");
    let personal = json!({"kind":"personal"});
    for def in [
        json!({"kind":"task","id":"backup","command":"true","cwd":work}),
        json!({"kind":"schedule","id":"nightly","task":"backup","cron":"0 3 * * *"}),
    ] {
        let define = json!({"owner":personal,"def":def,"saveTo":"thisPc"});
        bounded(test.raw_call("runtime.define", define, None))
            .await
            .expect("definition");
    }
    let id = json!({"id":"nightly"});
    let preview = async |client: &Client| {
        let body = bounded(client.raw_call("runtime.schedule_preview", id.clone(), None))
            .await
            .expect("preview");
        serde_json::from_str::<Value>(&body).expect("preview json")
    };
    for kind in [ClientKind::Cli, ClientKind::Mcp] {
        let other = bounded(Client::connect(&d.socket, kind, &d.instance))
            .await
            .expect("fixture client");
        let shown = preview(&other).await;
        assert_eq!(shown["state"], "off", "{kind:?}");
        let confirm = json!({"id":"nightly","digest":shown["digest"]});
        let result = bounded(other.raw_call("runtime.schedule_use", confirm, None)).await;
        assert!(
            matches!(&result, Err(ClientError::Rpc { code, .. }) if code == "method_not_found"),
            "{kind:?}: {result:?}"
        );
        assert_eq!(preview(&test).await["state"], "off", "{kind:?}");
    }
    let digest = preview(&test).await["digest"].clone();
    let confirm = json!({"id":"nightly","digest":digest});
    let reply = renderer(&d, "runtime.schedule_use", confirm).await;
    assert!(
        matches!(&reply, ServerMessage::Response { error: None, .. }),
        "{reply:?}"
    );
    assert_eq!(preview(&test).await["state"], "on");
}

#[tokio::test]
async fn a_large_schedule_returns_a_size_error_and_the_same_client_can_ping() {
    use devbox_cli::daemon;
    use devbox_protocol::system::{Ping, PingParams};
    use devbox_runtime::{RunDef, ScheduleDef, TaskDef};
    let d = TestDaemon::fixture();
    let services = daemon::build_services(d.paths.clone()).expect("owned services");
    let cwd = d
        .home
        .path()
        .canonicalize()
        .expect("home")
        .display()
        .to_string();
    services
        .db
        .write(move |tx| {
            let mut insert = tx.prepare(
                "INSERT INTO runtime_definitions(owner,id,body) VALUES('personal',?1,?2)",
            )?;
            let mut depends_on = Vec::new();
            for n in 0..140 {
                let id = format!("t{n}");
                let step = RunDef::Task(TaskDef {
                    id: id.clone(),
                    cwd: Some(cwd.clone()),
                    command: format!("true #{}", "\\".repeat(62000)),
                    depends_on,
                    ..Default::default()
                });
                insert.execute([&id, &serde_json::to_string(&step).expect("step")])?;
                depends_on = vec![id];
            }
            let schedule = RunDef::Schedule(ScheduleDef {
                id: "daily".into(),
                task: "t139".into(),
                cron: "0 3 * * *".into(),
                ..Default::default()
            });
            insert.execute([
                "daily",
                &serde_json::to_string(&schedule).expect("schedule"),
            ])
        })
        .await
        .expect("owned definitions");
    let listener = tokio::net::UnixListener::bind(&d.socket).expect("owned listener");
    let stop = tokio_util::sync::CancellationToken::new();
    let serve = tokio::spawn(daemon::server::serve(listener, services, stop.clone()));
    let client = d.client().await;
    let preview = client.raw_call("runtime.schedule_preview", json!({"id":"daily"}), None);
    let result = tokio::time::timeout(std::time::Duration::from_secs(60), preview)
        .await
        .expect("answer");
    assert!(matches!(result,Err(ClientError::Rpc{code,..}) if code=="runtime.schedule_too_large"));
    bounded(client.call::<Ping>(&PingParams {}))
        .await
        .expect("same connection");
    stop.cancel();
    serve.await.expect("join").expect("stop");
}

#[tokio::test]
async fn a_shell_client_cannot_change_a_row() {
    let d = fixture();
    let vault = d.home.path().join("notes");
    std::fs::create_dir_all(&vault).expect("owned vault");
    let database = "```devbox-db\n{\"version\":1,\"id\":\"ops\",\"fields\":[{\"key\":\"memo\",\"type\":\"text\",\"name\":\"Memo\"}],\"views\":[]}\n```\n";
    std::fs::write(vault.join("db.md"), database).expect("owned page");
    let row = "---\ndevbox-row: ops/r1\nmemo: old # kept\n---\nbody\n";
    std::fs::write(vault.join("r.md"), row).expect("owned row");
    let test = d.client().await;
    let asked = json!({"at":{"by":"path","path":"db.md"},"view":null,"cursor":null});
    let shown = bounded(test.raw_call("notes.database_view", asked, None)).await;
    let shown: Value = serde_json::from_str(&shown.expect("notes.database_view")).expect("view");
    let fields = &shown["definition"]["fieldsRev"];
    let params = json!({
        "database":{"path":"db.md","id":"ops","fieldsRev":fields},
        "path":"r.md",
        "row":"r1",
        "change":{"kind":"set","key":"memo","was":"old","value":"new"},
        "view":null,
    });
    for kind in [ClientKind::Cli, ClientKind::Mcp] {
        assert_hidden(&d, kind, "notes.row_update", &params).await;
        let saved = std::fs::read_to_string(vault.join("r.md")).expect("note");
        assert_eq!(saved, row, "{kind:?}");
    }
    for member in ["value", "was"] {
        let mut malformed = params.clone();
        malformed["change"]
            .as_object_mut()
            .expect("change")
            .remove(member);
        let reply = renderer(&d, "notes.row_update", malformed).await;
        assert!(
            matches!(&reply, ServerMessage::Response { error: Some(error), .. } if error.code == "invalid_params"),
            "{reply:?}"
        );
        assert_eq!(
            std::fs::read_to_string(vault.join("r.md")).expect("unchanged"),
            row
        );
    }
    let mut clear = params.clone();
    let reply = renderer(&d, "notes.row_update", params).await;
    let ServerMessage::Response {
        error: None,
        result: Some(result),
        ..
    } = &reply
    else {
        panic!("{reply:?}");
    };
    let updated: Value = serde_json::from_str(result.get()).expect("row");
    let expected = json!({"path":"r.md","row":"r1","value":"new","left":null});
    assert_eq!(updated, expected);
    let saved = std::fs::read_to_string(vault.join("r.md")).expect("note");
    assert_eq!(saved, row.replace("old", "new"));
    clear["change"]["was"] = json!("new");
    clear["change"]["value"] = Value::Null;
    let reply = renderer(&d, "notes.row_update", clear).await;
    assert!(
        matches!(reply, ServerMessage::Response { error: None, .. }),
        "{reply:?}"
    );
    assert_eq!(
        std::fs::read_to_string(vault.join("r.md")).expect("cleared"),
        row.replace("old", "")
    );
}

#[tokio::test]
async fn a_shell_client_cannot_change_a_definition() {
    let d = fixture();
    let vault = d.home.path().join("notes");
    std::fs::create_dir_all(&vault).expect("owned vault");
    let definition = |name: &str| {
        format!(
            "{{\n  \"version\": 1,\n  \"id\": \"ops\",\n  \"fields\": [\n    {{ \"key\": \"memo\", \"type\": \"text\", \"name\": \"{name}\" }}\n  ],\n  \"views\": []\n}}"
        )
    };
    let page = |name: &str| format!("# Ops\n\n```devbox-db\n{}\n```\nbelow\n", definition(name));
    std::fs::write(vault.join("db.md"), page("Memo")).expect("owned page");
    let test = d.client().await;
    let asked = json!({"at":{"by":"path","path":"db.md"},"view":null,"cursor":null});
    let shown = bounded(test.raw_call("notes.database_view", asked, None)).await;
    let shown: Value = serde_json::from_str(&shown.expect("notes.database_view")).expect("view");
    let params = json!({
        "path":"db.md",
        "id":"ops",
        "rev":shown["definition"]["rev"],
        "change":{"kind":"rename_field","key":"memo","name":"Notes"},
    });
    for kind in [ClientKind::Cli, ClientKind::Mcp] {
        assert_hidden(&d, kind, "notes.database_update", &params).await;
        let saved = std::fs::read_to_string(vault.join("db.md")).expect("page");
        assert_eq!(saved, page("Memo"), "{kind:?}");
    }
    let reply = renderer(&d, "notes.database_update", params).await;
    let ServerMessage::Response {
        error: None,
        result: Some(result),
        ..
    } = &reply
    else {
        panic!("{reply:?}");
    };
    let updated: Value = serde_json::from_str(result.get()).expect("definition");
    assert_eq!(updated["definition"]["fields"][0]["name"], "Notes");
    let saved = std::fs::read_to_string(vault.join("db.md")).expect("page");
    assert_eq!(saved, page("Notes"));
}

#[tokio::test]
async fn a_shell_client_cannot_make_a_database_or_a_row() {
    let d = fixture();
    let vault = d.home.path().join("notes");
    std::fs::create_dir_all(&vault).expect("owned vault");
    std::fs::write(vault.join("old.md"), "old note\n").expect("owned note");
    let test = d.client().await;
    let files = || {
        let files = std::fs::read_dir(&vault).expect("owned vault");
        let names = files.map(|file| file.expect("a file").file_name().into_string());
        let mut names: Vec<String> = names.map(|name| name.expect("a name")).collect();
        names.retain(|name| name.ends_with(".md"));
        names.sort();
        names
    };
    // Nothing is made before the first scan ended, and a refusal is remembered.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let none = json!({"at":{"by":"id","id":"none"},"view":null,"cursor":null});
        match bounded(test.raw_call("notes.database_view", none, None)).await {
            Err(ClientError::Rpc { code, .. }) if code == "notes.not_found" => break,
            other => assert!(std::time::Instant::now() < deadline, "{other:?}"),
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    use sha2::{Digest, Sha256};
    let rev = format!("{:x}", Sha256::digest(b"old note\n"));
    let mut there = vec!["old.md"];
    let mut database = Value::Null;
    for (method, params, made, path) in [
        (
            "notes.database_create",
            json!({"folder":"","name":"Ops","id":"ops"}),
            json!({"path":"Ops.md","id":"ops"}),
            "Ops.md",
        ),
        (
            "notes.row_create",
            json!({"id":"r1","title":"New"}),
            json!({"path":"New.md","id":"r1"}),
            "New.md",
        ),
        (
            "notes.row_attach",
            json!({"id":"r2","path":"old.md","rev":rev,"seen":[]}),
            json!({"path":"old.md","id":"r2"}),
            "old.md",
        ),
    ] {
        let mut params = params;
        if method != "notes.database_create" {
            params["database"] = database.clone();
        }
        for kind in [ClientKind::Cli, ClientKind::Mcp] {
            assert_hidden(&d, kind, method, &params).await;
            assert_eq!(files(), there, "{kind:?} {method}");
            let old = std::fs::read_to_string(vault.join("old.md")).expect("note");
            assert_eq!(old, "old note\n", "{kind:?} {method}");
        }
        let reply = renderer(&d, method, params).await;
        let ServerMessage::Response {
            error: None,
            result: Some(result),
            ..
        } = &reply
        else {
            panic!("{method}: {reply:?}");
        };
        let answer: Value = serde_json::from_str(result.get()).expect("answer");
        assert_eq!(answer, made, "{method}");
        if !there.contains(&path) {
            there.push(path);
            there.sort();
        }
        assert_eq!(files(), there, "{method}");
        if method == "notes.database_create" {
            let asked = json!({"at":{"by":"path","path":"Ops.md"},"view":null,"cursor":null});
            let shown = bounded(test.raw_call("notes.database_view", asked, None)).await;
            let shown = shown.expect("notes.database_view");
            let shown: Value = serde_json::from_str(&shown).expect("view");
            let fields = &shown["definition"]["fieldsRev"];
            database = json!({"path":"Ops.md","id":"ops","fieldsRev":fields});
        }
    }
    let old = std::fs::read_to_string(vault.join("old.md")).expect("note");
    assert_eq!(old, "---\ndevbox-row: ops/r2\n---\nold note\n");
}
