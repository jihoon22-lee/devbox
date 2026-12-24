//! How a conversation ends: what is left running, what is named before the user ends it, and what
//! is stored.

mod support;

use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use serde_json::{Value, json};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use support::chat::*;
use support::hosts::{alive, gone};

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
    let server = Ends(*chat.spawned().first().expect("spawned"));
    assert!(alive(server.0), "what the tool left stays");
}

/// A turn in which the tool starts `words` apart, like a server, and which then ends.
fn leaves(words: Value) -> Vec<Value> {
    vec![
        accepted(),
        turn_started(),
        json!({"spawn":words}),
        turn_ended(),
    ]
}

/// Nothing of the conversation runs, and `pid` neither.
async fn ended(chat: &Chat, pid: i32) {
    nothing_runs(chat).await;
    gone(pid).await;
}

#[tokio::test]
async fn ending_names_what_would_stop() {
    let mut chat = Chat::new();
    chat.write_script(on("instruct", leaves(json!(["sleep", "300"]))));
    chat.fake(
        "gh",
        "#!/bin/sh\n[ \"$2\" = list ] || echo https://github.com/fixture/app/pull/1\n",
    );
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let project = project(&chat, &client, &[]).await;
    let repo = chat.daemon.home.path().join("projects/app");
    let remote = chat.daemon.home.path().join("remote.git");
    let remote = remote.to_str().expect("path");
    chat.daemon.git(&repo, &["init", "--bare", "-q", remote]);
    chat.daemon.git(&repo, &["remote", "add", "origin", remote]);
    for method in [
        "agents.close",
        "agents.merge",
        "agents.discard",
        "agents.pr",
        "agents.rebase",
    ] {
        let request = match method {
            "agents.close" => chat.request("hi"),
            _ => in_worktree(&project),
        };
        let id = start(&client, request).await;
        let before = state(&client, &id, "idle").await;
        if let Some(folder) = before["worktreePath"].as_str() {
            let commit = ["commit", "--allow-empty", "-qm", "work"];
            chat.daemon.git(Path::new(folder), &commit);
        }
        let server = *chat.spawned().last().expect("spawned");
        assert_eq!(
            still_runs(&client, method, &id).await,
            json!({"turn":false,"items":["sleep 300"],"total":1,"known":true}),
            "{method}"
        );
        assert!(alive(server), "{method}");
        assert_eq!(get(&client, &id).await, before, "{method}");
        ends(&client, method, &id, true).await;
        ended(&chat, server).await;
        let after = get(&client, &id).await;
        let expected = if method == "agents.rebase" {
            "review"
        } else {
            "closed"
        };
        assert_eq!(after["state"], expected, "{method}");
        assert_eq!(after["chat"]["process"], "off", "{method}");
        assert!(after["attention"].is_null(), "{method}: {after}");
    }
}

#[tokio::test]
async fn what_ran_before_the_first_instruction_is_not_work() {
    let chat = Chat::launched();
    let said = json!({"conversation":"$id","version":"1.0.0","replaced":false});
    let open = vec![json!({"spawn":["sleep","300"]}), event("opened", said)];
    chat.write_script(on("open", open));
    let client = chat.daemon.client().await;
    for prompt in ["", "hi"] {
        let id = chat.start(&client, prompt).await;
        task_when(&client, &id, |task| task["chat"]["process"] == "on").await;
        state(&client, &id, "idle").await;
        let server = *chat.spawned().last().expect("spawned");
        assert!(alive(server), "{prompt}");
        let closed = ends(&client, "agents.close", &id, false).await;
        assert_eq!(closed["state"], "closed", "{prompt}");
        ended(&chat, server).await;
    }
}

#[tokio::test]
async fn a_running_turn_is_work() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    chat.write_script(on("instruct", held_turn(&gate)));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    turn_open(&chat).await;
    assert_eq!(
        still_runs(&client, "agents.close", &id).await,
        json!({"turn":true,"items":[],"total":0,"known":true})
    );
    let closed = ends(&client, "agents.close", &id, true).await;
    assert_eq!(closed["state"], "closed");
    assert!(closed["attention"].is_null(), "{closed}");
    nothing_runs(&chat).await;
}

#[tokio::test]
async fn unknown_counts_as_running() {
    let chat = Chat::launched();
    let mut actions = vec![accepted(), turn_started(), event("work", Value::Null)];
    actions.push(turn_ended());
    chat.write_script(on("instruct", actions));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    state(&client, &id, "idle").await;
    assert_eq!(
        still_runs(&client, "agents.close", &id).await,
        json!({"turn":false,"items":[],"total":0,"known":false})
    );
    let closed = ends(&client, "agents.close", &id, true).await;
    assert_eq!(closed["state"], "closed");
}

#[tokio::test]
async fn a_token_in_a_command_line_is_masked() {
    let chat = Chat::launched();
    let token = format!("ghp_{}", "a1B2".repeat(9));
    let sleeps = "import time; time.sleep(300)";
    let words = json!(["python3", "-c", sleeps, token]);
    chat.write_script(on("instruct", leaves(words)));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    state(&client, &id, "idle").await;
    let left = still_runs(&client, "agents.close", &id).await;
    let line = left["items"][0].as_str().expect("line");
    assert!(line.starts_with(&format!("python3 -c {sleeps} ")), "{line}");
    assert!(!left.to_string().contains("a1B2"), "{left}");
    ends(&client, "agents.close", &id, true).await;
    let log = chat.log();
    assert!(!log.contains("a1B2") && !log.contains("time.sleep"));
}

#[tokio::test]
async fn what_the_tool_keeps_for_itself_is_not_work() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let sleeps = || chat.processes("300");
    for (name, left) in [("synthetic-hub", false), ("synthetic-pty", true)] {
        let program = chat.daemon.home.path().join(name);
        devbox_test_support::write_executable(&program, "#!/bin/sh\nsleep 300 & wait\n");
        chat.write_script(on("instruct", leaves(json!([program]))));
        let id = chat.start(&client, "go").await;
        state(&client, &id, "idle").await;
        until("it sleeps", || sleeps().len() == 1).await;
        if left {
            let still = still_runs(&client, "agents.close", &id).await;
            assert_eq!(
                still,
                json!({"turn":false,"items":["sleep 300"],"total":1,"known":true})
            );
        }
        let closed = ends(&client, "agents.close", &id, left).await;
        assert_eq!(closed["state"], "closed", "{name}");
        ended(&chat, *chat.spawned().last().expect("spawned")).await;
        until("the sleep has ended", || sleeps().is_empty()).await;
    }
}

#[tokio::test]
async fn work_inside_the_tool_is_always_named() {
    let chat = Chat::launched();
    let mut actions = leaves(json!(["sleep", "300"]));
    let work = json!([
        {"id":"a","command":"review the parser"},
        {"id":"b","command":"sleep 300","process":true},
    ]);
    actions.push(event("work", work));
    chat.write_script(on("instruct", actions));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    let deadline = Instant::now() + PATIENCE;
    while chat.record().await["work"][0].is_null() {
        assert!(Instant::now() < deadline, "the work is told");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let named = |items: [&str; 2]| json!({"turn":false,"items":items,"total":2,"known":true});
    let left = still_runs(&client, "agents.close", &id).await;
    assert_eq!(left, named(["sleep 300", "review the parser"]));
    let server = *chat.spawned().first().expect("spawned");
    drop(Ends(server));
    gone(server).await;
    let left = still_runs(&client, "agents.close", &id).await;
    assert_eq!(left, named(["review the parser", "sleep 300"]));
    ends(&client, "agents.close", &id, true).await;
    nothing_runs(&chat).await;
}

#[tokio::test]
async fn a_preparing_conversation_can_be_ended() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let setup = [(".devbox/devbox.toml", "[agent]\nsetup=['sleep 300']\n")];
    let project = project(&chat, &client, &setup).await;
    let id = start(&client, in_worktree(&project)).await;
    until("it prepares", || chat.processes("300").len() == 1).await;
    let sleep = chat.processes("300")[0];
    assert_eq!(get(&client, &id).await["state"], "preparing");
    assert_eq!(
        still_runs(&client, "agents.discard", &id).await,
        json!({"turn":false,"items":["sleep 300"],"total":1,"known":true})
    );
    let params = ending(&client, "agents.discard", &id, true).await;
    let asked = Instant::now();
    let closed = call(&client, "agents.discard", params).await;
    assert!(asked.elapsed() < Duration::from_secs(3), "at once");
    assert_eq!(closed["state"], "closed");
    ended(&chat, sleep).await;
}

#[tokio::test]
async fn what_the_preparation_left_is_work() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let setup = [(".devbox/devbox.toml", "[agent]\nsetup=['sleep 300 &']\n")];
    let project = project(&chat, &client, &setup).await;
    // Before the first instruction and after it.
    for prompt in ["", "hi"] {
        let mut request = in_worktree(&project);
        request["prompt"] = json!(prompt);
        let id = start(&client, request).await;
        task_when(&client, &id, |task| task["chat"]["process"] == "on").await;
        state(&client, &id, "idle").await;
        let sleep = chat.processes("300")[0];
        assert_eq!(
            still_runs(&client, "agents.discard", &id).await,
            json!({"turn":false,"items":["sleep 300"],"total":1,"known":true}),
            "{prompt}"
        );
        assert!(alive(sleep), "{prompt}");
        ends(&client, "agents.discard", &id, true).await;
        ended(&chat, sleep).await;
    }
}

#[tokio::test]
async fn what_ignores_the_first_signal_is_ended() {
    let chat = Chat::launched();
    let deaf = json!(["sh", "-c", "trap '' TERM; exec sleep 300"]);
    chat.write_script(on("instruct", leaves(deaf)));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    state(&client, &id, "idle").await;
    until("it sleeps", || chat.processes("300").len() == 1).await;
    let closed = ends(&client, "agents.close", &id, true).await;
    assert_eq!(closed["state"], "closed");
    ended(&chat, chat.spawned()[0]).await;
}

#[tokio::test]
async fn an_ended_tool_is_not_asked_about() {
    let mut chat = Chat::new();
    chat.fake(
        "git",
        "#!/bin/sh\ncase \" $* \" in *\" worktree add \"*) exit 1;; esac\nexec /usr/bin/git \"$@\"\n",
    );
    let work = json!([{"id":"a","command":"review the parser"}]);
    let mut actions = vec![accepted(), turn_started(), event("work", work)];
    actions.extend([turn_ended(), json!({"exit":0})]);
    chat.write_script(on("instruct", actions));
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    task_when(&client, &id, |task| task["chat"]["process"] == "off").await;
    let closed = ends(&client, "agents.close", &id, false).await;
    assert_eq!(closed["state"], "closed");

    // Its work folder could not be made.
    let project = project(&chat, &client, &[]).await;
    let id = start(&client, in_worktree(&project)).await;
    let task = state(&client, &id, "failed").await;
    assert_eq!(task["chat"]["generation"], 0);
    let closed = ends(&client, "agents.discard", &id, false).await;
    assert_eq!(closed["state"], "closed");
}
