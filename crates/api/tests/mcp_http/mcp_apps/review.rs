use super::*;

pub(super) fn refuse_list(mut reply: Value, code: Option<i64>) -> hyper::Response<Full<Bytes>> {
    if let Some(code) = code {
        reply["error"] = json!({"code":code,"message":"fixture"});
    } else {
        reply["result"] = json!({"resultType":"input_required","inputRequests":{"ask":{}}});
    }
    hyper::Response::builder()
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(reply.to_string())))
        .expect("fixture")
}

#[tokio::test]
async fn catalog_refusal_never_looks_like_an_ambiguous_tool_delivery() {
    let h = Harness::new().await;
    for code in [Some(-32001), Some(-32020), None] {
        let s = Server::start(false, false).await;
        let mut io = s.connect(&h, true).await;
        run(&mut io).await;
        let v = view(&mut io).await;
        let approved = approval(&mut io, &v, "grant").await;
        *s.peer.mode.lock().expect("refuse listing") = Mode::RefuseList(code);
        let event = send(&mut io, action("confirm", approved)).await;
        assert_eq!(event["type"], "error");
        assert_eq!(event["code"], -32602);
        let expected = match code {
            Some(-32020) => "tool_list_changed",
            Some(_) => "view_remote",
            None => "input_required",
        };
        assert_eq!(event["message"], expected);
        if code == Some(-32020) {
            assert_eq!(io.next(WAIT).await.expect("closure"), action_event(&v));
        }
        assert_eq!(s.peer.count("tools/call"), 1);
        io.close();
    }
}

#[tokio::test]
async fn catalog_invalidation_before_dispatch_reports_a_known_refusal_before_closing() {
    let h = Harness::new().await;
    let s = Server::start(false, true).await;
    let mut io = s.connect(&h, true).await;
    run(&mut io).await;
    let v = view(&mut io).await;
    let approved = approval(&mut io, &v, "grant").await;
    io.send(action("confirm", approved)).await;
    held(&s.peer).await;
    io.send(json!({"type":"list","id":"refresh","what":"tools","cursor":null}))
        .await;
    let refusal = io.next(WAIT).await.expect("recheck refusal");
    assert_eq!(refusal["id"], "confirm");
    assert_eq!(refusal["code"], -32602);
    assert_eq!(refusal["message"], "tool_list_changed");
    assert_eq!(io.next(WAIT).await.expect("closure"), action_event(&v));
    s.peer.resume.notify_one();
    assert_eq!(
        io.next(WAIT).await.expect("refreshed catalog")["id"],
        "refresh"
    );
    assert_eq!(s.peer.count("tools/call"), 1);
    io.close();
}

fn direct(id: &str, name: &str) -> Value {
    json!({"type":"call","id":id,"name":name,"argumentsJson":"{}"})
}

async fn held(peer: &Peer) {
    tokio::time::timeout(WAIT, peer.checking.notified())
        .await
        .expect("fixture received the outstanding request");
}

async fn busy(io: &mut Lines, request: Value) {
    let response = send(io, request).await;
    assert_eq!(response["type"], "error", "{response}");
    assert_eq!(response["message"], "view_busy");
}

#[tokio::test]
async fn same_tool_in_the_inspector_blocks_app_preparation_and_consumes_a_conflicting_grant() {
    let h = Harness::new().await;
    let s = Server::start(false, false).await;
    let mut io = s.connect(&h, true).await;
    run(&mut io).await;
    let v = view(&mut io).await;
    let token = approval(&mut io, &v, "first").await;
    *s.peer.mode.lock().expect("hold inspector call") = Mode::HoldNext;
    io.send(direct("manual", "next")).await;
    held(&s.peer).await;
    busy(&mut io, action("confirm", token.clone())).await;
    let prepare = json!({"type":"prepare","view":v,"name":"next","argumentsJson":"{}"});
    busy(&mut io, action("prepare", prepare)).await;
    // The regular MCP interface still accepts independent inspector requests.
    assert_eq!(
        send(&mut io, direct("independent", "next")).await["type"],
        "result"
    );
    assert_eq!(
        send(&mut io, direct("other", "show")).await["type"],
        "result"
    );
    assert_eq!(s.peer.count("tools/list"), 1);
    assert_eq!(s.peer.count("tools/call"), 4);
    s.peer.resume.notify_one();
    assert_eq!(io.next(WAIT).await.expect("manual reply")["id"], "manual");
    assert_eq!(send(&mut io, action("reuse", token)).await["type"], "error");
    let new = approval(&mut io, &v, "fresh").await;
    assert_eq!(
        send(&mut io, action("again", new)).await["event"]["type"],
        "result"
    );
    assert_eq!(s.peer.count("tools/call"), 5);
    io.close();
}

#[tokio::test]
async fn same_tool_is_reserved_during_app_recheck_and_through_the_actual_call() {
    let h = Harness::new().await;
    let s = Server::start(true, true).await;
    let mut io = s.connect(&h, true).await;
    run(&mut io).await;
    let v = view(&mut io).await;
    let token = approval(&mut io, &v, "prompt").await;
    io.send(action("confirm", token.clone())).await;
    held(&s.peer).await;
    busy(&mut io, direct("during-check", "next")).await;
    *s.peer.mode.lock().expect("hold app call") = Mode::HoldNext;
    s.peer.resume.notify_one();
    held(&s.peer).await;
    busy(&mut io, direct("during-call", "next")).await;
    assert_eq!(
        send(&mut io, direct("other", "show")).await["type"],
        "result"
    );
    s.peer.resume.notify_one();
    let done = io.next(WAIT).await.expect("approved result");
    assert_eq!(done["id"], "confirm");
    assert_eq!(done["event"]["type"], "result");
    assert_eq!(send(&mut io, action("reuse", token)).await["type"], "error");
    assert_eq!(
        send(&mut io, direct("after", "next")).await["type"],
        "result"
    );
    assert_eq!(s.peer.count("tools/call"), 4);
    io.close();
}

#[tokio::test]
async fn ordinary_megabyte_result_preserves_the_inspector_and_does_not_become_a_view() {
    let h = Harness::new().await;
    let s = Server::start(false, false).await;
    let mut io = s.connect(&h, true).await;
    run(&mut io).await;
    *s.peer
        .mode
        .lock()
        .expect("select the oversized fixture result") = Mode::Large;
    let call = |id: &str| json!({"type":"call","id":id,"name":"show","argumentsJson":"{}"});
    let big = send(&mut io, call("big")).await;
    assert_eq!(big["type"], "result");
    let raw = big["json"].as_str().expect("inspector result JSON text");
    assert!(raw.len() > 1_100_000);
    let data: Value = serde_json::from_str(raw).expect("parse the full megabyte result");
    assert_eq!(
        data["structuredContent"]["samples"]
            .as_array()
            .expect("structured content must contain the samples array")
            .len(),
        16_385
    );
    let refused = send(
        &mut io,
        action(
            "view-big",
            json!({"type":"open","resultId":"big","uri":URI}),
        ),
    )
    .await;
    assert_eq!(refused["message"], "view_too_large");
    *s.peer.mode.lock().expect("restore ordinary tool responses") = Mode::Normal;
    assert_eq!(send(&mut io, call("later")).await["type"], "result");
    assert_eq!(s.peer.count("resources/read"), 0);
    io.close();
}

#[tokio::test]
async fn unconfirmed_app_results_and_inflight_invalidation_never_repeat_the_send_or_claim_refusal()
{
    let h = Harness::new().await;
    for mode in [
        Mode::Large,
        Mode::Secret,
        Mode::Malformed,
        Mode::Notification,
    ] {
        let s = Server::start(false, false).await;
        let mut io = s.connect(&h, true).await;
        run(&mut io).await;
        let v = view(&mut io).await;
        let approved = approval(&mut io, &v, "review").await;
        *s.peer
            .mode
            .lock()
            .expect("select the unconfirmed reply scenario") = mode;
        let event = send(&mut io, action("confirm", approved.clone())).await;
        assert_eq!(event["type"], "error");
        assert_eq!(event["code"], -32001);
        assert!(!event.to_string().contains("fixture-secret"));
        if mode == Mode::Notification {
            assert_eq!(
                io.next(WAIT)
                    .await
                    .expect("view closure after tool invalidation"),
                action_event(&v)
            );
        }
        assert_eq!(
            send(&mut io, action("replay", approved)).await["type"],
            "error"
        );
        assert_eq!(s.peer.count("tools/call"), 2);
        io.close();
    }
}

#[tokio::test]
async fn fresh_http_listing_applies_the_same_header_validation_without_dropping_the_valid_sibling()
{
    let h = Harness::new().await;
    let s = Server::start(false, false).await;
    *s.peer.mode.lock().expect("include an invalid sibling tool") = Mode::RejectedSibling;
    let mut io = s.connect(&h, true).await;
    run(&mut io).await;
    let v = view(&mut io).await;
    let blocked = send(
        &mut io,
        action(
            "bad",
            json!({"type":"prepare","view":v,"name":"broken","argumentsJson":"{}"}),
        ),
    )
    .await;
    assert_eq!(blocked["message"], "view_tool");
    let approved = approval(&mut io, &v, "review").await;
    assert_eq!(
        send(&mut io, action("confirm", approved)).await["event"]["type"],
        "result"
    );
    assert_eq!(s.peer.count("tools/call"), 2);
    assert_eq!(
        s.peer
            .sent
            .lock()
            .expect("inspect the forwarded tool call")
            .last()
            .expect("the approved sibling must have been called")["mirror"],
        "4"
    );
    io.close();
}

#[tokio::test]
async fn capabilities_and_ordinary_server_errors_mask_nested_credentials() {
    let h = Harness::new().await;
    let s = Server::start(false, false).await;
    *s.peer
        .mode
        .lock()
        .expect("include nested credentials in fixture replies") = Mode::Nested;
    let mut io = s.connect(&h, true).await;
    send(&mut io, json!({"type":"list","id":"list","what":"tools"})).await;
    let e = send(
        &mut io,
        json!({"type":"call","id":"call","name":"show","argumentsJson":"{}"}),
    )
    .await;
    assert_eq!(e["message"], devbox_api::REDACTED);
    io.close();
}
