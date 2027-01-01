use super::*;
use serde_json::json;

async fn modern(h: &Harness, server: &McpHttp, fixture: &str) -> Lines {
    let mut lines = connect(h, http(&format!("{}?{fixture}", server.url())))
        .await
        .expect("open");
    let (ready, events) = lines.until("ready", T).await;
    assert_eq!(
        ready.unwrap_or_else(|| panic!("no ready: {events:?}"))["protocolVersion"],
        "2026-07-28"
    );
    let list = list_tools(&mut lines).await;
    let page: Value = serde_json::from_str(list["json"].as_str().expect("text")).expect("list");
    assert_eq!(page["tools"].as_array().expect("tools").len(), 1);
    assert_eq!(page["tools"][0]["name"], "echo");
    lines
}

fn request(args: Value) -> Value {
    json!({"type":"call","id":"action","name":"echo","argumentsJson":args.to_string()})
}

#[tokio::test]
async fn modern_mcp_http_metadata_and_annotated_parameters_are_bound_to_the_exact_tool() {
    let h = Harness::new().await;
    let server = McpHttp::start(Options::default()).await;
    let mut io = modern(&h, &server, "modern").await;
    io.send(request(json!({"count":9007199254740992_i64})))
        .await;
    assert_eq!(io.next(T).await.expect("error")["type"], "error");
    io.send(request(json!({"scope":{"tenant.id":" padded "},"scope.tenant.id":"bad","count":-5,"flag":true,"opt":null}))).await;
    let event = io.next(T).await.expect("result");
    let result: Value =
        serde_json::from_str(event["json"].as_str().expect("json")).expect("payload");
    assert_eq!(
        result["headers"],
        json!({"method":"tools/call","name":"echo","tenant":"=?base64?IHBhZGRlZCA=?=","count":"-5","flag":"true","optional":null})
    );
    io.close();
    let requests = server.seen.lock().expect("requests").requests.clone();
    assert_eq!(requests.len(), 3);
    for request in requests {
        assert_eq!(request.0, "POST");
        assert_eq!(request.3, None);
        assert_eq!(request.4.as_deref(), Some("2026-07-28"));
        let body: Value = serde_json::from_str(&request.5).expect("json");
        assert_eq!(
            body["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"],
            "2026-07-28"
        );
    }
}

#[tokio::test]
async fn modern_mcp_http_cancels_pending_headers_without_blocking_later_queries() {
    let h = Harness::new().await;
    let server = McpHttp::start(Options::default()).await;
    let mut io = modern(&h, &server, "modern-wait").await;
    io.send(request(json!({}))).await;
    tokio::time::timeout(T, async {
        while server.seen.lock().expect("requests").requests.len() < 3 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("server saw the request");
    io.send(json!({"type":"cancel","id":"action"})).await;
    assert_eq!(
        io.next(T).await.expect("cancelled"),
        json!({"type":"cancelled","id":"action"})
    );
    assert_eq!(list_tools(&mut io).await["type"], "result");
    io.close();
}

#[tokio::test]
async fn modern_mcp_http_unconfirmed_replies_are_not_reattempted() {
    for fixture in [
        "modern-auth",
        "modern-lost",
        "modern-empty",
        "modern-id",
        "modern-partial",
    ] {
        let h = Harness::new().await;
        let server = McpHttp::start(Options::default()).await;
        let mut io = modern(&h, &server, fixture).await;
        io.send(request(json!({}))).await;
        let event = io.next(T).await.expect("failure");
        assert!(
            matches!(event["type"].as_str(), Some("failed" | "error")),
            "{fixture}"
        );
        assert_eq!(server.seen.lock().expect("requests").requests.len(), 3);
        io.close();
    }
}

#[tokio::test]
async fn modern_mcp_http_only_a_complete_sse_event_can_settle_a_tool() {
    let h = Harness::new().await;
    let server = McpHttp::start(Options::default()).await;
    let mut io = modern(&h, &server, "modern-sse").await;
    io.send(request(json!({}))).await;
    let event = io.next(T).await.expect("complete event");
    assert_eq!(event["type"], "result");
    assert_eq!(event["id"], "action");
    assert_eq!(server.seen.lock().expect("requests").requests.len(), 3);
    io.close();
}

#[tokio::test]
async fn modern_mcp_http_400_known_error_is_not_legacy() {
    let h = Harness::new().await;
    let server = McpHttp::start(Options::default()).await;
    let mut io = connect(&h, http(&format!("{}?modern-error", server.url())))
        .await
        .expect("open");
    assert_eq!(
        io.next(T).await.expect("failure")["error"]["detail"]["reason"],
        "protocol_version"
    );
    assert_eq!(server.seen.lock().expect("requests").requests.len(), 1);
}
