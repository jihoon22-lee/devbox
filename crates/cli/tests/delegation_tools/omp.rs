//! The same daemon boundaries with omp stdout carrying calls and numbered writes carrying replies.
use super::*;
use support::rpc::{OMP, RpcChat};

fn setup() -> RpcChat {
    let rpc = RpcChat::new(OMP);
    rpc.set_up(json!({"words":true}));
    rpc.chat
        .write_script(json!([{"on":"words","items":true,"child":true,"sync":true}]));
    rpc
}

async fn run(rpc: &mut RpcChat, text: &str) -> (Client, String) {
    rpc.chat.daemon.launch();
    let app = rpc.chat.daemon.client().await;
    call(
        &app,
        "agents.capabilities",
        json!({"profile":"omp","fresh":true}),
    )
    .await;
    let mut request = rpc.unasked(text);
    request["delegation"] = parent_request(&rpc.chat, text)["delegation"].take();
    let id = start(&app, request).await;
    (app, id)
}

fn once(rpc: &RpcChat, n: usize) {
    let writes = rpc.got("host_tool_result");
    assert_eq!(writes.len(), n);
    for i in 1..=n {
        assert_eq!(
            writes
                .iter()
                .filter(|w| w["id"] == format!("host-{i}"))
                .count(),
            1
        );
    }
}

#[tokio::test]
async fn the_whole_way() {
    let mut rpc = setup();
    let (app, id) = run(&mut rpc, "call: list_targets {}").await;
    assert!(answer(&app, &id).await.contains("t1"));
    link(&app, &id, "on").await;
    assert!(!socket(&rpc.chat, &id).exists());
    assert!(
        word(&app, &id, &begin("tools"))
            .await
            .contains("Started child-1")
    );
    let worker = child(&app, &id, 1).await;
    assert_eq!(answer(&app, &worker).await, "결과: 없음");
    let status = word(&app, &id, r#"call: child_status {"child":"child-1"}"#).await;
    assert!(status.contains("child-1 (worker, Synthetic): finished"));
    assert_eq!(
        word(
            &app,
            &id,
            r#"call: send_child {"child":"child-1","instruction":"slow: 90"}"#
        )
        .await,
        "결과: Sent."
    );
    state(&app, &worker, "running").await;
    assert_eq!(
        word(&app, &id, r#"call: stop_child {"child":"child-1"}"#).await,
        "결과: Stopping."
    );
    state(&app, &worker, "idle").await;
    calls(&rpc.chat, "told", 5).await;
    once(&rpc, 5);
    let rows = items(&app, &id).await;
    assert_eq!(rows.iter().filter(|r| r["own"] == true).count(), 5);
}

#[tokio::test]
async fn a_refused_registration_owns_nothing() {
    let mut rpc = setup();
    rpc.set_up(json!({"words":true,"taken":["devbox_start_child"]}));
    let (app, id) = run(&mut rpc, "tools").await;
    assert_eq!(answer(&app, &id).await, "결과: 없음");
    link(&app, &id, "missing").await;
    assert_eq!(rpc.got("set_host_tools").len(), 1);
    assert!(items(&app, &id).await.iter().all(|r| r["own"] != true));
}

#[tokio::test]
async fn a_result_is_written_once() {
    for point in ["tell.ready", "tell.sent"] {
        let mut rpc = setup();
        let gate = Gate::new(&mut rpc.chat, point);
        rpc.chat
            .daemon
            .extra_env
            .push(("DEVBOX_TEST_FAULT".into(), point.into()));
        let (app, id) = run(&mut rpc, "call: list_targets {}").await;
        gate.reached().await;
        if point == "tell.sent" {
            until("omp got the answer", || {
                !rpc.got("host_tool_result").is_empty()
            })
            .await;
        } else {
            assert!(rpc.got("host_tool_result").is_empty());
        }
        calls(&rpc.chat, "answered", 1).await;
        drop(app);
        gate.release();
        rpc.chat.dies().await;
        rpc.chat.relaunch();
        let app = rpc.chat.daemon.client().await;
        assert!(answer(&app, &id).await.contains("t1"));
        calls(&rpc.chat, "told", 1).await;
        once(&rpc, 1);
    }
}

#[tokio::test]
async fn four_calls_and_a_cut_connection() {
    use devbox_harness::{
        client::{HostClient, HostTarget},
        wire::Entry,
    };
    let mut rpc = setup();
    let seat = Gate::new(&mut rpc.chat, "seat.bound");
    let ack = Gate::new(&mut rpc.chat, "calls.stored");
    let (app, id) = run(&mut rpc, &starts(4)).await;
    ack.reached().await;
    seat.reached().await;
    let target = HostTarget {
        task: id.clone(),
        generation: 1,
        socket: rpc.chat.daemon.paths.agent_socket(&id, 1),
    };
    let (mut cut, _) = HostClient::connect(&target, 0)
        .await
        .expect("take connection");
    timeout(PATIENCE, async {
        let mut seen = 0;
        while seen < 4 {
            let r = cut.next().await.expect("replay");
            if matches!(r.entry, Entry::Out)
                && serde_json::from_slice::<Value>(&r.body).expect("line")["type"]
                    == "host_tool_call"
            {
                seen += 1;
            }
        }
    })
    .await
    .expect("unacknowledged calls");
    drop(cut);
    ack.release();
    calls(&rpc.chat, "asked", 4).await;
    seat.release();
    let replies = answer(&app, &id).await;
    assert_eq!(replies.matches("Started child-").count(), 2);
    assert_eq!(replies.matches("2 children are running").count(), 2);
    budget(&rpc.chat, &app, &id, 2).await;
    calls(&rpc.chat, "told", 4).await;
    once(&rpc, 4);
}

#[tokio::test]
async fn a_daemon_killed_with_four_calls() {
    for (point, n) in [("seat.held", 0), ("seat.bound", 1)] {
        let mut rpc = setup();
        let gate = Gate::new(&mut rpc.chat, point);
        rpc.chat
            .daemon
            .extra_env
            .push(("DEVBOX_TEST_FAULT".into(), point.into()));
        let (app, id) = run(&mut rpc, &starts(4)).await;
        gate.reached().await;
        calls(&rpc.chat, "asked", 4).await;
        drop(app);
        gate.release();
        rpc.chat.dies().await;
        rpc.chat.relaunch();
        let app = rpc.chat.daemon.client().await;
        let replies = answer(&app, &id).await;
        assert_eq!(replies.matches("Started child-1").count(), n);
        assert_eq!(replies.matches("Devbox was restarted").count(), 4 - n);
        calls(&rpc.chat, "told", 4).await;
        budget(&rpc.chat, &app, &id, n).await;
        once(&rpc, 4);
    }
}

#[tokio::test]
async fn the_arguments_in_an_approval_title_stay_on_a_card() {
    use support::shown::{card, response};
    for mode in ["always-ask", "write"] {
        let mut rpc = setup();
        rpc.chat.daemon.launch();
        let app = rpc.chat.daemon.client().await;
        let mut request = rpc.request("call: list_targets {}");
        request["settings"] = json!({"permission":mode});
        request["delegation"] = json!([{
            "name":"worker","profile":"omp","settings":{"permission":"always-ask"},
            "place":{"kind":"folder","path":rpc.chat.folder},"shared":true,"confirm":true,"step":"reads"
        }]);
        let id = start(&app, request).await;
        assert!(answer(&app, &id).await.contains("t1"));
        let approved = rpc.got("extension_ui_response");
        assert_eq!(approved.len(), 1);
        assert_eq!(approved[0]["value"], "Approve");
        send(&app, &id, &begin("text")).await;
        let shown = card(&app, &id).await;
        assert_eq!(rpc.got("host_tool_result").len(), 1);
        call(&app, "agents.respond", response(&id, &shown, "refuse")).await;
        state(&app, &id, "idle").await;
        assert_eq!(children(&app, &id).await["used"], 0);
    }
}
