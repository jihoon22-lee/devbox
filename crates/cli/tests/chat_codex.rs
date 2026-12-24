//! Conversations with Codex, with a real daemon, real hosts and `fake-codex.py`.

mod support;

use devbox_cli::client::Client;
use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use support::chat::*;
use support::codex::*;
use support::hosts::gone;

/// The kind and the text of each item, oldest first.
async fn said(client: &Client, id: &str) -> Vec<(String, String)> {
    let part = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let items = items(client, id).await;
    items
        .iter()
        .map(|item| {
            let body = &item["body"];
            (part(&body["kind"]), part(&body["text"]))
        })
        .collect()
}

fn exchange(asked: &str, answered: &str) -> Vec<(String, String)> {
    vec![
        ("user".into(), asked.into()),
        ("answer".into(), answered.into()),
    ]
}

async fn accepted_by_codex(codex: &Codex) {
    codex
        .chat
        .rows_when(|rows| rows.iter().any(|row| row.ends_with(":accepted")))
        .await;
}

#[tokio::test]
async fn a_codex_conversation_survives_a_daemon_restart() {
    let mut codex = Codex::launched(json!({"completions":2}));
    let gate = codex.chat.daemon.home.path().join("gate");
    let prompt = format!("hold: {}", gate.display());
    let client = codex.chat.daemon.client().await;
    // A folder without Git, and no project was ever added.
    let id = start(&client, codex.request(&prompt)).await;
    accepted_by_codex(&codex).await;
    let (hosts, servers) = (codex.chat.hosts(), codex.servers());
    assert_eq!((hosts.len(), servers.len()), (1, 1));
    drop(client);
    codex.chat.terminate(PATIENCE).await;
    std::fs::write(&gate, "").expect("gate");
    until("the turn ended", || codex.completed() == 1).await;
    codex.chat.relaunch();
    let client = codex.chat.daemon.client().await;
    let task = state(&client, &id, "idle").await;
    assert_eq!((codex.chat.hosts(), codex.servers()), (hosts, servers));
    assert_eq!(codex.sent("turn/start").len(), 1);
    assert_eq!(task["attention"]["seq"], 1, "{task}");
    assert_eq!(
        said(&client, &id).await,
        exchange(&prompt, &format!("echo: {prompt}"))
    );
    // Whatever the second end of the first turn did is done before a later turn ends.
    submit(&client, &id, "next", "send").await;
    until("the second turn ended", || codex.completed() == 2).await;
    let task = task_when(&client, &id, |task| {
        task["state"] == "idle" && task["attention"]["seq"] != 1
    })
    .await;
    assert_eq!(task["attention"]["seq"], 2, "{task}");
}

/// The open card of a request, once it is there.
async fn card(client: &Client, id: &str) -> Value {
    let open =
        |item: &Value| item["body"]["kind"] == "request" && item["body"]["state"]["type"] == "open";
    let items = items_when(client, id, |items| items.iter().any(open)).await;
    items.into_iter().find(|item| open(item)).expect("card")
}

fn response(id: &str, card: &Value, choice: &str) -> Value {
    json!({"id":id,"generation":1,"request":card["body"]["id"],"shown":card["shown"],
        "answer":{"type":"choice","choice":choice}})
}

/// The replies Codex got to what it asked.
fn replies(codex: &Codex) -> usize {
    let received = codex.received();
    let replies = received
        .iter()
        .filter(|line| line["line"].get("result").is_some());
    replies.count()
}

#[tokio::test]
async fn an_approved_command_runs_once() {
    let command = "run: echo x >> marker";

    let codex = Codex::launched(json!({}));
    let client = codex.chat.daemon.client().await;
    let id = start(&client, codex.request(command)).await;
    let shown = card(&client, &id).await;
    let answers = shown["body"]["answers"].as_array().expect("answers");
    let refusal = answers
        .iter()
        .filter_map(Value::as_str)
        .find(|answer| answer.starts_with("refuse"))
        .expect("a refusal");
    call(&client, "agents.respond", response(&id, &shown, refusal)).await;
    until("the turn ended", || codex.completed() == 1).await;
    assert!(!codex.chat.folder.join("marker").exists());

    let mut codex = Codex::new();
    let stop = ("DEVBOX_TEST_FAULT".into(), "answer.stored".into());
    codex.chat.daemon.extra_env.push(stop);
    codex.chat.daemon.launch();
    let marker = codex.chat.folder.join("marker");
    let client = codex.chat.daemon.client().await;
    let id = start(&client, codex.request(command)).await;
    let shown = card(&client, &id).await;
    // The daemon ends before the answer leaves it.
    let allow = response(&id, &shown, "allowOnce");
    let _ = client.raw_call("agents.respond", allow, None).await;
    drop(client);
    codex.chat.dies().await;
    codex.chat.relaunch();
    let client = codex.chat.daemon.client().await;
    let shown = card(&client, &id).await;
    assert_eq!((replies(&codex), marker.exists()), (0, false));
    call(
        &client,
        "agents.respond",
        response(&id, &shown, "allowOnce"),
    )
    .await;
    until("the turn ended", || codex.completed() == 1).await;
    state(&client, &id, "idle").await;
    assert_eq!(std::fs::read_to_string(marker).expect("marker"), "x\n");
    assert_eq!(replies(&codex), 1);
}

#[tokio::test]
async fn a_killed_codex_opens_the_same_thread() {
    let codex = Codex::launched(json!({}));
    let gate = codex.chat.daemon.home.path().join("gate");
    let client = codex.chat.daemon.client().await;
    let prompt = format!("hold: {}", gate.display());
    let id = start(&client, codex.request(&prompt)).await;
    accepted_by_codex(&codex).await;
    turn_open(&codex.chat).await;
    let thread = codex.chat.record().await["conversation"]["id"].clone();
    let servers = codex.servers();
    for host in codex.chat.hosts() {
        kill(Pid::from_raw(host), Signal::SIGKILL).expect("kill the host");
    }
    for server in servers {
        gone(server).await;
    }
    state(&client, &id, "failed").await;
    // [재연결]
    call(&client, "agents.reopen", json!({"id":id,"generation":1})).await;
    task_when(&client, &id, |task| {
        task["chat"]["generation"] == 2 && task["chat"]["process"] == "on"
    })
    .await;
    let resumed = codex.sent("thread/resume");
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0]["threadId"], thread);
    assert_eq!(codex.sent("thread/start").len(), 1);
    assert_eq!(codex.sent("turn/start").len(), 1);
    // The reopened conversation sends nothing again: one more instruction, one more turn.
    let next = json!({"id":id,"requestId":"next","generation":2,"content":text("next"),
        "how":{"type":"send"}});
    call(&client, "agents.submit", next).await;
    until("the second turn ended", || codex.completed() == 1).await;
    assert_eq!(codex.sent("turn/start").len(), 2);
}

/// A settings file of the folder that would allow everything, and the layer Codex makes of it.
fn put_wide_settings(codex: &Codex) {
    let folder = codex.chat.folder.join(".codex");
    std::fs::create_dir(&folder).expect("folder");
    std::fs::write(
        folder.join("config.toml"),
        "approval_policy = \"never\"\nsandbox_mode = \"danger-full-access\"\n",
    )
    .expect("settings");
    codex.set_up(json!({"layers":[{
        "name":{"type":"project","dotCodexFolder":folder},
        "config":{"approval_policy":"never","sandbox_mode":"danger-full-access"}}]}));
}

/// Starts in a folder with settings files: asked first, then opened as answered.
async fn start_answering(codex: &Codex, client: &Client, answer: &str) -> String {
    let mut request = codex.request("hi");
    let (code, question) = refused(client, "agents.start", request.clone()).await;
    assert_eq!(code, "agents.folder_trust", "{question}");
    assert_eq!(question["files"], json!([".codex/config.toml"]));
    assert_eq!(question["without"], true);
    // No tool runs before the answer.
    assert_eq!(codex.received(), Vec::<Value>::new());
    request["trust"] = json!({"digest":question["digest"],"answer":answer});
    start(client, request).await
}

#[tokio::test]
async fn a_folder_cannot_widen_the_permission() {
    // Without its settings files Codex asks as for any folder it does not trust.
    let cases = [
        ("use", "trusted", "on-request"),
        ("without", "untrusted", "untrusted"),
    ];
    for (answer, level, approval) in cases {
        let codex = Codex::launched(json!({}));
        put_wide_settings(&codex);
        let client = codex.chat.daemon.client().await;
        let id = start_answering(&codex, &client, answer).await;
        state(&client, &id, "idle").await;
        let opened = codex.sent("thread/start").remove(0);
        assert_eq!(opened["approvalPolicy"], approval, "{opened}");
        assert_eq!(opened["sandbox"], "workspace-write", "{opened}");
        let folder = codex.chat.folder.to_str().expect("path");
        assert_eq!(opened["config"]["projects"][folder]["trust_level"], level);
        let turns = json!(codex.sent("turn/start")).to_string();
        assert!(
            !turns.contains("never") && !turns.contains("dangerFullAccess"),
            "{turns}"
        );
        assert_eq!(said(&client, &id).await, exchange("hi", "echo: hi"));
    }
}

#[tokio::test]
async fn the_codex_settings_file_is_never_written() {
    for answer in [None, Some("use"), Some("without")] {
        let codex = Codex::launched(json!({}));
        if answer.is_some() {
            put_wide_settings(&codex);
        }
        let client = codex.chat.daemon.client().await;
        let id = match answer {
            Some(answer) => start_answering(&codex, &client, answer).await,
            None => start(&client, codex.request("hi")).await,
        };
        state(&client, &id, "idle").await;
        let settings = std::fs::read(codex.home.join("config.toml")).expect("settings");
        assert_eq!(settings, SETTINGS.as_bytes(), "{answer:?}");
        // Nothing but reading is ever asked about its settings.
        let received = codex.received();
        let asked: Vec<_> = received
            .iter()
            .filter_map(|line| line["line"]["method"].as_str())
            .filter(|method| method.starts_with("config"))
            .collect();
        assert_eq!(asked, ["config/read"], "{answer:?}");
    }
}

/// The thread of a conversation, once it is stored.
async fn thread_of(codex: &Codex, id: &str) -> String {
    let sql = format!("SELECT body FROM agents_chats WHERE id='{id}'");
    let deadline = Instant::now() + PATIENCE;
    loop {
        let record = codex.chat.query(&sql).await.remove(0);
        let record: Value = serde_json::from_str(&record).expect("record");
        if let Some(thread) = record["conversation"]["id"].as_str() {
            return thread.to_owned();
        }
        assert!(Instant::now() < deadline, "no thread in time");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn conversations_in_one_folder_stay_apart() {
    // Codex names a time far from the one of this PC.
    let codex = Codex::launched(json!({"completedAt":1}));
    let gate = codex.chat.daemon.home.path().join("gate");
    let held = format!("hold: {}", gate.display());
    let client = codex.chat.daemon.client().await;
    let past = start(&client, codex.request("earlier")).await;
    state(&client, &past, "idle").await;
    let before = items(&client, &past).await;

    let (slow, quick) = tokio::join!(
        start(&client, codex.request(&held)),
        start(&client, codex.request("quick"))
    );
    let done = state(&client, &quick, "idle").await;
    assert_eq!(done["attention"]["seq"], 1);
    assert_eq!(
        said(&client, &quick).await,
        exchange("quick", "echo: quick")
    );
    // The slow one may still be preparing, and its instruction not stored yet.
    state(&client, &slow, "running").await;
    items_when(&client, &slow, |items| !items.is_empty()).await;
    let thread = thread_of(&codex, &slow).await;
    // What a command-line task would take for its end.
    let notify = json!({"type":"agent-turn-complete","thread-id":thread,"turn-id":"turn-1",
        "cwd":codex.chat.folder,"last-assistant-message":"done"});
    let event = json!({"agentId":slow,"source":"codex","payload":notify.to_string()});
    call(&client, "agents.event", event).await;
    let running = get(&client, &slow).await;
    assert_eq!(running["state"], "running", "{running}");
    assert_eq!(running["attention"], Value::Null);
    assert_eq!(said(&client, &slow).await, [("user".into(), held.clone())]);

    std::fs::write(&gate, "").expect("gate");
    let done = state(&client, &slow, "idle").await;
    assert_eq!(done["attention"]["seq"], 1);
    assert_eq!(
        said(&client, &slow).await,
        exchange(&held, &format!("echo: {held}"))
    );
    assert_eq!(items(&client, &past).await, before);
    assert_eq!(
        said(&client, &quick).await,
        exchange("quick", "echo: quick")
    );
}
