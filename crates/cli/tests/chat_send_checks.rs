//! What is refused before it reaches the tool, and what the tool was not told when the daemon or
//! the tool ended at once.

mod support;

use devbox_cli::client::Client;
use serde_json::{Value, json};
use support::chat::*;

/// A conversation whose first instruction the tool has and has not answered.
async fn sending(chat: &Chat, client: &Client) -> (String, Vec<String>) {
    let never = chat.daemon.home.path().join("never");
    chat.write_script(on("instruct", vec![json!({"waitFor":never})]));
    let id = chat.start(client, "go").await;
    let rows = chat
        .rows_when(|rows| rows.iter().any(|row| row.ends_with(":sending")))
        .await;
    until("the tool has it", || chat.told().len() == 1).await;
    (id, rows)
}

#[tokio::test]
async fn an_instruction_being_sent_cannot_be_edited() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let (id, rows) = sending(&chat, &client).await;
    let lines = chat.received().len();
    let first = rows[0].trim_end_matches(":sending");
    let edit = json!({"id":id,"generation":1,
        "change":{"type":"edit","instruction":first,"version":1,"content":text("new")}});
    let (code, _) = refused(&client, "agents.queue", edit).await;
    assert_eq!(code, "agents.instruction_changed");
    assert_eq!(chat.rows().await, rows);
    assert_eq!(chat.received().len(), lines);
}

#[tokio::test]
async fn an_unlisted_command_is_not_sent() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let (id, rows) = sending(&chat, &client).await;
    let lines = chat.received().len();
    let command = json!({"type":"command","name":"nope","args":""});
    let params = submission(&id, "c", command, "queue");
    let (code, detail) = refused(&client, "agents.submit", params).await;
    assert_eq!(code, "agents.command_unknown");
    assert_eq!(detail["name"], "nope", "{detail}");
    assert_eq!(chat.rows().await, rows);
    assert_eq!(chat.received().len(), lines);
}

#[tokio::test]
async fn a_slash_text_is_not_sent() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let mut held = held_turn(&gate);
    held.push(turn_ended());
    chat.write_script(on("instruct", held));
    let client = chat.daemon.client().await;

    let request = chat.request("/compact");
    let (code, _) = refused(&client, "agents.start", request).await;
    assert_eq!(code, "agents.text_may_be_command");
    let tasks = call(&client, "agents.list", json!({})).await;
    assert_eq!(tasks["items"], json!([]));

    let id = chat.start(&client, "go").await;
    let open = items_when(&client, &id, |items| {
        !items.is_empty() && items[0]["turn"] != Value::Null
    })
    .await;
    let turn = format!("steer:{}", open[0]["turn"].as_str().expect("turn"));
    submit(&client, &id, "a", "queue").await;
    let (rows, lines) = (chat.rows().await, chat.received().len());
    for (number, words) in ["/compact", " \n/compact", "\n\t/usage"]
        .into_iter()
        .enumerate()
    {
        for how in ["send", "queue", turn.as_str()] {
            let params = submission(&id, &format!("s{number}"), text(words), how);
            let (code, _) = refused(&client, "agents.submit", params).await;
            assert_eq!(code, "agents.text_may_be_command", "{words:?} {how}");
        }
        let edit = json!({"id":id,"generation":1,
            "change":{"type":"edit","instruction":"a","version":1,"content":text(words)}});
        let (code, _) = refused(&client, "agents.queue", edit).await;
        assert_eq!(code, "agents.text_may_be_command", "{words:?} edit");
    }
    assert_eq!(chat.rows().await, rows);
    assert_eq!(chat.received().len(), lines);
    let params = submission(&id, "path", text("경로는 /tmp"), "queue");
    let path = call(&client, "agents.submit", params).await;
    assert_eq!(path["state"], "queued");
    std::fs::write(&gate, "").expect("gate");
    until("it is sent", || {
        chat.told().contains(&"경로는 /tmp".to_owned())
    })
    .await;
}

#[tokio::test]
async fn a_stop_before_sending_leaves_it_sending() {
    let mut chat = Chat::new();
    chat.daemon
        .extra_env
        .push(("DEVBOX_TEST_FAULT".into(), "send.stored".into()));
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    chat.start(&client, "go").await;
    let mut daemon = chat.daemon.child.take().expect("daemon");
    let deadline = std::time::Instant::now() + PATIENCE;
    while daemon.0.try_wait().expect("daemon").is_none() {
        assert!(std::time::Instant::now() < deadline, "the daemon stops");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let rows = chat.rows().await;
    assert!(rows[0].ends_with(":sending"), "{rows:?}");
    assert_eq!(instructs(&chat.received()), 0);
}

/// Holds the daemon still while `script` runs, so that all of it arrives in one batch.
async fn at_once(chat: &Chat, actions: Vec<Value>) -> String {
    at_once_with(chat, actions, Value::Null).await
}

/// [`at_once`], with a rule for a later line.
async fn at_once_with(chat: &Chat, mut actions: Vec<Value>, later: Value) -> String {
    let home = chat.daemon.home.path();
    let (go, done) = (home.join("go"), home.join("done"));
    actions.insert(0, json!({"waitFor":go}));
    let last = json!({"spawn":["touch", done]});
    let exit = actions
        .iter()
        .position(|action| action.get("exit").is_some());
    actions.insert(exit.unwrap_or(actions.len()), last);
    let mut script = on("open", actions);
    if !later.is_null() {
        script.as_array_mut().expect("rules").push(later);
    }
    chat.write_script(script);
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    until("the tool was asked to open", || {
        chat.received()
            .iter()
            .any(|line| line.get("open").is_some())
    })
    .await;
    let tools = chat.tools();
    assert!(!tools.is_empty(), "the tool runs");
    let daemon = chat.daemon.child.as_ref().expect("daemon");
    let daemon = nix::unistd::Pid::from_raw(daemon.0.id() as i32);
    nix::sys::signal::kill(daemon, nix::sys::signal::Signal::SIGSTOP).expect("stop");
    std::fs::write(&go, "").expect("go");
    until("the tool said it all", || done.exists()).await;
    if exit.is_some() {
        // Gone and reaped: a tool that is still ending would take what is written to it.
        until("the tool is gone", || {
            tools
                .iter()
                .all(|pid| !std::path::Path::new(&format!("/proc/{pid}")).exists())
        })
        .await;
    } else {
        // The host has to have read the lines.
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    nix::sys::signal::kill(daemon, nix::sys::signal::Signal::SIGCONT).expect("go on");
    id
}

fn opened() -> Value {
    event(
        "opened",
        json!({"conversation":"$id","version":"1.0.0","replaced":false}),
    )
}

#[tokio::test]
async fn a_tool_that_opens_and_ends_at_once_was_told_nothing() {
    let chat = Chat::launched();
    let id = at_once(&chat, vec![opened(), json!({"exit":0})]).await;
    let client = chat.daemon.client().await;
    let task = task_when(&client, &id, |task| task["chat"]["process"] == "off").await;
    assert_eq!(task["state"], "idle");
    assert_eq!(task["reason"], Value::Null);
    assert_eq!(task["attention"]["kind"], "failed");
    assert_eq!(
        task["attention"]["message"],
        "도구가 종료되어 지시를 보내지 못했습니다"
    );
    assert_eq!(task["chat"]["waiting"], 1);
    let rows = chat.rows().await;
    assert!(rows[0].ends_with(":queued"), "{rows:?}");
    assert_eq!(chat.record().await["paused"], "ended");
    assert_eq!(instructs(&chat.received()), 0);
    assert!(of_kind(&items(&client, &id).await, "notice").is_empty());
}

#[tokio::test]
async fn a_turn_of_the_tool_right_after_opening_does_not_unconfirm_the_first_instruction() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let actions = vec![
        opened(),
        event(
            "turnStarted",
            json!({"turn":"own","by":"tool","quiet":false}),
        ),
        event(
            "turnEnded",
            json!({"turn":"own","end":{"type":"completed"}}),
        ),
    ];
    let later = json!({"on":"instruct","do":[{"waitFor":gate}, accepted(),
        turn_started(), turn_ended()]});
    let id = at_once_with(&chat, actions, later).await;
    let client = chat.daemon.client().await;
    until("it goes out", || chat.told().len() == 1).await;
    let rows = chat.rows().await;
    assert!(rows[0].ends_with(":sending"), "{rows:?}");
    let task = get(&client, &id).await;
    assert_eq!(task["state"], "running");
    assert_eq!(task["attention"], Value::Null);
    assert_eq!(chat.record().await["awaitingTurn"], Value::Null);
    std::fs::write(&gate, "").expect("gate");
    state(&client, &id, "idle").await;
    let rows = chat.rows().await;
    assert!(rows[0].ends_with(":accepted"), "{rows:?}");
    assert_eq!(chat.record().await["awaitingTurn"], Value::Null);
}
