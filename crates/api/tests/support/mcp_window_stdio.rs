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
