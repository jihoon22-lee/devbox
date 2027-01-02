use super::*;

#[tokio::test]
async fn mcp_native_fixture_requires_a_reviewed_action_before_writing_one_owned_marker() {
    let h = Harness::new().await;
    let cwd = workdir(&h).await;
    let script = std::path::Path::new(&cwd).join("window.py");
    std::fs::write(&script, include_str!("mcp_window.py")).expect("copy owned app fixture");
    let marker = script.with_file_name("mcp-confirmed-once");
    let params = draft(stdio(script.to_str().expect("script"), Some(&cwd), vec![]));
    let mut session = open(|ctx| h.api.mcp_apps_connect(ctx, params, &h.collections))
        .await
        .expect("open view connection");
    let server = ready(&mut session).await;
    assert_eq!(server["serverName"], "Devbox demo");
    assert_eq!(
        ask(
            &mut session,
            McpInput::List {
                id: "catalog".into(),
                what: McpList::Tools,
                cursor: None
            }
        )
        .await["type"],
        "result"
    );
    assert_eq!(
        ask(&mut session, call("source", "show_demo", "{}")).await["type"],
        "result"
    );
    let action = |id: &str, action| McpInput::View {
        id: id.into(),
        action,
    };
    let opened = ask(
        &mut session,
        action(
            "open",
            McpViewInput::Open {
                result_id: "source".into(),
                uri: "ui://devbox-demo/result".into(),
            },
        ),
    )
    .await;
    assert_eq!(opened["event"]["type"], "opened");
    assert!(
        opened["event"]["html"]
            .as_str()
            .expect("view source")
            .contains("ui/initialize")
    );
    let id = opened["event"]["view"].as_str().expect("view").to_owned();
    let message = |name: &str| McpViewInput::Prepare {
        view: id.clone(),
        name: name.into(),
        arguments_json: r#"{"value":17}"#.into(),
    };
    let prepare = ask(&mut session, action("prompt", message("confirm_demo"))).await;
    assert_eq!(prepare["event"]["type"], "approval");
    assert!(!marker.exists());
    let request = McpViewInput::Approve {
        view: id.clone(),
        expect: prepare["event"]["expect"]
            .as_str()
            .expect("approval")
            .to_string(),
        name: "confirm_demo".into(),
        arguments_json: r#"{"value":17}"#.into(),
    };
    let result = ask(&mut session, action("allow", request.clone())).await;
    assert_eq!(result["event"]["type"], "result");
    assert_eq!(std::fs::read_to_string(&marker).expect("one call"), "17");
    assert_eq!(
        ask(&mut session, action("again", request)).await["type"],
        "error"
    );
    assert_eq!(
        ask(
            &mut session,
            action("close", McpViewInput::Close { view: id })
        )
        .await["event"]["type"],
        "closed"
    );
}

// The installed fixture accepts only its literal WSL /tmp layout.
#[cfg(target_os = "linux")]
mod exercise {
    use super::*;
    use std::fs;
    use std::io::{ErrorKind, Read, Write};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
    use std::path::Path;
    use uuid::Uuid;

    const URI: &str = "ui://devbox-demo/result";
    const STEP: &str = "ui://devbox-demo/step";
    const MIME: &str = "text/html;profile=mcp-app";
    const ARGS: &str = r#"{"value":17}"#;

    fn create(path: &Path, data: &[u8]) {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .expect("new private file")
            .write_all(data)
            .expect("write fixture");
    }

    async fn show(h: &Harness, params: McpConnect) -> Lines {
        let mut io = open(|ctx| h.api.mcp_apps_connect(ctx, params, &h.collections))
            .await
            .expect("exercise connection");
        assert_eq!(ready(&mut io).await["serverName"], "Devbox demo");
        let list = McpInput::List {
            id: "catalog".into(),
            what: McpList::Tools,
            cursor: None,
        };
        assert_eq!(ask(&mut io, list).await["type"], "result");
        let source = ask(&mut io, call("source", "show_demo", "{}")).await;
        assert_eq!(source["type"], "result");
        io
    }

    fn action(action: McpViewInput) -> McpInput {
        McpInput::View {
            id: Uuid::new_v4().to_string(),
            action,
        }
    }

    async fn event(io: &mut Lines, input: McpViewInput) -> McpViewEvent {
        let mut reply = ask(io, action(input)).await;
        assert_eq!(reply["type"], "view", "{reply}");
        serde_json::from_value(reply["event"].take()).expect("view event")
    }

    async fn result(io: &mut Lines, id: &str, input: McpViewInput) -> Value {
        let McpViewEvent::Result { view, json } = event(io, input).await else {
            panic!("expected view result");
        };
        assert_eq!(view, id);
        serde_json::from_str(&json).expect("view JSON")
    }

    async fn page(io: &mut Lines) -> (String, String) {
        let open = McpViewInput::Open {
            result_id: "source".into(),
            uri: URI.into(),
        };
        let McpViewEvent::Opened {
            view,
            tool,
            uri,
            html,
            input_json,
            result_json,
        } = event(io, open).await
        else {
            panic!("expected an opened view");
        };
        assert_eq!(tool, "show_demo");
        assert_eq!(uri, URI);
        assert!(html.contains(STEP));
        assert_eq!(input_json, "{}");
        assert_eq!(
            serde_json::from_str::<Value>(&result_json).expect("tool result"),
            json!({"content":[{"type":"text","text":"Demo result"}]})
        );
        let list = McpViewInput::List {
            view: view.clone(),
            what: McpList::Resources,
        };
        assert_eq!(
            result(io, &view, list).await,
            json!({"resources":[
                {"name":"Demo","uri":URI,"mimeType":MIME},
                {"name":"Step","uri":STEP,"mimeType":MIME}
            ]})
        );
        (view, html)
    }

    async fn read(io: &mut Lines, view: &str, uri: &str, text: &str) {
        let input = McpViewInput::Read {
            view: view.into(),
            uri: uri.into(),
        };
        assert_eq!(
            result(io, view, input).await,
            json!({"contents":[{"uri":uri,"mimeType":MIME,"text":text}]})
        );
    }

    async fn signal(io: &mut Lines, view: &str, dir: &Path, step: &str) {
        let path = |suffix: &str| dir.join(format!("{step}.{suffix}"));
        let challenge = async {
            let mut nonce = [0u8; 32];
            loop {
                match fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
                    .open(path("wait"))
                {
                    Ok(mut file) => {
                        let meta = file.metadata().expect("challenge");
                        assert!(meta.is_file() && meta.nlink() == 1);
                        assert_eq!(meta.uid(), dir.metadata().expect("owned folder").uid());
                        assert_eq!(meta.mode() & 0o7777, 0o600);
                        if meta.len() != 0 {
                            assert_eq!(meta.len(), 32);
                            file.read_exact(&mut nonce).expect("challenge bytes");
                            break;
                        }
                    }
                    Err(e) if e.kind() == ErrorKind::NotFound => {}
                    Err(e) => panic!("challenge read: {e}"),
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(
                nonce
                    .iter()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            );
            nonce
        };
        let request = read(io, view, STEP, step);
        tokio::pin!(request);
        let nonce = tokio::select! {
            biased;
            () = &mut request => panic!("{step} returned before permission"),
            nonce = tokio::time::timeout(T, challenge) => nonce.expect("signal deadline"),
        };
        assert!(!path("seen").try_exists().expect("pending step"));
        create(&path("go"), &nonce);
        request.await;
        assert!(fs::read(path("seen")).expect("signal receipt") == nonce);
    }

    async fn decide(io: &mut Lines, id: &str, marker: &Path, allow: bool) {
        let prepare = McpViewInput::Prepare {
            view: id.into(),
            name: "confirm_demo".into(),
            arguments_json: ARGS.into(),
        };
        let McpViewEvent::Approval {
            view,
            expect,
            name,
            arguments_json,
        } = event(io, prepare).await
        else {
            panic!("expected host consent");
        };
        assert_eq!(view, id);
        assert_eq!(name, "confirm_demo");
        assert_eq!(arguments_json, ARGS);
        assert!(!marker.try_exists().expect("marker check"));
        let approve = McpViewInput::Approve {
            view: view.clone(),
            expect: expect.clone(),
            name,
            arguments_json,
        };
        if allow {
            assert_eq!(
                result(io, id, approve.clone()).await,
                json!({"content":[{"type":"text","text":"Confirmed once"}]})
            );
            assert_eq!(fs::read(marker).expect("confirmation marker"), b"17");
        } else {
            let dismiss = McpViewInput::Dismiss { view, expect };
            assert_eq!(result(io, id, dismiss).await, json!({}));
        }
        let replay = ask(io, action(approve)).await;
        assert_eq!(replay["type"], "error");
        assert_eq!(replay["code"], -32602);
        assert_eq!(replay["message"], "view_approval");
        assert_eq!(marker.try_exists().expect("marker check"), allow);
    }

    async fn close(io: &mut Lines, view: String) {
        let closed = event(io, McpViewInput::Close { view: view.clone() }).await;
        assert_eq!(closed, McpViewEvent::Closed { view });
    }

    #[tokio::test]
    async fn five_signals_across_two_connections_require_one_fresh_approval() {
        tokio::time::timeout(Duration::from_secs(60), run())
            .await
            .expect("exercise deadline");
    }

    async fn run() {
        let h = Harness::new().await;
        let owner = format!("owned-{}", &Uuid::new_v4().simple().to_string()[..12]);
        let root = tempfile::Builder::new()
            .prefix(&format!("devbox-s7-fixture-{owner}"))
            .rand_bytes(0)
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")
            .expect("unique exercise project");
        let project = root.path().join("P-TOOLS");
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&project)
            .expect("project");
        let script = project.join("mcp_window.py");
        create(&script, include_bytes!("mcp_window.py"));
        let marker = project.join("mcp-confirmed-once");
        let dir = h
            .dir
            .path()
            .canonicalize()
            .expect("owned harness")
            .join("devbox-verification/s7/runs/87654321-001123ab/mcp-exercise");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)
            .expect("private signals");
        create(&dir.join("owner"), owner.as_bytes());
        let cwd = project.display().to_string();
        h.projects
            .add(devbox_projects::AddProject { path: cwd.clone() })
            .await
            .expect("register fixture");
        let params = draft(McpTransport::Stdio {
            command: "python3".into(),
            args: vec![
                "-I".into(),
                script.display().to_string(),
                "--exercise".into(),
                dir.display().to_string(),
            ],
            cwd: Some(cwd),
            env: vec![],
        });

        let mut first = show(&h, params.clone()).await;
        let (view, html) = page(&mut first).await;
        signal(&mut first, &view, &dir, "read").await;
        read(&mut first, &view, URI, &html).await;
        // ui/message decisions are local to the host. Only their step reads reach MCP.
        signal(&mut first, &view, &dir, "draft-1").await;
        signal(&mut first, &view, &dir, "call-1").await;
        decide(&mut first, &view, &marker, false).await;
        close(&mut first, view.clone()).await;

        let (second, _) = page(&mut first).await;
        assert_ne!(second, view);
        signal(&mut first, &second, &dir, "call-2").await;
        decide(&mut first, &second, &marker, true).await;
        close(&mut first, second).await;
        first.close();
        first.all(T).await;

        let mut last = show(&h, params).await;
        let (third, _) = page(&mut last).await;
        signal(&mut last, &third, &dir, "draft-3").await;
        close(&mut last, third).await;
        last.close();
        last.all(T).await;
        assert_eq!(fs::read(&marker).expect("one approved call"), b"17");
        assert_eq!(
            fs::read_dir(dir).expect("owner and five triples").count(),
            16
        );
        root.close().expect("remove owned exercise project");
    }
}
