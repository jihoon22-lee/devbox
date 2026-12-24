//! Instructions sent once and reservations that wait, with a real daemon and the scripted tool.

mod support;

use devbox_cli::client::Client;
use serde_json::{Value, json};
use std::time::Duration;
use support::chat::*;

fn rule(on: &str, actions: Vec<Value>) -> Value {
    json!({"on":on,"do":actions})
}

fn ends(mut actions: Vec<Value>) -> Vec<Value> {
    actions.push(turn_ended());
    actions
}

#[tokio::test]
async fn the_same_request_is_sent_once() {
    let chat = Chat::launched();
    let one = chat.daemon.client().await;
    let two = chat.daemon.client().await;
    let id = chat.opened(&one).await;
    let (first, second) = tokio::join!(
        submit(&one, &id, "go", "send"),
        submit(&two, &id, "go", "send")
    );
    assert_eq!(first["id"], second["id"]);
    state(&one, &id, "idle").await;
    let changed = submission(&id, "go", text("other"), "send");
    let (code, _) = refused(&one, "agents.submit", changed).await;
    assert_eq!(code, "agents.instruction_reused");
    let again = submit(&two, &id, "go", "send").await;
    assert_eq!(again["state"], "accepted");
    assert_eq!(chat.told(), ["go"]);
}

#[tokio::test]
async fn waiting_instructions_go_out_one_by_one() {
    let chat = Chat::launched();
    let home = chat.daemon.home.path();
    let (first, second) = (home.join("first"), home.join("second"));
    chat.write_script(json!([
        rule("instruct", ends(held_turn(&first))),
        rule("instruct", ends(held_turn(&second))),
    ]));
    let client = chat.daemon.client().await;
    let mut alerts = client
        .subscribe("agents.attention")
        .await
        .expect("subscribe");
    let id = chat.start(&client, "go").await;
    state(&client, &id, "running").await;
    submit(&client, &id, "a", "queue").await;
    submit(&client, &id, "b", "queue").await;
    assert_eq!(chat.told(), ["go"]);
    std::fs::write(&first, "").expect("gate");
    until("a goes out", || chat.told().len() == 2).await;
    chat.rows_when(|rows| rows.contains(&"a:accepted".into()))
        .await;
    assert_eq!(chat.told(), ["go", "a"]);
    std::fs::write(&second, "").expect("gate");
    until("b goes out", || chat.told().len() == 3).await;
    state(&client, &id, "idle").await;
    assert_eq!(chat.told(), ["go", "a", "b"]);
    tokio::time::timeout(PATIENCE, alerts.next_event())
        .await
        .expect("one alert")
        .expect("event");
    let more = tokio::time::timeout(Duration::from_millis(500), alerts.next_event()).await;
    assert!(more.is_err(), "only the last turn tells");
}

#[tokio::test]
async fn a_failed_turn_holds_the_queue() {
    let chat = Chat::launched();
    let home = chat.daemon.home.path();
    let (gate, never) = (home.join("gate"), home.join("never"));
    let mut failing = held_turn(&gate);
    failing.push(event(
        "turnEnded",
        json!({"turn":"$turn","end":{"type":"failed","reason":"other","message":"no"}}),
    ));
    chat.write_script(json!([
        rule("instruct", failing),
        rule("instruct", held_turn(&never)),
    ]));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    state(&client, &id, "running").await;
    submit(&client, &id, "a", "queue").await;
    submit(&client, &id, "b", "queue").await;
    std::fs::write(&gate, "").expect("gate");
    state(&client, &id, "idle").await;
    assert_eq!(chat.record().await["paused"], "failed");
    assert_eq!(chat.told(), ["go"]);
    let queue = change(&client, &id, json!({"type":"resume"})).await;
    assert_eq!(queue["paused"], Value::Null);
    until("a goes out", || chat.told().len() == 2).await;
    assert_eq!(chat.told(), ["go", "a"]);
    let rows = chat.rows().await;
    assert!(rows.contains(&"b:queued".into()), "{rows:?}");
}

#[tokio::test]
async fn a_typed_send_passes_a_stopped_queue() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    change(&client, &id, json!({"type":"pause"})).await;
    submit(&client, &id, "a", "queue").await;
    submit(&client, &id, "b", "send").await;
    chat.rows_when(|rows| rows.contains(&"b:accepted".into()))
        .await;
    state(&client, &id, "idle").await;
    assert_eq!(chat.told(), ["b"]);
    let rows = chat.rows().await;
    assert!(rows.contains(&"a:queued".into()), "{rows:?}");
    assert_eq!(chat.record().await["paused"], "user");
}

/// A conversation whose first turn stays open, and the ID of that turn.
async fn answering(chat: &Chat, client: &Client) -> (String, String) {
    let id = chat.start(client, "go").await;
    let open = items_when(client, &id, |items| {
        !items.is_empty() && items[0]["turn"] != Value::Null
    })
    .await;
    let turn = open[0]["turn"].as_str().expect("turn").to_owned();
    (id, turn)
}

#[tokio::test]
async fn a_send_loses_to_a_turn() {
    let chat = Chat::launched();
    let never = chat.daemon.home.path().join("never");
    chat.write_script(on("instruct", held_turn(&never)));
    let client = chat.daemon.client().await;
    let (id, _) = answering(&chat, &client).await;
    let send = submission(&id, "late", text("late"), "send");
    let (code, _) = refused(&client, "agents.submit", send).await;
    assert_eq!(code, "agents.turn_running");
    assert_eq!(chat.rows().await.len(), 1);
    let stale = json!({"id":id,"requestId":"old","generation":7,"content":text("x"),
        "how":{"type":"queue"}});
    let (code, detail) = refused(&client, "agents.submit", stale).await;
    assert_eq!(code, "agents.chat_changed");
    assert_eq!(detail["generation"], 1, "{detail}");
    assert_eq!(chat.told(), ["go"]);
}

#[tokio::test]
async fn a_steer_needs_its_turn() {
    let chat = Chat::launched();
    let never = chat.daemon.home.path().join("never");
    chat.write_script(on("instruct", held_turn(&never)));
    let client = chat.daemon.client().await;
    let (id, _) = answering(&chat, &client).await;
    let steer = submission(&id, "aside", text("aside"), "steer:other");
    let (code, _) = refused(&client, "agents.submit", steer).await;
    assert_eq!(code, "agents.turn_over");
    assert_eq!(chat.rows().await.len(), 1);
    assert_eq!(chat.told(), ["go"]);
}

#[tokio::test]
async fn a_tool_that_is_off_takes_nothing() {
    let chat = Chat::launched();
    chat.write_script(on(
        "instruct",
        vec![accepted(), turn_started(), turn_ended(), json!({"exit":0})],
    ));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    task_when(&client, &id, |task| task["chat"]["process"] == "off").await;
    let rows = chat.rows().await;
    for how in ["send", "queue"] {
        let params = submission(&id, how, text(how), how);
        let (code, _) = refused(&client, "agents.submit", params).await;
        assert_eq!(code, "agents.chat_off", "{how}");
    }
    assert_eq!(chat.rows().await, rows);
    assert_eq!(chat.record().await["direct"], Value::Null);
}

/// A turn that ends without any sign of the instruction, once `gate` is there.
fn silent_turn(gate: &std::path::Path) -> Vec<Value> {
    ends(vec![turn_started(), json!({"waitFor":gate})])
}

#[tokio::test]
async fn no_sign_means_unknown() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    chat.write_script(on("instruct", silent_turn(&gate)));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    state(&client, &id, "running").await;
    submit(&client, &id, "a", "queue").await;
    std::fs::write(&gate, "").expect("gate");
    state(&client, &id, "idle").await;
    let rows = chat.rows().await;
    assert!(rows[0].ends_with(":unknown"), "{rows:?}");
    assert_eq!(rows[1], "a:queued");
    assert_eq!(chat.told(), ["go"]);
    let lost = rows[0].trim_end_matches(":unknown");
    let settle = json!({"type":"settle","instruction":lost,"delivered":false});
    let queue = change(&client, &id, settle).await;
    assert_eq!(queue["items"].as_array().expect("items").len(), 1);
    chat.rows_when(|rows| rows.contains(&"a:accepted".into()))
        .await;
    assert_eq!(chat.told(), ["go", "a"]);
}

#[tokio::test]
async fn an_instruction_settled_as_delivered_stays_in_the_conversation() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    std::fs::write(&gate, "").expect("gate");
    chat.write_script(on("instruct", silent_turn(&gate)));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    let rows = chat
        .rows_when(|rows| rows.iter().any(|row| row.ends_with(":unknown")))
        .await;
    assert_eq!(chat.record().await["conversation"]["used"], false);
    let lost = rows[0].trim_end_matches(":unknown");
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_millis() as i64;
    let settle = json!({"type":"settle","instruction":lost,"delivered":true});
    let queue = change(&client, &id, settle).await;
    assert_eq!(queue["items"], json!([]));
    let items = items(&client, &id).await;
    let users: Vec<_> = items
        .iter()
        .filter(|item| item["body"]["kind"] == "user")
        .collect();
    assert_eq!(users.len(), 1);
    assert_eq!(users[0]["body"]["text"], "go");
    assert_eq!(users[0]["turn"], Value::Null);
    assert!(users[0]["atMs"].as_i64().expect("time") >= started);
    assert_eq!(chat.record().await["conversation"]["used"], true);
}

#[tokio::test]
async fn an_edit_reaches_the_other_window() {
    let chat = Chat::launched();
    let never = chat.daemon.home.path().join("never");
    chat.write_script(on("instruct", held_turn(&never)));
    let one = chat.daemon.client().await;
    let two = chat.daemon.client().await;
    let id = chat.start(&one, "go").await;
    state(&one, &id, "running").await;
    submit(&one, &id, "a", "queue").await;
    let before = chat.record().await["head"].as_u64().expect("head");
    let mut changes = two
        .subscribe("agents.timeline_changed")
        .await
        .expect("subscribe");
    let edit = json!({"type":"edit","instruction":"a","version":1,"content":text("new")});
    let queue = change(&one, &id, edit).await;
    assert_eq!(queue["items"][0]["content"]["text"], "new");
    loop {
        let event = tokio::time::timeout(PATIENCE, changes.next_event())
            .await
            .expect("a change in time")
            .expect("event");
        let changed: Value = serde_json::from_str(&event.payload).expect("JSON");
        if changed["head"].as_u64().expect("head") > before {
            break;
        }
    }
}

#[tokio::test]
async fn the_first_instruction_goes_first() {
    let chat = Chat::launched();
    let opened = event(
        "opened",
        json!({"conversation":"$id","version":"1.0.0","replaced":false}),
    );
    chat.write_script(on("open", vec![json!({"sleep":2000}), opened]));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    // The launch raises the generation after `agents.start` has answered.
    task_when(&client, &id, |task| task["chat"]["generation"] == 1).await;
    let send = submission(&id, "early", text("early"), "send");
    let (code, _) = refused(&client, "agents.submit", send).await;
    assert_eq!(code, "agents.turn_running");
    let queued = submit(&client, &id, "b", "queue").await;
    assert_eq!(queued["state"], "queued");
    until("both go out", || chat.told().len() == 2).await;
    state(&client, &id, "idle").await;
    assert_eq!(chat.told(), ["go", "b"]);
}

#[tokio::test]
async fn an_accepted_instruction_holds_the_queue_until_its_turn() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    chat.write_script(on(
        "instruct",
        ends(vec![
            accepted(),
            json!({"sleep":500}),
            turn_started(),
            json!({"waitFor":gate}),
        ]),
    ));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    items_when(&client, &id, |items| !of_kind(items, "user").is_empty()).await;
    let send = submission(&id, "early", text("early"), "send");
    let (code, _) = refused(&client, "agents.submit", send).await;
    assert_eq!(code, "agents.turn_running");
    let queued = submit(&client, &id, "b", "queue").await;
    assert_eq!(queued["state"], "queued");
    assert_eq!(chat.told(), ["go"]);
    std::fs::write(&gate, "").expect("gate");
    chat.rows_when(|rows| rows.contains(&"b:accepted".into()))
        .await;
    state(&client, &id, "idle").await;
    assert_eq!(chat.told(), ["go", "b"]);
}

/// The first turn stays open; the tool answers a steering instruction with `then` and ends it.
fn steered(then: Value) -> Value {
    json!([
        {"on":"instruct","do":[accepted(), turn_started()]},
        {"on":"steer","do":then},
    ])
}

/// A steering instruction that the tool only queued when its turn ended. A reservation waits
/// behind it, and the tool then does `then`.
async fn queued_in_the_tool(chat: &Chat, client: &Client, then: Vec<Value>) -> String {
    let gate = chat.daemon.home.path().join("gate");
    let mut actions = vec![
        event("waiting", json!({"instruction":"$id"})),
        turn_ended(),
        json!({"waitFor":gate}),
    ];
    actions.extend(then);
    chat.write_script(steered(json!(actions)));
    let (id, turn) = answering(chat, client).await;
    submit(client, &id, "aside", &format!("steer:{turn}")).await;
    let deadline = std::time::Instant::now() + PATIENCE;
    while chat.record().await["turn"] != Value::Null {
        assert!(std::time::Instant::now() < deadline, "the turn ends");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let rows = chat.rows().await;
    assert!(rows.contains(&"aside:sending".into()), "{rows:?}");
    let task = get(client, &id).await;
    assert_eq!(task["state"], "running");
    assert_eq!(task["attention"], Value::Null);
    id
}

#[tokio::test]
async fn a_text_in_the_tools_own_line_is_not_lost() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let read = vec![
        accepted(),
        event(
            "turnStarted",
            json!({"turn":"next","by":"user","quiet":false}),
        ),
        event(
            "turnEnded",
            json!({"turn":"next","end":{"type":"completed"}}),
        ),
    ];
    let id = queued_in_the_tool(&chat, &client, read).await;
    std::fs::write(chat.daemon.home.path().join("gate"), "").expect("gate");
    state(&client, &id, "idle").await;
    let items = items(&client, &id).await;
    let users = of_kind(&items, "user");
    assert_eq!(users.len(), 2);
    assert_eq!(users[1]["text"], "aside");

    // The same place, and the tool gives it back.
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let returned = vec![event("returned", json!({"instruction":"$id"}))];
    let id = queued_in_the_tool(&chat, &client, returned).await;
    submit(&client, &id, "a", "queue").await;
    std::fs::write(chat.daemon.home.path().join("gate"), "").expect("gate");
    state(&client, &id, "idle").await;
    let rows = chat.rows().await;
    // The first instruction was sent before and stands ahead of both.
    assert_eq!(rows[1..], ["aside:queued", "a:queued"], "{rows:?}");
    assert_eq!(chat.record().await["paused"], "returned");
    let items = support::chat::items(&client, &id).await;
    assert_eq!(of_kind(&items, "user").len(), 1);
    assert_eq!(chat.told(), ["go", "aside"]);
}

/// The turn ends before the tool says it has the steering instruction: `then` is what it says
/// next, and the instruction's own turn comes later.
async fn a_steer_read_after_its_turn(then: Vec<Value>) {
    let chat = Chat::launched();
    let home = chat.daemon.home.path();
    let (starts, ends) = (home.join("starts"), home.join("ends"));
    let mut actions = vec![turn_ended()];
    actions.extend(then);
    actions.extend([
        json!({"waitFor":starts}),
        event(
            "turnStarted",
            json!({"turn":"next","by":"user","quiet":false}),
        ),
        json!({"waitFor":ends}),
        event(
            "turnEnded",
            json!({"turn":"next","end":{"type":"completed"}}),
        ),
    ]);
    chat.write_script(steered(json!(actions)));
    let client = chat.daemon.client().await;
    let (id, turn) = answering(&chat, &client).await;
    submit(&client, &id, "b", "queue").await;
    submit(&client, &id, "aside", &format!("steer:{turn}")).await;
    chat.rows_when(|rows| rows.contains(&"aside:accepted".into()))
        .await;
    let task = get(&client, &id).await;
    assert_eq!(task["state"], "running", "{task}");
    assert_eq!(task["attention"], Value::Null);
    assert!(chat.rows().await.contains(&"b:queued".into()));
    std::fs::write(&starts, "").expect("gate");
    items_when(&client, &id, |items| {
        items
            .iter()
            .any(|item| item["body"]["text"] == "aside" && item["turn"] == "next")
    })
    .await;
    assert_eq!(chat.told(), ["go", "aside"]);
    std::fs::write(&ends, "").expect("gate");
    until("b goes out", || chat.told().len() == 3).await;
    assert_eq!(chat.told(), ["go", "aside", "b"]);
}

#[tokio::test]
async fn a_steer_the_tool_queued_after_its_turn_keeps_its_place() {
    let waiting = event("waiting", json!({"instruction":"$id"}));
    a_steer_read_after_its_turn(vec![waiting, accepted()]).await;
}

#[tokio::test]
async fn a_steer_taken_after_its_turn_holds_the_queue_for_its_own() {
    a_steer_read_after_its_turn(vec![accepted()]).await;
}

/// The only alert of a conversation, once it is idle.
async fn not_sent(client: &Client, id: &str) -> Value {
    let task = task_when(client, id, |task| {
        task["state"] == "idle" && task["attention"] != Value::Null
    })
    .await;
    task["attention"].clone()
}

#[tokio::test]
async fn a_refused_instruction_tells_the_user() {
    let chat = Chat::launched();
    chat.write_script(on(
        "instruct",
        vec![event(
            "refused",
            json!({"instruction":"$id","message":"no room"}),
        )],
    ));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    let alert = not_sent(&client, &id).await;
    assert_eq!(alert["kind"], "failed");
    assert_eq!(alert["message"], "지시를 보내지 못했습니다: no room");
}

#[tokio::test]
async fn a_steer_the_user_stopped_comes_back_without_an_alert() {
    let chat = Chat::launched();
    let interrupted = event(
        "turnEnded",
        json!({"turn":"$turn","end":{"type":"interrupted"}}),
    );
    let gate = chat.daemon.home.path().join("gate");
    let returned = event("returned", json!({"instruction":"$id"}));
    chat.write_script(steered(json!([interrupted, {"waitFor":gate}, returned])));
    let client = chat.daemon.client().await;
    let (id, turn) = answering(&chat, &client).await;
    submit(&client, &id, "aside", &format!("steer:{turn}")).await;
    chat.rows_when(|rows| rows.contains(&"aside:unknown".into()))
        .await;
    std::fs::write(&gate, "").expect("gate");
    chat.rows_when(|rows| rows.contains(&"aside:queued".into()))
        .await;
    let task = state(&client, &id, "idle").await;
    assert_ne!(task["attention"]["kind"], "failed", "{task}");
}

fn interrupted() -> Value {
    event(
        "turnEnded",
        json!({"turn":"$turn","end":{"type":"interrupted"}}),
    )
}

fn refuses() -> Value {
    event("refused", json!({"instruction":"$id","message":"no room"}))
}

/// The stop keeps the reservations waiting, not the alert of what is typed afterwards.
#[tokio::test]
async fn a_refusal_after_an_earlier_stop_tells_the_user() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let mut first = held_turn(&gate);
    first.push(interrupted());
    chat.write_script(json!([
        rule("instruct", first),
        rule("instruct", vec![refuses()])
    ]));
    let client = chat.daemon.client().await;
    let (id, _) = answering(&chat, &client).await;
    submit(&client, &id, "b", "queue").await;
    std::fs::write(&gate, "").expect("gate");
    state(&client, &id, "idle").await;
    submit(&client, &id, "late", "send").await;
    chat.rows_when(|rows| rows.contains(&"late:refused".into()))
        .await;
    let alert = not_sent(&client, &id).await;
    assert_eq!(alert["kind"], "failed");
    assert_eq!(alert["message"], "지시를 보내지 못했습니다: no room");
}

/// It outlived the stop inside the tool, so a refusal is the tool's own.
#[tokio::test]
async fn a_steer_the_tool_kept_over_a_stop_tells_the_user_when_refused() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let waiting = event("waiting", json!({"instruction":"$id"}));
    let script = json!([waiting, interrupted(), {"waitFor":gate}, refuses()]);
    chat.write_script(steered(script));
    let client = chat.daemon.client().await;
    let (id, turn) = answering(&chat, &client).await;
    submit(&client, &id, "aside", &format!("steer:{turn}")).await;
    let deadline = std::time::Instant::now() + PATIENCE;
    while chat.record().await["turn"] != Value::Null {
        assert!(std::time::Instant::now() < deadline, "the turn ends");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    std::fs::write(&gate, "").expect("gate");
    chat.rows_when(|rows| rows.contains(&"aside:refused".into()))
        .await;
    let alert = not_sent(&client, &id).await;
    assert_eq!(alert["kind"], "failed");
    assert_eq!(alert["message"], "지시를 보내지 못했습니다: no room");
}

#[tokio::test]
async fn a_late_sign_settles_it() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let mut actions = vec![turn_started(), turn_ended()];
    actions.extend([json!({"waitFor":gate}), accepted()]);
    chat.write_script(on("instruct", actions));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    chat.rows_when(|rows| rows.iter().any(|row| row.ends_with(":unknown")))
        .await;
    std::fs::write(&gate, "").expect("gate");
    chat.rows_when(|rows| rows.iter().all(|row| row.ends_with(":accepted")))
        .await;
    let items = items(&client, &id).await;
    assert_eq!(of_kind(&items, "user").len(), 1);
    // Its turn is over already, so nothing waits for one.
    state(&client, &id, "idle").await;
    assert_eq!(chat.record().await["awaitingTurn"], Value::Null);
}
