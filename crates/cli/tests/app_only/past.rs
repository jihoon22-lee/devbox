use super::*;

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
