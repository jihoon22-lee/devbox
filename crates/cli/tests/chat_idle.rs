//! Ending the tool of a conversation that nobody uses, with a real daemon, real hosts and the
//! scripted tool. A conversation may rest for a second here.

mod support;

use devbox_cli::client::Client;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use support::{chat::*, codex::Codex, settings::*};

const LIMIT: (&str, &str) = ("DEVBOX_TEST_IDLE_MS", "1000");

/// A daemon that is not launched yet.
fn resting() -> Chat {
    let mut chat = Chat::new();
    chat.daemon.extra_env.push((LIMIT.0.into(), LIMIT.1.into()));
    chat
}

/// The script of another profile, which is `id`.
fn script(chat: &Chat, id: &str, script: Value) -> PathBuf {
    let path = chat.daemon.home.path().join(format!("{id}.json"));
    std::fs::write(&path, script.to_string()).expect("script");
    path
}

/// A conversation of `profile` that is told to go.
async fn started(chat: &Chat, client: &Client, profile: &str) -> String {
    let target = json!({"kind":"directory","path":chat.folder,"projectId":null});
    start(client, request(target, profile, "go")).await
}

async fn off(client: &Client, id: &str) -> Value {
    task_when(client, id, |task| task["chat"]["process"] == "off").await
}

fn tools(chat: &Chat, script: &std::path::Path) -> Vec<i32> {
    chat.processes(script.to_str().expect("path"))
}

/// The script of a tool that takes two seconds to end.
fn ends_slowly() -> Value {
    json!([rule(
        "close",
        vec![json!({"sleep":2000}), json!({"exit":0})]
    )])
}

async fn told_to_close(chat: &Chat) {
    let closes = |line: &Value| line.get("close").is_some();
    until("the tool is told to close", || {
        chat.received().iter().any(closes)
    })
    .await;
}

#[tokio::test]
async fn only_the_quiet_conversation_is_ended() {
    let mut chat = resting();
    let turn = |more: Vec<Value>| {
        let mut actions = vec![accepted(), turn_started()];
        actions.extend(more);
        on("instruct", actions)
    };
    let ask = json!({"type":"permission","action":"command","subject":"rm x"});
    let body = json!({"kind":"request","id":"r","ask":ask,"answers":["allowOnce","refuse"],
        "complete":true,"state":{"type":"open"}});
    let asks = json!({"key":"r","turn":"$turn","open":true,"body":body});
    let work = json!([{"id":"w","command":"make all","process":false}]);
    let server = json!({"spawn":["sleep","300"]});
    let scripts = [
        ("quiet", json!([])),
        ("asks", turn(vec![event("item", asks)])),
        ("stopped", turn(vec![])),
        ("server", turn(vec![server, turn_ended()])),
        ("works", turn(vec![event("work", work), turn_ended()])),
    ]
    .map(|(id, says)| (id, script(&chat, id, says)));
    let profiles: String = scripts.iter().map(|(id, at)| profile(id, at)).collect();
    chat.daemon.write_config(&profiles);
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let mut ids = Vec::new();
    // The quiet one is last: its rest does not begin before the others are where they stay.
    for (name, _) in scripts.iter().skip(1) {
        ids.push(started(&chat, &client, name).await);
    }
    state(&client, &ids[0], "waiting").await;
    // A reservation that the user's stop left behind.
    let running = |task: &Value| task["state"] == "running";
    task_when(&client, &ids[1], running).await;
    let open = conversation_when(&client, &ids[1], |read| !read["turn"].is_null()).await;
    submit(&client, &ids[1], "later", "queue").await;
    let what = json!({"type":"turn","turn":open["turn"]["id"]});
    let stop = json!({"id":ids[1],"generation":1,"what":what});
    call(&client, "agents.interrupt", stop).await;
    for id in &ids[1..] {
        conversation_when(&client, id, |read| read["turn"].is_null()).await;
    }
    let kept = || -> Vec<Vec<i32>> {
        let others = scripts.iter().skip(1);
        others.map(|(_, script)| tools(&chat, script)).collect()
    };
    let before = kept();
    assert!(before.iter().all(|pids| !pids.is_empty()), "{before:?}");
    let quiet = started(&chat, &client, "quiet").await;
    let rests = state(&client, &quiet, "idle").await;
    let deadline = Instant::now() + Duration::from_secs(4);
    let ended = off(&client, &quiet).await;
    tokio::time::sleep_until(deadline.into()).await;
    assert_eq!(kept(), before);
    assert_eq!(tools(&chat, &scripts[0].1), [0; 0]);
    for id in &ids {
        assert_eq!(get(&client, id).await["chat"]["process"], "on");
    }
    // Nobody is told, and the conversation looks as it did.
    for same in ["state", "reason", "attention"] {
        assert_eq!(ended[same], rests[same], "{same}");
    }
    let said = items(&client, &quiet).await;
    assert_eq!(of_kind(&said, "notice"), Vec::<&Value>::new());
}

#[tokio::test]
async fn an_instruction_opens_it_again_once() {
    let mut chat = resting();
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "one").await;
    chat.rows_when(|rows| rows.len() == 1 && rows[0].ends_with(":accepted"))
        .await;
    // Each is said in one go, before the tool has rested for long enough.
    let more = json!({"widen":true});
    configure(&client, &id, set("model", json!("large")), json!({})).await;
    configure(&client, &id, set("permission", json!("wide")), more).await;
    on_in(&client, &id, 2).await;
    submit_now(&client, &id, "two", "send").await;
    accepted_as(&chat, "two").await;
    off(&client, &id).await;
    assert_eq!(chat.record().await["idleStopped"], true);
    assert_eq!(chat.tools(), [0; 0]);
    // The next turn stays open, so that the tool does.
    let gate = chat.daemon.home.path().join("gate");
    chat.write_script(held(&gate, 1));
    submit_now(&client, &id, "three", "send").await;
    accepted_as(&chat, "three").await;
    let record = chat.record().await;
    assert_eq!(record["idleStopped"], false);
    assert_eq!(record["process"], "on");
    lift(&gate);
    off(&client, &id).await;
    let opens = opens(&chat);
    assert_eq!(opens.len(), 3, "{opens:?}");
    assert_eq!(opens[2]["settings"]["model"], "large");
    assert_eq!(opens[2]["settings"]["permission"], "wide");
    let first = &opens[1]["conversation"]["id"];
    assert!(first.is_string(), "{opens:?}");
    assert_eq!(&opens[2]["conversation"]["id"], first);
    assert_eq!(chat.told(), ["one", "two", "three"]);
}

#[tokio::test]
async fn an_instruction_during_the_stop_is_delivered_once() {
    let mut chat = resting();
    chat.write_script(ends_slowly());
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "first").await;
    told_to_close(&chat).await;
    let ending = chat.tools();
    let late = submit(&client, &id, "late", "send").await;
    let after = submit(&client, &id, "after", "queue").await;
    // They are answered while the tool still ends.
    assert_eq!(
        (&late["state"], &after["state"]),
        (&json!("queued"), &json!("queued"))
    );
    assert_eq!(chat.record().await["process"], "on");
    assert!(!ending.is_empty() && chat.tools() == ending, "{ending:?}");
    accepted_as(&chat, "after").await;
    assert_eq!(chat.told(), ["first", "late", "after"]);
    let opens = opens(&chat);
    assert_eq!(opens.len(), 2, "{opens:?}");
    let conversation = &chat.record().await["conversation"]["id"];
    assert_eq!(&opens[1]["conversation"]["id"], conversation);
}

#[tokio::test]
async fn a_close_during_the_stop_waits_for_it() {
    let mut chat = resting();
    chat.write_script(ends_slowly());
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "first").await;
    told_to_close(&chat).await;
    let task = ends(&client, "agents.close", &id, false).await;
    assert_eq!(task["state"], "closed");
    let received = chat.received();
    let closes = received.iter().filter(|line| line.get("close").is_some());
    assert_eq!((closes.count(), opens(&chat).len()), (1, 1));
    assert_eq!((chat.tools(), chat.hosts()), (vec![], vec![]));
}

#[tokio::test]
async fn a_daemon_that_ends_with_the_tool_sends_it_once_when_the_user_goes_on() {
    let mut chat = resting();
    let fault = ("DEVBOX_TEST_FAULT".into(), "idle.stopping".into());
    chat.daemon.extra_env.push(fault);
    chat.write_script(ends_slowly());
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "first").await;
    told_to_close(&chat).await;
    submit(&client, &id, "late", "queue").await;
    drop(client);
    chat.dies().await;
    let record = chat.record().await;
    assert_eq!(
        (&record["process"], &record["idleStopped"]),
        (&json!("off"), &json!(true))
    );
    assert_eq!(chat.told(), ["first"]);
    chat.relaunch();
    let client = chat.daemon.client().await;
    let stopped =
        conversation_when(&client, &id, |read| read["queue"]["paused"] == "restarted").await;
    assert_eq!(stopped["process"], "off");
    change(&client, &id, json!({"type":"resume"})).await;
    accepted_as(&chat, "late").await;
    assert_eq!(chat.told(), ["first", "late"]);
    let opens = opens(&chat);
    assert_eq!(opens.len(), 2, "{opens:?}");
    assert_eq!(opens[1]["conversation"]["id"], record["conversation"]["id"]);
}

/// The tool of a conversation is there after three times the limit.
async fn stays(chat: &Chat, client: &Client, id: &str, pids: impl Fn() -> Vec<i32>) {
    state(client, id, "idle").await;
    let before = pids();
    assert!(!before.is_empty());
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(pids(), before);
    assert_eq!(chat.record().await["process"], "on");
}

async fn stays_with(section: &str) {
    let mut chat = resting();
    let config = format!(
        "[conversations]\n{section}\n{}",
        profile("synth", &chat.script)
    );
    chat.daemon.write_config(&config);
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    stays(&chat, &client, &id, || chat.tools()).await;
}

#[tokio::test]
async fn zero_means_never() {
    stays_with("idle_stop_minutes = 0").await;
}

#[tokio::test]
async fn a_limit_that_cannot_be_read_ends_nothing() {
    stays_with("idle_stop_minutes = 'soon'").await;
}

#[tokio::test]
async fn a_tool_without_proof_is_never_ended() {
    let mut codex = Codex::new();
    codex.set_up(json!({"version":"next"}));
    let env = &mut codex.chat.daemon.extra_env;
    env.push((LIMIT.0.into(), LIMIT.1.into()));
    codex.chat.daemon.launch();
    let client = codex.chat.daemon.client().await;
    let id = start(&client, codex.request("go")).await;
    stays(&codex.chat, &client, &id, || codex.servers()).await;
}

#[tokio::test]
async fn a_failed_reopening_turns_it_off() {
    let mut chat = resting();
    let other = script(&chat, "other", json!([]));
    let profiles = profile("synth", &chat.script) + &profile("other", &other);
    chat.daemon.write_config(&profiles);
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    off(&client, &id).await;
    let said = json!({"conversation":"another","version":"1.0.0","replaced":false});
    chat.write_script(on("open", vec![event("opened", said)]));
    submit(&client, &id, "more", "send").await;
    state(&client, &id, "failed").await;
    let all = items(&client, &id).await;
    let told = notices(&all, "idleStopOff");
    assert_eq!(told.len(), 1, "{all:?}");
    assert_eq!(told[0]["level"], "warning");
    // It is kept for the user, who has not seen it sent.
    assert_eq!(chat.told(), ["go"]);
    // The warning is not repeated each time the user tries again.
    call(&client, "agents.reopen", json!({"id":id,"generation":2})).await;
    let failed = |task: &Value| task["chat"]["generation"] == 3 && task["state"] == "failed";
    task_when(&client, &id, failed).await;
    let all = items(&client, &id).await;
    assert_eq!(notices(&all, "idleStopOff").len(), 1, "{all:?}");
    let another = started(&chat, &client, "other").await;
    state(&client, &another, "idle").await;
    let before = tools(&chat, &other);
    assert!(!before.is_empty());
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(tools(&chat, &other), before);
}
