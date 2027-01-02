use super::*;

fn meta() -> Value {
    json!({"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}})
}

#[tokio::test]
async fn modern_discovery_preserves_private_tools_and_a_cancelled_call_has_no_reply() {
    let (mut server, mut host) = accepted().await;
    server
        .send(json!({"jsonrpc":"2.0","method":"server/discover","id":1,"params":{"_meta":meta()}}))
        .await;
    let found = server.read().await;
    assert_eq!(found["result"]["resultType"], "complete");
    assert_eq!(found["result"]["supportedVersions"][0], "2026-07-28");
    assert!(found["result"]["instructions"].is_string());
    let list =
        json!({"jsonrpc":"2.0","method":"tools/list","id":"marker","params":{"_meta":meta()}});
    server.send(list.clone()).await;
    let listed = server.read().await;
    let tools = listed["result"]["tools"].as_array().expect("private list");
    assert_eq!(tools.len(), 5);
    assert!(
        tools
            .iter()
            .all(|tool| !tool["name"].as_str().expect("tool").starts_with("devbox_"))
    );
    assert_eq!(listed["result"]["cacheScope"], "private");
    let request = json!({"jsonrpc":"2.0","method":"tools/call","id":"same",
        "params":{"_meta":meta(),"name":"list_targets","arguments":{}}});
    let mut invalid = request.clone();
    invalid["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"] =
        json!("no-such-revision");
    server.send(invalid).await;
    assert_eq!(server.read().await["error"]["code"], -32022);
    server.send(request.clone()).await;
    let (first, _) = call(&mut host, "list_targets").await;
    server.send(request.clone()).await;
    server.send(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":"same"}})).await;
    assert_eq!(
        receive(&mut host).await,
        Some((FromServer::Cancel { id: first }, vec![]))
    );
    server.send(request).await;
    let (second, _) = call(&mut host, "list_targets").await;
    for (id, body) in [(first, "late"), (second, "confirmed")] {
        write_frame(
            &mut host,
            &ToServer::Answer { id, error: false },
            body.as_bytes(),
        )
        .await
        .expect("reply");
    }
    let reply = server.read().await;
    assert_eq!(reply["result"]["resultType"], "complete");
    assert_eq!(reply["result"]["content"][0]["text"], "confirmed");
    assert_eq!(
        receive(&mut host).await,
        Some((FromServer::Told { id: second }, vec![]))
    );
    server.finish().await;
}

#[tokio::test]
async fn modern_probe_never_enables_a_rejected_private_host() {
    let dir = tempfile::tempdir().expect("owned");
    let mut server = Server::start(&dir.path().join("no-host"), None);
    for method in ["server/discover", "tools/list"] {
        server
            .send(json!({"jsonrpc":"2.0","method":method,"id":1,"params":{"_meta":meta()}}))
            .await;
        let result = server.read().await;
        assert_eq!(result["result"]["resultType"], "complete");
        assert!(result["result"].get("instructions").is_none());
        if method == "tools/list" {
            assert_eq!(result["result"]["tools"], json!([]));
        }
    }
    server.finish().await;
}
