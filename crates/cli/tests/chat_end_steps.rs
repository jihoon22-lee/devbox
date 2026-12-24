//! The steps of an ending: what waits for it, what is ended with it, and how one that was cut off
//! goes on.

mod support;

use serde_json::json;
use std::path::Path;
use support::chat::*;
use support::hosts::{alive, gone};

fn nothing_runs(chat: &Chat) -> bool {
    chat.hosts().is_empty() && chat.tools().is_empty()
}

#[tokio::test]
async fn nothing_opens_while_a_task_ends() {
    let chat = Chat::launched();
    let slowly = vec![json!({"sleep":3000}), json!({"exit":0})];
    chat.write_script(on("close", slowly));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    state(&client, &id, "idle").await;
    let other = chat.daemon.client().await;
    let started = chat.received().len();
    let end = ends(&client, "agents.close", &id, false);
    let send = async {
        until("the tool is told to end", || {
            let received = chat.received();
            received.iter().any(|line| line.get("close").is_some())
        })
        .await;
        refused(
            &other,
            "agents.submit",
            submission(&id, "late", text("late"), "send"),
        )
        .await
    };
    let (closed, (code, _)) = tokio::join!(end, send);
    assert_eq!(closed["state"], "closed");
    assert_eq!(code, "agents.bad_state");
    until("nothing runs", || nothing_runs(&chat)).await;
    let received = chat.received();
    let later = &received[started..];
    assert!(
        later.iter().all(|line| line.get("argv").is_none()),
        "{later:?}"
    );
    assert_eq!(chat.told(), ["go"]);
}

#[tokio::test]
async fn a_confirmed_reopening_ends_what_it_named() {
    let chat = Chat::launched();
    let sleep = json!({"spawn":["sleep","300"]});
    chat.write_script(json!([
        {"on":"instruct","do":[accepted(), turn_started(), sleep]},
        {"on":"interrupt","do":[]},
    ]));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    turn_open(&chat).await;
    until("it left a server", || !chat.spawned().is_empty()).await;
    let server = chat.spawned()[0];
    let turn = chat.record().await["turn"]["id"].clone();
    let params = json!({"id":id,"generation":1,"what":{"type":"turn","turn":turn}});
    call(&client, "agents.interrupt", params).await;
    let reopen = |stop: bool| json!({"id":id,"generation":1,"stopRunning":stop});
    let early = refused(&client, "agents.reopen", reopen(false)).await;
    assert_eq!(early.0, "agents.turn_running", "it may still stop");
    // As if ten seconds had passed.
    chat.execute("UPDATE agents_chats SET body=json_set(body,'$.stopping',0)")
        .await;
    let (code, left) = refused(&client, "agents.reopen", reopen(false)).await;
    assert_eq!(code, "agents.work_running");
    assert_eq!(left["items"], json!(["sleep 300"]));
    assert!(alive(server));
    assert_eq!(get(&client, &id).await["chat"]["generation"], 1);
    chat.write_script(json!([]));
    let task = call(&client, "agents.reopen", reopen(true)).await;
    assert_eq!(task["chat"]["generation"], 2);
    gone(server).await;
    task_when(&client, &id, |task| task["chat"]["process"] == "on").await;
}

#[tokio::test]
async fn a_teardown_that_writes_a_log_ends_after_one_more_yes() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    // The log beside the folder outlives it.
    let config = "[agent]\nteardown=['echo x >> teardown.log; echo x >> \"$HOME/teardowns\"']\n";
    let project = project(&chat, &client, &[(".devbox/devbox.toml", config)]).await;
    let id = start(&client, in_worktree(&project)).await;
    state(&client, &id, "idle").await;
    let params = ending(&client, "agents.discard", &id, false).await;
    let (code, _) = refused(&client, "agents.discard", params).await;
    assert_eq!(code, "agents.state_changed");
    let task = get(&client, &id).await;
    assert_eq!(
        (&task["state"], &task["chat"]["process"]),
        (&json!("review"), &json!("off"))
    );
    let closed = ends(&client, "agents.discard", &id, false).await;
    assert_eq!(closed["state"], "closed");
    let log = std::fs::read_to_string(chat.daemon.home.path().join("teardowns"));
    assert_eq!(log.expect("log"), "x\n");
}

#[tokio::test]
async fn an_unreadable_conversation_can_be_ended() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    chat.write_script(on("instruct", held_turn(&gate)));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    turn_open(&chat).await;
    submit(&client, &id, "later", "queue").await;
    chat.execute("UPDATE agents_chats SET body='{'").await;
    let left = still_runs(&client, "agents.close", &id).await;
    assert_eq!(left["known"], false, "{left}");
    assert!(!nothing_runs(&chat));
    let closed = ends(&client, "agents.close", &id, true).await;
    assert_eq!(closed["state"], "closed");
    assert_eq!(closed["chat"]["waiting"], 0);
    until("nothing runs", || nothing_runs(&chat)).await;
    let rows = chat.rows().await;
    assert!(rows.contains(&"later:withdrawn".to_owned()), "{rows:?}");
}

#[tokio::test]
async fn a_failed_merge_keeps_the_conversation() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    chat.write_script(on("instruct", held_turn(&gate)));
    let client = chat.daemon.client().await;
    let project = project(&chat, &client, &[("shared", "before\n")]).await;
    let id = start(&client, in_worktree(&project)).await;
    let task = state(&client, &id, "running").await;
    turn_open(&chat).await;
    submit(&client, &id, "later", "queue").await;
    let folder = task["worktreePath"].as_str().expect("work folder");
    let repo = chat.daemon.home.path().join("projects/app");
    for (folder, words) in [(Path::new(folder), "theirs\n"), (&repo, "ours\n")] {
        std::fs::write(folder.join("shared"), words).expect("file");
        chat.daemon.git(folder, &["commit", "-qam", "change"]);
    }
    let left = still_runs(&client, "agents.merge", &id).await;
    assert_eq!(left["turn"], true);
    let params = ending(&client, "agents.merge", &id, true).await;
    let (code, _) = refused(&client, "agents.merge", params).await;
    assert_eq!(code, "agents.conflict");
    let task = get(&client, &id).await;
    assert_eq!(task["state"], "review");
    assert_eq!(task["chat"]["process"], "off");
    assert!(task["attention"].is_null(), "{task}");
    let record = chat.record().await;
    assert_eq!(record["paused"], "user");
    assert!(record["failure"].is_null());
    until("nothing runs", || nothing_runs(&chat)).await;
    chat.write_script(json!([]));
    submit(&client, &id, "B", "send").await;
    chat.rows_when(|rows| rows.contains(&"B:accepted".to_owned()))
        .await;
    let task = state(&client, &id, "idle").await;
    assert_eq!(task["chat"]["generation"], 2);
    let after = chat.record().await;
    assert_eq!(after["conversation"]["id"], record["conversation"]["id"]);
    assert_eq!(chat.told(), ["hi", "B"], "what waited waits on");
}

#[tokio::test]
async fn a_stop_between_ending_and_closing_can_be_repeated() {
    let mut chat = Chat::faulted("close.stopped");
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    state(&client, &id, "idle").await;
    let params = json!({"id":id,"stopRunning":false});
    let cut = client.raw_call("agents.close", params, None).await;
    assert!(cut.is_err(), "the daemon ended itself");
    chat.dies().await;
    chat.relaunch();
    let client = chat.daemon.client().await;
    let task = get(&client, &id).await;
    assert_eq!(task["state"], "idle");
    assert_eq!(task["chat"]["process"], "off");
    assert!(nothing_runs(&chat));
    let closed = ends(&client, "agents.close", &id, false).await;
    assert_eq!(closed["state"], "closed");
}

#[tokio::test]
async fn a_refused_ending_lets_go() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    chat.write_script(held(&gate, 1));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    turn_open(&chat).await;
    submit(&client, &id, "next", "queue").await;
    still_runs(&client, "agents.close", &id).await;
    std::fs::write(&gate, "").expect("gate");
    // What waited goes out as if nobody had asked.
    chat.rows_when(|rows| rows.contains(&"next:accepted".to_owned()))
        .await;
    let items = items_when(&client, &id, |items| of_kind(items, "answer").len() == 2).await;
    assert!(notices(&items, "toolEnded").is_empty());
    state(&client, &id, "idle").await;
}
