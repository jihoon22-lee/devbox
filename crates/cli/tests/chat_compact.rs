//! Compacting the context of a conversation, with a real daemon and the scripted tool.

mod support;

use devbox_cli::client::Client;
use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use support::{chat::*, settings::*};

async fn compact(client: &Client, id: &str) {
    let generation = conversation(client, id).await["generation"].clone();
    let params = json!({"id":id,"generation":generation});
    call(client, "agents.compact", params).await;
}

/// Starts its turn when `start` is there and ends it with `end`.
fn compaction(turn: &str, start: &Path, end: &Path) -> Value {
    let started = json!({"turn":turn,"by":"user","quiet":true});
    let ended = json!({"turn":turn,"end":{"type":"completed"}});
    let actions = vec![
        json!({"waitFor":start}),
        event("turnStarted", started),
        json!({"waitFor":end}),
        event("turnEnded", ended),
    ];
    rule("compact", actions)
}

fn compacting(read: &Value) -> bool {
    !read["compacting"].is_null()
}

/// Ends the host of the only tool as if it had crashed.
fn kill_host(chat: &Chat) {
    for host in chat.hosts() {
        kill(Pid::from_raw(host), Signal::SIGKILL).expect("kill the host");
    }
}

#[tokio::test]
async fn compacting_carries_no_setting() {
    let mut chat = Chat::launched();
    // The turn ends with what is said during it.
    chat.write_script(json!([
        rule("instruct", vec![accepted(), turn_started()]),
        rule("steer", vec![accepted(), turn_ended()]),
    ]));
    let client = chat.daemon.client().await;
    let id = opened_with(&chat, &client, json!({"model":"first"})).await;
    submit(&client, &id, "go", "send").await;
    turn_open(&chat).await;
    let read = configure(&client, &id, set("model", json!("second")), json!({})).await;
    let turn = read["turn"]["id"].as_str().expect("turn").to_owned();
    submit(&client, &id, "S", &format!("steer:{turn}")).await;
    accepted_as(&chat, "S").await;
    state(&client, &id, "idle").await;
    assert_eq!(
        conversation(&client, &id).await["carried"],
        json!({"model":"first"})
    );
    compact(&client, &id).await;
    let read = conversation_when(&client, &id, |read| !compacting(read)).await;
    assert_eq!(read["carried"], json!({"model":"first"}));
    assert_eq!(read["chosen"], json!({"model":"second"}));
    submit(&client, &id, "next", "send").await;
    accepted_as(&chat, "next").await;
    state(&client, &id, "idle").await;
    drop(client);
    for again in [false, true] {
        if again {
            chat.terminate(PATIENCE).await;
            chat.relaunch();
        }
        let client = chat.daemon.client().await;
        let read = on_in(&client, &id, 1).await;
        assert_eq!(read["carried"], json!({"model":"second"}));
    }
    // Opened again it has what it was opened with, before anything is said.
    let client = chat.daemon.client().await;
    configure(&client, &id, set("model", json!("third")), json!({})).await;
    kill_host(&chat);
    conversation_when(&client, &id, |read| read["process"] == "off").await;
    call(&client, "agents.reopen", json!({"id":id,"generation":1})).await;
    let read = on_in(&client, &id, 2).await;
    assert_eq!(read["carried"], json!({"model":"third"}));
    assert_eq!(opens(&chat)[1]["settings"], json!({"model":"third"}));
    assert_eq!(given(&chat), ["instruct", "steer", "compact", "instruct"]);
}

#[tokio::test]
async fn compaction_is_quiet_and_holds_the_queue() {
    let chat = Chat::launched();
    let gate = |name: &str| chat.daemon.home.path().join(name);
    chat.write_script(json!([
        compaction("c1", &gate("start-1"), &gate("end-1")),
        compaction("c2", &gate("start-2"), &gate("end-2")),
    ]));
    let client = chat.daemon.client().await;
    let id = opened_with(&chat, &client, json!({"permission":"narrow"})).await;
    submit(&client, &id, "go", "send").await;
    accepted_as(&chat, "go").await;
    let alert = state(&client, &id, "idle").await["attention"].clone();
    assert_eq!(alert["kind"], "idle");
    let in_turn = |turn: &'static str| move |read: &Value| read["turn"]["id"] == turn;

    compact(&client, &id).await;
    let read = conversation(&client, &id).await;
    assert!(compacting(&read) && read["turn"].is_null(), "{read}");
    // A window that lost the answer asks again.
    compact(&client, &id).await;
    lift(&gate("start-1"));
    let read = conversation_when(&client, &id, in_turn("c1")).await;
    assert!(compacting(&read), "{read}");
    compact(&client, &id).await;
    lift(&gate("end-1"));
    conversation_when(&client, &id, |read| !compacting(read)).await;
    let task = state(&client, &id, "idle").await;
    assert_eq!(task["attention"], alert);
    assert_eq!(given(&chat), ["instruct", "compact"]);

    compact(&client, &id).await;
    submit(&client, &id, "A", "queue").await;
    let wide = set("permission", json!("wide"));
    let changed = configure(&client, &id, wide, json!({"widen":true})).await;
    assert_eq!(pending(&changed), ("waiting".into(), json!("wide")));
    tokio::time::sleep(Duration::from_millis(300)).await;
    let read = conversation(&client, &id).await;
    assert!(compacting(&read) && read["generation"] == 1, "{read}");
    lift(&gate("start-2"));
    conversation_when(&client, &id, in_turn("c2")).await;
    assert!(chat.rows().await.contains(&"A:queued".to_owned()));
    lift(&gate("end-2"));
    accepted_as(&chat, "A").await;
    assert_eq!(conversation(&client, &id).await["generation"], 2);
    assert_eq!(given(&chat), ["instruct", "compact", "compact", "instruct"]);
    assert_eq!(chat.told(), ["go", "A"]);
    assert!(notices(&items(&client, &id).await, "compactFailed").is_empty());
}

#[tokio::test]
async fn a_compaction_that_never_starts_lets_the_queue_go() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let failed = event("compactFailed", json!({"message":"not now"}));
    let actions = vec![json!({"waitFor":gate}), failed];
    chat.write_script(json!([rule("compact", actions)]));
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    compact(&client, &id).await;
    submit(&client, &id, "A", "queue").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(chat.rows().await, ["A:queued"]);
    lift(&gate);
    accepted_as(&chat, "A").await;
    state(&client, &id, "idle").await;
    let items = items(&client, &id).await;
    let told = notices(&items, "compactFailed");
    assert_eq!(told.len(), 1, "{items:?}");
    assert_eq!(
        (&told[0]["level"], &told[0]["text"]),
        (&json!("error"), &json!("not now"))
    );
    // It can be asked for again.
    compact(&client, &id).await;
    conversation_when(&client, &id, |read| !compacting(read)).await;
    assert_eq!(given(&chat), ["compact", "instruct", "compact"]);
}

#[tokio::test]
async fn a_tool_that_dies_while_compacting_can_be_used_again() {
    for reserved in [false, true] {
        let chat = Chat::launched();
        chat.write_script(json!([rule("compact", vec![])]));
        let client = chat.daemon.client().await;
        let id = chat.opened(&client).await;
        compact(&client, &id).await;
        until("the tool has it", || given(&chat) == ["compact"]).await;
        if reserved {
            submit(&client, &id, "A", "queue").await;
        }
        kill_host(&chat);
        let read = conversation_when(&client, &id, |read| read["process"] == "off").await;
        assert!(!compacting(&read) && read["failure"].is_null(), "{read}");
        let paused = if reserved {
            json!("ended")
        } else {
            Value::Null
        };
        assert_eq!(read["queue"]["paused"], paused);
        let task = state(&client, &id, "idle").await;
        assert_eq!(task["reason"], Value::Null);
        let items = items(&client, &id).await;
        assert_eq!(notices(&items, "compactFailed").len(), 1, "{items:?}");
        submit(&client, &id, "B", "send").await;
        accepted_as(&chat, "B").await;
        assert_eq!(chat.told(), ["B"]);
        assert_eq!(conversation(&client, &id).await["generation"], 2);
    }
}

#[tokio::test]
async fn a_compaction_without_an_answer_can_be_opened_again() {
    let chat = Chat::launched();
    chat.write_script(json!([rule("compact", vec![])]));
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    compact(&client, &id).await;
    let params = json!({"id":id,"generation":1});
    let (code, _) = refused(&client, "agents.reopen", params.clone()).await;
    assert_eq!(code, "agents.chat_open");
    // As if thirty seconds had passed.
    chat.execute("UPDATE agents_chats SET body=json_set(body,'$.compacting',0)")
        .await;
    call(&client, "agents.reopen", params).await;
    let read = on_in(&client, &id, 2).await;
    assert!(!compacting(&read), "{read}");
    let items = items(&client, &id).await;
    assert_eq!(notices(&items, "compactFailed").len(), 1, "{items:?}");
}
