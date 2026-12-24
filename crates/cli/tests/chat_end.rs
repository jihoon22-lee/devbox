//! How a conversation that cannot go on ends: what is left running and what is stored.

mod support;

use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use support::chat::*;
use support::hosts::alive;

/// A tool that says it cannot open and then stays, whatever it is told.
fn refuses_and_stays() -> Value {
    let failed = event(
        "openFailed",
        json!({"type":"tool","message":"cannot open this"}),
    );
    on("open", vec![failed, json!({"hang":true})])
}

async fn nothing_runs(chat: &Chat) {
    until("the host and the tool end", || {
        chat.hosts().is_empty() && chat.tools().is_empty()
    })
    .await;
}

/// Runs what `systemd-run` is given as a plain child, and a `systemctl` that always fails.
fn failing_systemctl(chat: &mut Chat, systemd_run: &str) {
    chat.daemon
        .extra_env
        .retain(|(key, _)| key != "DEVBOX_NO_SCOPE");
    chat.fake("systemctl", "#!/bin/sh\nexit 1\n");
    chat.fake("systemd-run", systemd_run);
}

/// Nobody knows whether the generation runs: the record must not say that it does not.
async fn assert_unknown(chat: &Chat, client: &devbox_cli::client::Client, id: &str) {
    let task = task_when(client, id, |task| task["chat"]["process"] == "unknown").await;
    assert_eq!(task["state"], "failed", "{task}");
    assert_eq!(chat.record().await["process"], "unknown");
    let log = chat.log();
    let line = log
        .lines()
        .find(|line| line.contains("not taken back"))
        .expect("logged");
    assert!(
        line.contains(id) && line.contains("generation") && !line.contains("/work"),
        "{line}"
    );
}

#[tokio::test]
async fn a_tool_that_cannot_open_and_stays_is_ended() {
    let mut chat = Chat::new();
    chat.write_script(refuses_and_stays());
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "hi").await;
    let task = state(&client, &id, "failed").await;
    assert_eq!(task["reason"], "open_failed");
    task_when(&client, &id, |task| task["chat"]["process"] == "off").await;
    nothing_runs(&chat).await;
    let failure = chat.record().await["failure"].clone();
    assert_eq!(failure["why"]["message"], "cannot open this", "{failure}");
}

#[tokio::test]
async fn a_tool_that_never_opens_is_ended_at_the_limit() {
    let mut chat = Chat::new();
    chat.write_script(on("open", vec![]));
    chat.daemon
        .extra_env
        .push(("DEVBOX_TEST_OPEN_MS".into(), "500".into()));
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let started = Instant::now();
    let id = chat.start(&client, "hi").await;
    let task = state(&client, &id, "failed").await;
    assert!(started.elapsed() < Duration::from_secs(20));
    assert_eq!(task["reason"], "open_failed");
    task_when(&client, &id, |task| task["chat"]["process"] == "off").await;
    nothing_runs(&chat).await;
    assert_eq!(chat.record().await["failure"]["why"]["type"], "tool");
}

#[tokio::test]
async fn a_start_without_an_answer_that_cannot_be_taken_back_is_unknown() {
    let mut chat = Chat::new();
    // It says it succeeded and starts nothing.
    failing_systemctl(&mut chat, "#!/bin/sh\nexit 0\n");
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "hi").await;
    assert_unknown(&chat, &client, &id).await;
    assert_eq!(chat.record().await["failure"]["type"], "start");
}

#[tokio::test]
async fn a_tool_that_cannot_be_taken_back_is_unknown() {
    let mut chat = Chat::new();
    chat.write_script(refuses_and_stays());
    failing_systemctl(
        &mut chat,
        "#!/bin/sh\nwhile [ \"$1\" != -- ]; do shift; done\nshift\nexec \"$@\"\n",
    );
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "hi").await;
    assert_unknown(&chat, &client, &id).await;
    assert_eq!(chat.record().await["failure"]["type"], "open");
    assert!(!chat.tools().is_empty(), "it was not ended");
}

/// The process the tool of `synth` started apart.
fn spawned(chat: &Chat) -> Option<i32> {
    let received = chat.received();
    let pid = received.iter().find_map(|line| line["spawned"].as_i64())?;
    i32::try_from(pid).ok()
}

/// Ends a process of this test.
struct Ends(i32);

impl Drop for Ends {
    fn drop(&mut self) {
        let _ = kill(Pid::from_raw(self.0), Signal::SIGKILL);
    }
}

#[tokio::test]
async fn a_tool_that_asks_to_be_killed_leaves_what_it_started_apart() {
    let chat = Chat::launched();
    chat.write_script(on(
        "instruct",
        vec![
            accepted(),
            turn_started(),
            json!({"spawn":["sleep","300"]}),
            json!({"hang":true}),
            turn_ended(),
            json!({"raw":"{\"process\":\"kill\"}"}),
        ],
    ));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    let task = task_when(&client, &id, |task| task["chat"]["process"] == "off").await;
    assert_eq!(task["state"], "idle", "{task}");
    nothing_runs(&chat).await;
    let server = Ends(spawned(&chat).expect("spawned"));
    assert!(alive(server.0), "what the tool left stays");
}
