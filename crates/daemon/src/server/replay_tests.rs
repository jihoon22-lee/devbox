use super::*;

/// Exercise the actual search.save route and SQLite row rather than counting cache entries.
#[tokio::test]
async fn search_save_after_4097_ids_and_a_daemon_restart_keeps_one_row() {
    let temp = tempfile::tempdir().expect("fixture");
    let services = crate::build_services_for_test(temp.path());
    for restarted in [false, true] {
        let daemon = Arc::new(Daemon {
            router: routes::router(services.clone()),
            topics: routes::declared().topics.into_iter().collect(),
            services: services.clone(),
            dedupe: Dedupe::default(),
        });
        let (client, server) = UnixStream::pair().expect("fixture sockets");
        let serving = tokio::spawn(connection(server, daemon.clone(), CancellationToken::new()));
        let mut wire = Wire::new(client, FrameCodec::default());
        wire.send(json_frame(7, &hello())).await.expect("hello");
        assert!(matches!(
            receive(&mut wire).await,
            ServerMessage::Welcome {
                supports_lookup: Some(true),
                ..
            }
        ));
        let mut request = serde_json::json!({
            "type": "request", "id": 1, "method": "search.save", "clientRequestId": "first",
            "params": {"name":"sample","query":{"text":"test","scopes":["files"],"projectIds":null,"regex":false,"caseSensitive":false,"limit":50}}
        });
        let mut saved = None;
        if !restarted {
            wire.send(json_frame(7, &request))
                .await
                .expect("initial request");
            let ServerMessage::Response {
                result: Some(value),
                ..
            } = receive(&mut wire).await
            else {
                panic!("original did not return a result");
            };
            // A refused mutation also has a receipt. Empty names hit search.save validation,
            // exercising 4095 actual requests without filling the saved-search collection.
            let mut other = request.clone();
            other["params"]["name"] = "".into();
            for id in 2..=4096 {
                other["id"] = id.into();
                other["clientRequestId"] = id.to_string().into();
                wire.send(json_frame(7, &other)).await.expect("fill");
                assert!(matches!(
                    receive(&mut wire).await,
                    ServerMessage::Response { error: Some(error), .. } if error.code == "search.invalid_input"
                ));
            }
            let mut extra = request.clone();
            extra["id"] = 4097.into();
            extra["clientRequestId"] = "extra".into();
            wire.send(json_frame(7, &extra)).await.expect("overflow");
            assert!(matches!(
                receive(&mut wire).await,
                ServerMessage::Response { error: Some(error), .. } if error.code == "request_capacity"
            ));
            // An app built before the new error codes validates every
            // code against its own list. Preserve its other pending RPCs.
            let mut legacy = serde_json::to_value(hello()).expect("hello");
            legacy
                .as_object_mut()
                .expect("object")
                .remove("supportsLookup");
            wire.send(json_frame(8, &legacy)).await.expect("older app");
            assert!(matches!(
                receive(&mut wire).await,
                ServerMessage::Welcome { .. }
            ));
            wire.send(json_frame(8, &extra))
                .await
                .expect("older request");
            assert!(matches!(receive(&mut wire).await,
                ServerMessage::Response { error: Some(error), .. } if error.code == "internal"));
            wire.send(json_frame(8, &request))
                .await
                .expect("same channel");
            assert!(matches!(receive(&mut wire).await,
                ServerMessage::Response { result:Some(repeat), .. } if repeat.get()==value.get()));
            // A legacy Request reuses the receipt too.
            request["id"] = 4098.into();
            wire.send(json_frame(7, &request))
                .await
                .expect("legacy retry");
            assert!(matches!(
                receive(&mut wire).await,
                ServerMessage::Response { result: Some(repeat), .. } if repeat.get() == value.get()
            ));
            saved = Some(value);
        }
        request["type"] = "lookup".into();
        request["id"] = 4099.into();
        wire.send(json_frame(7, &request)).await.expect("lookup");
        let ServerMessage::Response { result, error, .. } = receive(&mut wire).await else {
            panic!("expected response")
        };
        assert_eq!(
            services
                .search
                .saved(Default::default())
                .await
                .expect("saved")
                .items
                .len(),
            1
        );
        if restarted {
            assert_eq!(error.expect("unknown").code, "result_unknown");
        } else {
            assert_eq!(
                result.expect("lookup").get(),
                saved.expect("original").get()
            );
        }
        drop(wire);
        bounded(serving).await.expect("join").expect("connection");
        daemon.dedupe.tracker.close();
        bounded(daemon.dedupe.tracker.wait()).await;
    }
}
