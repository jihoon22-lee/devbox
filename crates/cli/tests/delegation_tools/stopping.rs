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
        stop(&app, &id).await;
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
    let off = json!({"id":id,"generation":1,"version":1,"enabled":false,"pairs":[]});
    let saved = call(&app, "agents.set_delegation", off).await;
    let mut pairs = parent_request(&chat, "")["delegation"].clone();
    pairs[0]["id"] = json!("t1");
    let on =
        json!({"id":id,"generation":1,"version":saved["version"],"enabled":true,"pairs":pairs});
    call(&app, "agents.set_delegation", on).await;
    held.release();
    let result = answer(&app, &id).await;
    assert!(result.contains("switched off"), "{result}");
    assert_eq!(of_kind(&items(&app, &worker).await, "user").len(), 1);
}
