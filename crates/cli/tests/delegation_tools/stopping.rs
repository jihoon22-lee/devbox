use super::*;

async fn stop(app: &Client, id: &str) {
    call(
        app,
        "agents.interrupt",
        json!({"id":id,"generation":1,"what":{"type":"everything"}}),
    )
    .await;
}

fn interrupts(chat: &Chat) -> usize {
    chat.received()
        .iter()
        .filter(|r| r["command"]["type"] == "interrupt")
        .count()
}

#[tokio::test]
async fn a_stopped_turn_starts_nothing_later() {
    let mut chat = configured();
    let seat = Gate::new(&mut chat, "seat.held");
    seat.release();
    let (app, id) = open(&mut chat, &begin("done")).await;
    assert!(answer(&app, &id).await.contains("Started child-1"));
    let worker = child(&app, &id, 1).await;
    state(&app, &worker, "idle").await;
    let seat = Gate::new(&mut chat, "seat.held");
    let new = json!(["start_child",{"target":"t1","instruction":"late"}]);
    let more = json!(["send_child",{"child":"child-1","instruction":"late"}]);
    send(&app, &id, &format!("calls: {}", json!([new, new, more]))).await;
    seat.reached().await;
    timeout(PATIENCE, async {
        while chat
            .query("SELECT state FROM agents_calls WHERE state='asked'")
            .await
            .len()
            != 3
        {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("three outstanding calls");
    timeout(Duration::from_secs(1), async {
        let turn = support::settings::conversation(&app, &id).await["turn"]["id"].clone();
        assert!(turn.is_string());
        call(
            &app,
            "agents.interrupt",
            json!({"id":id,"generation":1,"what":{"type":"turn","turn":turn}}),
        )
        .await;
        until("interrupted", || interrupts(&chat) > 0).await;
    })
    .await
    .expect("a blocked start must not block the parent");
    state(&app, &id, "idle").await;
    assert_eq!(word(&app, &id, "new").await, "echo: new");
    seat.release();
    assert!(
        word(&app, &id, "call: list_targets {}")
            .await
            .contains("\"startsLeft\":2")
    );
    budget(&chat, &app, &id, 1).await;
    assert!(
        chat.told()
            .iter()
            .all(|prompt| !prompt.ends_with("\n\nlate"))
    );
    assert_eq!(of_kind(&items(&app, &worker).await, "user").len(), 1);
}

#[tokio::test]
async fn stopping_reaches_a_child_that_just_started() {
    let mut chat = configured();
    let preparing = Gate::new(&mut chat, "child.prepare");
    let (app, id) = open(&mut chat, &begin("never")).await;
    preparing.reached().await;
    assert!(answer(&app, &id).await.contains("Started child-1"));
    stop(&app, &id).await;
    preparing.release();
    let first = child(&app, &id, 1).await;
    task_when(&app, &first, |t| {
        t["state"] == "idle" || t["state"] == "failed"
    })
    .await;
    assert!(chat.told().iter().all(|p| !p.ends_with("\n\nnever")));
    for (n, instruction, expected) in [(2, "slow: 120", "running"), (3, "ask", "waiting")] {
        let started = word(&app, &id, &begin(instruction)).await;
        assert!(started.contains(&format!("Started child-{n}")), "{started}");
        let worker = child(&app, &id, n).await;
        state(&app, &worker, expected).await;
    }
    let before = interrupts(&chat);
    stop(&app, &id).await;
    for n in [2, 3] {
        let worker = child(&app, &id, n).await;
        state(&app, &worker, "idle").await;
        assert!(!notices(&items(&app, &worker).await, "turnStopped").is_empty());
    }
    assert_eq!(interrupts(&chat), before + 2);
}

#[tokio::test]
async fn a_revoked_call_cannot_use_a_later_grant() {
    let mut chat = configured();
    let held = Gate::new(&mut chat, "child.checked");
    let (app, id) = open(&mut chat, &begin("done")).await;
    assert!(answer(&app, &id).await.contains("Started child-1"));
    let worker = child(&app, &id, 1).await;
    state(&app, &worker, "idle").await;
    send(
        &app,
        &id,
        r#"call: send_child {"child":"child-1","instruction":"late"}"#,
    )
    .await;
    held.reached().await;
    renew(&chat, &app, &id).await;
    held.release();
    let result = answer(&app, &id).await;
    assert!(result.contains("switched off"), "{result}");
    assert_eq!(of_kind(&items(&app, &worker).await, "user").len(), 1);
}

async fn renew(chat: &Chat, app: &Client, id: &str) {
    let off = json!({"id":id,"generation":1,"version":1,"enabled":false,"pairs":[]});
    let saved = call(app, "agents.set_delegation", off).await;
    let mut pairs = parent_request(chat, "")["delegation"].clone();
    pairs[0]["id"] = json!("t1");
    call(
        app,
        "agents.set_delegation",
        json!({"id":id,"generation":1,"version":saved["version"],"enabled":true,"pairs":pairs}),
    )
    .await;
}

#[tokio::test]
async fn a_grant_after_a_cut_excludes_both_buffered_calls() {
    use devbox_harness::{
        client::{HostClient, HostTarget},
        wire::Entry,
    };
    let mut chat = configured();
    let wait = chat.folder.join("ask");
    chat.write_script(json!([{"on":"words","sync":true,"child":true,"callsGate":wait}]));
    let attach = Gate::new(&mut chat, "host.reattach");
    let (app, id) = open(&mut chat, &begin("first")).await;
    assert!(answer(&app, &id).await.contains("Started child-1"));
    let worker = child(&app, &id, 1).await;
    state(&app, &worker, "idle").await;
    let requests = json!([["start_child",{"target":"t1","instruction":"late"}],["send_child",{"child":"child-1","instruction":"late"}]]);
    send(&app, &id, &format!("calls: {requests}")).await;
    until("ready to call", || wait.with_extension("ready").exists()).await;
    let target = HostTarget {
        task: id.clone(),
        generation: 1,
        socket: chat.daemon.paths.agent_socket(&id, 1),
    };
    let (mut cut, _) = HostClient::connect(&target, 0)
        .await
        .expect("take connection");
    attach.reached().await;
    fs::write(wait, "").expect("release calls");
    timeout(PATIENCE, async {
        let mut seen = 0;
        while seen < 2 {
            if matches!(cut.next().await.expect("host").entry, Entry::Asked { .. }) {
                seen += 1;
            }
        }
    })
    .await
    .expect("host numbered both");
    renew(&chat, &app, &id).await;
    drop(cut);
    attach.release();
    let result = answer(&app, &id).await;
    assert_eq!(result.matches("not ready").count(), 2, "{result}");
    calls(&chat, "told", 3).await;
    budget(&chat, &app, &id, 1).await;
    assert_eq!(of_kind(&items(&app, &worker).await, "user").len(), 1);
    assert!(
        word(&app, &id, &begin("fresh"))
            .await
            .contains("Started child-2")
    );
}

#[tokio::test]
async fn withdrawal_before_the_first_write_spends_the_start_but_sends_nothing() {
    for point in ["child.prepare", "child.write"] {
        let mut chat = configured();
        let held = Gate::new(&mut chat, point);
        let (app, id) = open(&mut chat, &begin("never")).await;
        held.reached().await;
        assert!(answer(&app, &id).await.contains("Started child-1"));
        let worker = child(&app, &id, 1).await;
        renew(&chat, &app, &id).await;
        held.release();
        state(&app, &worker, "idle").await;
        budget(&chat, &app, &id, 1).await;
        assert!(chat.told().iter().all(|p| !p.ends_with("\n\nnever")));
        assert_eq!(
            chat.query(
                "SELECT state FROM agents_instructions WHERE json_extract(body,'$.byParent')=1"
            )
            .await,
            ["refused"]
        );
        let status = word(&app, &id, r#"call: child_status {"child":"child-1"}"#).await;
        assert!(status.contains("not sent"), "{point}: {status}");
    }
}

#[tokio::test]
async fn removing_just_the_bound_target_at_child_write_prevents_delivery() {
    let mut chat = configured();
    let held = Gate::new(&mut chat, "child.write");
    let mut request = parent_request(&chat, &begin("never"));
    let mut other = request["delegation"][0].clone();
    other["name"] = json!("other");
    let dir = chat.folder.join("other");
    fs::create_dir(&dir).expect("second target");
    other["place"]["path"] = json!(dir);
    request["delegation"]
        .as_array_mut()
        .expect("targets")
        .push(other.clone());
    chat.daemon.launch();
    let app = chat.daemon.client().await;
    let id = start(&app, request).await;
    held.reached().await;
    assert!(answer(&app, &id).await.contains("Started child-1"));
    let worker = child(&app, &id, 1).await;
    other["id"] = json!("t2");
    let saved = call(
        &app,
        "agents.set_delegation",
        json!({"id":id,"generation":1,"version":1,"enabled":true,"pairs":[other]}),
    )
    .await;
    assert_eq!(saved["enabled"], true);
    assert_eq!(saved["pairs"][0]["id"], "t2");
    held.release();
    state(&app, &worker, "idle").await;
    budget(&chat, &app, &id, 1).await;
    assert!(
        chat.told().iter().all(|p| !p.ends_with("\n\nnever")),
        "removed target got the instruction"
    );
    assert_eq!(
        chat.query("SELECT state FROM agents_instructions WHERE json_extract(body,'$.byParent')=1")
            .await,
        ["refused"]
    );
    let status = word(&app, &id, r#"call: child_status {"child":"child-1"}"#).await;
    assert!(
        status.contains("not sent") && status.contains("target"),
        "{status}"
    );
}
