//! Opening a conversation again, with a real daemon, real hosts and the scripted tool.

mod support;

use serde_json::{Value, json};
use support::chat::*;

async fn reopen(client: &devbox_cli::client::Client, id: &str, generation: u32) -> Value {
    let params = json!({"id":id,"generation":generation});
    call(client, "agents.reopen", params).await
}

async fn refusal(client: &devbox_cli::client::Client, id: &str, generation: u32) -> String {
    let params = json!({"id":id,"generation":generation});
    refused(client, "agents.reopen", params).await.0
}

/// Once the tool of `generation` is open.
async fn opened_as(client: &devbox_cli::client::Client, id: &str, generation: u32) -> Value {
    task_when(client, id, |task| {
        task["chat"]["generation"] == generation && task["chat"]["process"] == "on"
    })
    .await
}

async fn closed(client: &devbox_cli::client::Client, id: &str) -> Value {
    task_when(client, id, |task| task["chat"]["process"] == "off").await
}

async fn resume(client: &devbox_cli::client::Client, id: &str, generation: u32) {
    let params = json!({"id":id,"generation":generation,"change":{"type":"resume"}});
    call(client, "agents.queue", params).await;
}

async fn send(client: &devbox_cli::client::Client, id: &str, words: &str, generation: u32) {
    let mut params = submission(id, words, text(words), "send");
    params["generation"] = json!(generation);
    call(client, "agents.submit", params).await;
}

/// What each tool was opened with, in their order.
fn opens(chat: &Chat) -> Vec<Value> {
    let received = chat.received();
    received
        .iter()
        .filter_map(|line| line.get("open").cloned())
        .collect()
}

/// The first line of each tool: its arguments and variables.
fn starts(chat: &Chat) -> Vec<Value> {
    let mut lines = chat.received();
    lines.retain(|line| line.get("argv").is_some());
    lines
}

/// Changes what the tool kept of its conversation.
fn tool_kept(chat: &Chat, change: impl FnOnce(&mut Value)) {
    let mut path = chat.script.clone().into_os_string();
    path.push(".state.json");
    let kept = std::fs::read_to_string(&path).expect("state of the tool");
    let mut kept: Value = serde_json::from_str(&kept).expect("JSON");
    change(&mut kept);
    std::fs::write(path, kept.to_string()).expect("state of the tool");
}

fn tool_has(chat: &Chat, instruction: &str) {
    tool_kept(chat, |kept| {
        kept["accepted"]
            .as_array_mut()
            .expect("accepted")
            .push(json!(instruction));
    });
}

fn synthetic_file(chat: &Chat, name: &str, content: Option<&str>) {
    let folder = chat.folder.join(".synthetic");
    std::fs::create_dir_all(&folder).expect("folder");
    match content {
        Some(content) => std::fs::write(folder.join(name), content).expect("file"),
        None => std::fs::remove_file(folder.join(name)).expect("file"),
    }
}

fn opens_and_leaves() -> Value {
    let said = json!({"conversation":"$id","version":"1.0.0","replaced":false});
    on("open", vec![event("opened", said), json!({"exit":0})])
}

fn answers_and_leaves() -> Value {
    let actions = vec![accepted(), turn_started(), turn_ended(), json!({"exit":0})];
    on("instruct", actions)
}

async fn stops_at_start_stored() {
    let mut chat = Chat::faulted("start.stored");
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    drop(client);
    chat.dies().await;
    chat.relaunch();
    let client = chat.daemon.client().await;
    let task = state(&client, &id, "failed").await;
    assert_eq!(task["reason"], "start_failed");
    assert!(chat.rows().await[0].ends_with(":queued"));
    reopen(&client, &id, 1).await;
    opened_as(&client, &id, 2).await;
    resume(&client, &id, 2).await;
    chat.rows_when(|rows| rows[0].ends_with(":accepted")).await;
    state(&client, &id, "idle").await;
    assert_eq!(instructs(&chat.received()), 1);
}

async fn stops_at_reopen_stored() {
    let mut chat = Chat::faulted("reopen.stored");
    chat.write_script(opens_and_leaves());
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "").await;
    closed(&client, &id).await;
    chat.write_script(json!([]));
    let params = submission(&id, "go", text("go"), "send");
    // The daemon ends right after its answer, which may be lost with it.
    let _ = client.raw_call("agents.submit", params, None).await;
    drop(client);
    chat.dies().await;
    chat.relaunch();
    let client = chat.daemon.client().await;
    let task = state(&client, &id, "failed").await;
    assert_eq!(task["reason"], "start_failed");
    assert_eq!(task["chat"]["generation"], 2);
    assert_eq!(chat.rows().await, ["go:queued"]);
    reopen(&client, &id, 2).await;
    opened_as(&client, &id, 3).await;
    resume(&client, &id, 3).await;
    chat.rows_when(|rows| rows == ["go:accepted"]).await;
    state(&client, &id, "idle").await;
    assert_eq!(instructs(&chat.received()), 1);
}

#[tokio::test]
async fn the_two_stop_points_that_need_reopening() {
    stops_at_start_stored().await;
    stops_at_reopen_stored().await;
}

#[tokio::test]
async fn a_tool_that_dies_in_a_turn_sends_nothing_by_itself() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let actions = vec![turn_started(), json!({"waitFor":gate}), json!({"exit":1})];
    chat.write_script(on("instruct", actions));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    turn_open(&chat).await;
    submit(&client, &id, "A", "queue").await;
    std::fs::write(&gate, "").expect("gate");
    state(&client, &id, "failed").await;
    let rows = chat.rows().await;
    assert!(
        rows[0].ends_with(":unknown") && rows[1] == "A:queued",
        "{rows:?}"
    );
    assert_eq!(chat.record().await["paused"], "ended");
    let params = submission(&id, "B", text("B"), "send");
    let (code, _) = refused(&client, "agents.submit", params).await;
    assert_eq!(code, "agents.chat_off");
    let params = json!({"id":id,"generation":1,"change":{"type":"resume"}});
    let (code, _) = refused(&client, "agents.queue", params).await;
    assert_eq!(code, "agents.chat_off");
    chat.write_script(json!([]));
    let task = reopen(&client, &id, 1).await;
    assert_ne!(task["state"], "failed", "{task}");
    opened_as(&client, &id, 2).await;
    assert_eq!(instructs(&chat.received()), 1);
    send(&client, &id, "B", 2).await;
    chat.rows_when(|rows| rows.iter().any(|row| row == "B:accepted"))
        .await;
    state(&client, &id, "idle").await;
    assert_eq!(chat.told(), ["go", "B"]);
    assert!(chat.rows().await.contains(&"A:queued".to_owned()));
}

async fn a_stop_that_is_not_answered() {
    let chat = Chat::launched();
    chat.write_script(json!([
        {"on":"instruct","do":[accepted(), turn_started()]},
        {"on":"interrupt","do":[]},
    ]));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    turn_open(&chat).await;
    let turn = chat.record().await["turn"]["id"].clone();
    let params = json!({"id":id,"generation":1,"what":{"type":"turn","turn":turn}});
    call(&client, "agents.interrupt", params).await;
    submit(&client, &id, "A", "queue").await;
    assert_eq!(refusal(&client, &id, 1).await, "agents.turn_running");
    // As if ten seconds had passed.
    chat.execute("UPDATE agents_chats SET body=json_set(body,'$.stopping',0)")
        .await;
    chat.write_script(json!([]));
    reopen(&client, &id, 1).await;
    opened_as(&client, &id, 2).await;
    assert_eq!(chat.record().await["paused"], "ended");
    assert_eq!(chat.told(), ["go"]);
    resume(&client, &id, 2).await;
    chat.rows_when(|rows| rows.iter().any(|row| row == "A:accepted"))
        .await;
    assert_eq!(chat.told(), ["go", "A"]);
}

async fn an_instruction_without_a_word() {
    let chat = Chat::launched();
    chat.write_script(on("instruct", Vec::new()));
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    send(&client, &id, "X", 1).await;
    until("the tool has X", || chat.told() == ["X"]).await;
    submit(&client, &id, "A", "queue").await;
    assert_eq!(refusal(&client, &id, 1).await, "agents.turn_running");
    // As if thirty seconds had passed.
    chat.execute("UPDATE agents_instructions SET body=json_set(body,'$.atMs',0) WHERE id='X'")
        .await;
    tool_has(&chat, "X");
    chat.write_script(json!([]));
    reopen(&client, &id, 1).await;
    opened_as(&client, &id, 2).await;
    chat.rows_when(|rows| rows.iter().any(|row| row == "X:accepted"))
        .await;
    assert_eq!(chat.rows().await, ["X:accepted", "A:queued"]);
    assert_eq!(chat.record().await["paused"], "ended");
    assert_eq!(chat.told(), ["X"]);
}

#[tokio::test]
async fn reopening_never_sends_what_waits() {
    a_stop_that_is_not_answered().await;
    an_instruction_without_a_word().await;
}

/// The turn of X ends without a word on X, with A reserved. `found`: the tool's history has X.
async fn checks_a_delivery(found: bool) {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let actions = vec![turn_started(), json!({"waitFor":gate}), turn_ended()];
    chat.write_script(on("instruct", actions));
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    send(&client, &id, "X", 1).await;
    turn_open(&chat).await;
    submit(&client, &id, "A", "queue").await;
    std::fs::write(&gate, "").expect("gate");
    chat.rows_when(|rows| rows.iter().any(|row| row == "X:unknown"))
        .await;
    state(&client, &id, "idle").await;
    tool_has(&chat, "X");
    if !found {
        synthetic_file(&chat, "recall.json", Some(r#"{"unsettled":[]}"#));
    }
    chat.write_script(json!([]));
    reopen(&client, &id, 1).await;
    opened_as(&client, &id, 2).await;
    let expected = if found { json!(["X"]) } else { json!([]) };
    assert_eq!(opens(&chat)[1]["unsettled"], expected);
    let row = if found { "X:accepted" } else { "X:unknown" };
    chat.rows_when(|rows| rows.iter().any(|one| one == row))
        .await;
    assert_eq!(chat.record().await["paused"], "ended");
    assert_eq!(instructs(&chat.received()), 1);
    if found {
        assert_eq!(of_kind(&items(&client, &id).await, "user").len(), 1);
    }
}

#[tokio::test]
async fn checking_a_delivery_sends_nothing() {
    checks_a_delivery(true).await;
    checks_a_delivery(false).await;
}

#[tokio::test]
async fn a_closed_chat_opens_for_an_instruction() {
    let chat = Chat::launched();
    chat.write_script(answers_and_leaves());
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    closed(&client, &id).await;
    send(&client, &id, "B", 1).await;
    chat.rows_when(|rows| rows.iter().any(|row| row == "B:accepted"))
        .await;
    // Its tool leaves again, and a reservation opens it like a send.
    closed(&client, &id).await;
    chat.write_script(json!([]));
    let mut params = submission(&id, "C", text("C"), "queue");
    params["generation"] = json!(2);
    call(&client, "agents.submit", params).await;
    chat.rows_when(|rows| rows.iter().any(|row| row == "C:accepted"))
        .await;
    state(&client, &id, "idle").await;
    opened_as(&client, &id, 3).await;
    let first = opens(&chat)[0]["fresh"].clone();
    let argv = starts(&chat)[1]["argv"].clone();
    assert_eq!(argv[1], "--resume", "{argv}");
    assert_eq!(argv[2], first);
    assert_eq!(chat.told(), ["go", "B", "C"]);
}

#[tokio::test]
async fn reopening_asks_what_the_tool_kept() {
    let chat = Chat::launched();
    chat.write_script(on("instruct", vec![json!({"exit":1})]));
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    send(&client, &id, "X", 1).await;
    state(&client, &id, "failed").await;
    assert_eq!(chat.rows().await, ["X:unknown"]);
    chat.write_script(json!([]));
    synthetic_file(&chat, "environment", Some("kept-value"));
    let cases = [
        (Some(r#"{"unsettled":[]}"#), json!([])),
        (None, json!(["X"])),
        (Some("{"), json!(["X"])),
    ];
    for (number, (recall, unsettled)) in (1..).zip(cases) {
        match recall {
            Some(recall) => synthetic_file(&chat, "recall.json", Some(recall)),
            None => synthetic_file(&chat, "recall.json", None),
        }
        reopen(&client, &id, number).await;
        opened_as(&client, &id, number + 1).await;
        let at = number as usize;
        assert_eq!(opens(&chat)[at]["unsettled"], unsettled, "{number}");
        assert_eq!(starts(&chat)[at]["settings"], "kept-value");
        assert_eq!(chat.rows().await, ["X:unknown"]);
    }
    assert!(chat.log().contains("InvalidData"));
}

async fn another_one_after_an_instruction() {
    let chat = Chat::launched();
    chat.write_script(answers_and_leaves());
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    closed(&client, &id).await;
    let said = json!({"type":"otherConversation"});
    chat.write_script(on("open", vec![event("openFailed", said)]));
    send(&client, &id, "B", 1).await;
    let task = state(&client, &id, "failed").await;
    assert_eq!(task["reason"], "open_failed");
    chat.rows_when(|rows| rows.iter().any(|row| row == "B:queued"))
        .await;
    assert_eq!(chat.record().await["paused"], "ended");
    closed(&client, &id).await;
    assert_eq!(chat.told(), ["go"]);
}

async fn another_one_before_any_instruction() {
    let chat = Chat::launched();
    chat.write_script(opens_and_leaves());
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "").await;
    closed(&client, &id).await;
    let before = chat.record().await["conversation"]["id"].clone();
    tool_kept(&chat, |kept| kept["conversation"] = json!("other"));
    chat.write_script(json!([]));
    reopen(&client, &id, 1).await;
    opened_as(&client, &id, 2).await;
    assert_ne!(chat.record().await["conversation"]["id"], before);
    let items = items_when(&client, &id, |items| !items.is_empty()).await;
    assert_eq!(notices(&items, "newConversation").len(), 1);
    assert_eq!(instructs(&chat.received()), 0);
}

#[tokio::test]
async fn another_conversation_is_never_continued() {
    another_one_after_an_instruction().await;
    another_one_before_any_instruction().await;
}

#[tokio::test]
async fn what_cannot_be_opened_says_so() {
    let mut chat = Chat::new();
    chat.fake(
        "git",
        "#!/bin/sh\ncase \" $* \" in *\" worktree add \"*) exit 1;; esac\nexec /usr/bin/git \"$@\"\n",
    );
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let project = project(&chat, &client, &[]).await;
    let never = start(&client, in_worktree(&project)).await;
    state(&client, &never, "failed").await;
    assert_eq!(
        refusal(&client, &never, 0).await,
        "agents.resume_unavailable"
    );

    chat.write_script(on("instruct", vec![accepted(), turn_started()]));
    let id = chat.opened(&client).await;
    assert_eq!(refusal(&client, &id, 1).await, "agents.chat_open");
    assert_eq!(refusal(&client, &id, 2).await, "agents.chat_changed");
    send(&client, &id, "go", 1).await;
    state(&client, &id, "running").await;
    assert_eq!(refusal(&client, &id, 1).await, "agents.turn_running");
    assert_eq!(starts(&chat).len(), 1);

    chat.write_script(opens_and_leaves());
    let gone = chat.start(&client, "").await;
    closed(&client, &gone).await;
    std::fs::remove_dir_all(&chat.folder).expect("work folder");
    assert_eq!(refusal(&client, &gone, 1).await, "agents.folder_invalid");
    let params = submission(&gone, "lost", text("lost"), "send");
    let (code, _) = refused(&client, "agents.submit", params).await;
    assert_eq!(code, "agents.folder_invalid");
    chat.execute(&format!(
        "UPDATE agents_chats SET body='{{' WHERE id='{gone}'"
    ))
    .await;
    assert_eq!(
        refusal(&client, &gone, 1).await,
        "agents.resume_unavailable"
    );
    assert_eq!(starts(&chat).len(), 2);
    let rows = chat
        .query("SELECT id FROM agents_instructions WHERE id='lost'")
        .await;
    assert!(rows.is_empty(), "nothing was stored");
}
