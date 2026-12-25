//! Only an app connection can inspect or change a conversation's delegation.
#[path = "mcp_cases/support.rs"]
mod mcp_support;
mod support;

use devbox_cli::client::Client;
use devbox_protocol::message::ClientKind;
use serde_json::json;
use support::chat::*;

#[tokio::test]
async fn a_shell_can_neither_switch_it_on_nor_reach_a_child() {
    let mut chat = Chat::new();
    chat.daemon.write_config(&format!(
        "[mcp]\nwrite=true\n{}",
        profile("synth", &chat.script)
    ));
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let parent = chat.start(&client, "parent").await;
    state(&client, &parent, "idle").await;
    let child = chat.start(&client, "child").await;
    state(&client, &child, "idle").await;
    drop(client);
    let app = chat.delegated(&parent, &[&child]).await;
    let query = json!({"id":parent});
    let delegation = call(&app, "agents.delegation", query.clone()).await;
    assert_eq!(delegation["used"], 1);
    let conversation = call(&app, "agents.conversation", json!({"id":child})).await;
    assert_eq!(conversation["delegatedBy"]["id"], parent);
    assert_eq!(
        call(&app, "agents.conversation", query.clone()).await["delegates"],
        true
    );
    let mut start = chat.request("denied");
    start["delegation"] = json!([]);
    let before = chat.received();
    for kind in [ClientKind::Cli, ClientKind::Mcp] {
        let client = Client::connect(&chat.daemon.socket, kind, &chat.daemon.instance)
            .await
            .expect("client");
        for (method, args) in [
            ("agents.start", start.clone()),
            ("agents.delegation", query.clone()),
            (
                "agents.set_delegation",
                json!({"id":parent,"generation":1,"version":1,"enabled":false,"pairs":[]}),
            ),
            ("agents.folder_workers", json!({"path":chat.folder})),
        ] {
            assert_eq!(refused(&client, method, args).await.0, "method_not_found");
        }
        let create = json!({
            "title":"child","profile":"synth","projectId":"p","baseBranch":null,
            "worktree":false,"prompt":"test","delegation":[]
        });
        assert_eq!(
            refused(&client, "agents.create", create).await.0,
            "invalid_params"
        );
        for (method, args) in [
            ("agents.send", json!({"id":child,"text":"denied"})),
            ("agents.resume", json!({"id":child})),
        ] {
            assert_eq!(refused(&client, method, args).await.0, "agents.chat_task");
        }
    }
    let mut mcp = mcp_support::Mcp::start(&chat.daemon);
    let reply = mcp.tool("devbox_agent_send", json!({"id":child,"text":"denied"}));
    assert_eq!(reply["result"]["isError"], true);
    assert!(
        reply["result"]["content"][0]["text"]
            .as_str()
            .expect("error")
            .contains("대화로 실행하는 작업이라 보내지 않았습니다")
    );
    mcp.finish();
    assert_eq!(chat.received(), before);
}
