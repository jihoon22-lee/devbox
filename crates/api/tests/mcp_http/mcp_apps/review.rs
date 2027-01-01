use super::*;

#[tokio::test]
async fn ordinary_megabyte_result_preserves_the_inspector_and_does_not_become_a_view() {
    let h = Harness::new().await;
    let s = Server::start(false, false).await;
    let mut io = s.connect(&h, true).await;
    run(&mut io).await;
    *s.peer.mode.lock().unwrap() = Mode::Large;
    let call = |id: &str| json!({"type":"call","id":id,"name":"show","argumentsJson":"{}"});
    let big = send(&mut io, call("big")).await;
    assert_eq!(big["type"], "result");
    assert!(big["json"].as_str().unwrap().len() > 1_100_000);
    let data: Value = serde_json::from_str(big["json"].as_str().unwrap()).unwrap();
    assert_eq!(
        data["structuredContent"]["samples"]
            .as_array()
            .unwrap()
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
    *s.peer.mode.lock().unwrap() = Mode::Normal;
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
        *s.peer.mode.lock().unwrap() = mode;
        let event = send(&mut io, action("confirm", approved.clone())).await;
        assert_eq!(event["type"], "error");
        assert_eq!(event["code"], -32001);
        assert!(!event.to_string().contains("fixture-secret"));
        if mode == Mode::Notification {
            assert_eq!(io.next(WAIT).await.unwrap(), action_event(&v));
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
    *s.peer.mode.lock().unwrap() = Mode::RejectedSibling;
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
    assert_eq!(s.peer.sent.lock().unwrap().last().unwrap()["mirror"], "4");
    io.close();
}

#[tokio::test]
async fn capabilities_and_ordinary_server_errors_mask_nested_credentials() {
    let h = Harness::new().await;
    let s = Server::start(false, false).await;
    *s.peer.mode.lock().unwrap() = Mode::Nested;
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
