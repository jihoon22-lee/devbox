//! The settings of a conversation with the scripted tool: what a window reads and asks.

use super::chat::*;
use devbox_cli::client::Client;
use serde_json::{Value, json};
use std::{path::Path, time::Instant};

pub async fn conversation(client: &Client, id: &str) -> Value {
    call(client, "agents.conversation", json!({"id":id})).await
}

/// The conversation once `ready` holds.
pub async fn conversation_when(client: &Client, id: &str, ready: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let read = conversation(client, id).await;
        if ready(&read) {
            return read;
        }
        assert!(Instant::now() < deadline, "not in time: {read}");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

/// Once the tool of `generation` is open.
pub async fn on_in(client: &Client, id: &str, generation: u32) -> Value {
    conversation_when(client, id, |read| {
        read["generation"] == generation && read["process"] == "on"
    })
    .await
}

pub fn set(key: &str, value: Value) -> Value {
    json!({"type":"set","key":key,"value":value})
}

pub fn cancel(key: &str) -> Value {
    json!({"type":"cancel","key":key})
}

/// The parameters of a change made from what the window shows now. `more` are the user's answers.
pub async fn configuration(client: &Client, id: &str, change: Value, more: Value) -> Value {
    let shown = conversation(client, id).await;
    let mut params = json!({"id":id,"generation":shown["generation"],
        "version":shown["settingsVersion"],"change":change});
    for (name, value) in more.as_object().expect("answers") {
        params[name] = value.clone();
    }
    params
}

pub async fn configure(client: &Client, id: &str, change: Value, more: Value) -> Value {
    let params = configuration(client, id, change, more).await;
    call(client, "agents.configure", params).await
}

/// The code and detail of the refusal; it leaves what is chosen as it was.
pub async fn not_configured(
    client: &Client,
    id: &str,
    change: Value,
    more: Value,
) -> (String, Value) {
    let before = conversation(client, id).await;
    let params = configuration(client, id, change, more).await;
    let refusal = refused(client, "agents.configure", params).await;
    let after = conversation(client, id).await;
    for kept in ["chosen", "settingsVersion", "generation"] {
        assert_eq!(after[kept], before[kept], "{kept} after {refusal:?}");
    }
    refusal
}

/// `state` and value of the only change that waits.
pub fn pending(conversation: &Value) -> (String, Value) {
    let rows = conversation["pending"].as_array().expect("pending");
    assert_eq!(rows.len(), 1, "{conversation}");
    let state = rows[0]["state"].as_str().expect("state");
    (state.to_owned(), rows[0]["value"].clone())
}

pub fn settled(conversation: &Value) -> bool {
    conversation["pending"] == json!([])
}

/// The kinds of the commands the tools were given, in their order.
pub fn given(chat: &Chat) -> Vec<String> {
    let received = chat.received();
    received
        .iter()
        .filter_map(|line| line["command"]["type"].as_str().map(str::to_owned))
        .collect()
}

/// The values the tools were told with a `set` of their own.
pub fn sets(chat: &Chat) -> Vec<Value> {
    let received = chat.received();
    let commands = received.iter().map(|line| &line["command"]);
    commands
        .filter(|command| command["type"] == "set")
        .map(|command| command["value"].clone())
        .collect()
}

/// What each tool was opened with, in their order.
pub fn opens(chat: &Chat) -> Vec<Value> {
    let received = chat.received();
    let opened = received.iter().filter_map(|line| line.get("open"));
    opened.cloned().collect()
}

/// The model of each instruction, in their order.
pub fn models(chat: &Chat) -> Vec<Value> {
    let received = chat.received();
    let commands = received.iter().map(|line| &line["command"]);
    commands
        .filter(|command| command["type"] == "instruct")
        .map(|command| command["settings"]["model"].clone())
        .collect()
}

pub fn rule(on: &str, actions: Vec<Value>) -> Value {
    json!({"on":on,"do":actions})
}

pub fn reported(value: Value) -> Value {
    event("reported", value)
}

pub fn lift(gate: &Path) {
    std::fs::write(gate, "").expect("gate");
}

/// Starts a conversation with the given chosen values, once its tool is open.
pub async fn opened_with(chat: &Chat, client: &Client, settings: Value) -> String {
    let mut request = chat.request("");
    request["settings"] = settings;
    let id = start(client, request).await;
    on_in(client, &id, 1).await;
    id
}

/// Submits in the present generation.
pub async fn submit_now(client: &Client, id: &str, words: &str, how: &str) -> Value {
    let mut params = submission(id, words, text(words), how);
    params["generation"] = conversation(client, id).await["generation"].clone();
    call(client, "agents.submit", params).await
}

pub async fn accepted_as(chat: &Chat, instruction: &str) {
    let row = format!("{instruction}:accepted");
    chat.rows_when(|rows| rows.contains(&row)).await;
}

/// [계속] in the present generation.
pub async fn resuming(client: &Client, id: &str) -> Value {
    let generation = conversation(client, id).await["generation"].clone();
    json!({"id":id,"generation":generation,"change":{"type":"resume"}})
}
