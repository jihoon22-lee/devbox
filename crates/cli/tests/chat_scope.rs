//! Conversations and tool scopes on a real user systemd. Every unit here is named after this
//! run's own test instance, `devbox-test-<8>…`, and is ended also when a test fails.

mod support;

use devbox_core::agent_scope::AgentScope;
use serde_json::json;
use std::{
    path::Path,
    process::{Command, Output},
    time::Duration,
};
use support::chat::*;
use support::hosts::alive;
use support::{ChildGuard, TestDaemon};

fn bus() -> String {
    use std::os::unix::fs::MetadataExt;
    let uid = std::fs::metadata("/proc/self").expect("process uid").uid();
    format!("unix:path=/run/user/{uid}/bus")
}

fn systemctl(args: &[&str]) -> Output {
    Command::new("/usr/bin/timeout")
        .args(["30s", "systemctl", "--user"])
        .args(args)
        .env("DBUS_SESSION_BUS_ADDRESS", bus())
        .output()
        .expect("systemctl")
}

/// The units of `instance` that systemd still knows, failed ones too.
fn units(instance: &str) -> Vec<String> {
    assert!(instance.starts_with("test-"));
    let pattern = format!("devbox-{instance}*");
    let output = systemctl(&["list-units", "--all", "--plain", "--no-legend", &pattern]);
    assert!(output.status.success(), "list units");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split_whitespace().next().map(str::to_owned))
        .collect()
}

/// Ends every unit of its instance.
struct Units(String);

impl Drop for Units {
    fn drop(&mut self) {
        for unit in units(&self.0) {
            systemctl(&["stop", &unit]);
            systemctl(&["reset-failed", &unit]);
        }
    }
}

/// Lets the daemon and what it starts reach the user's systemd, with scopes.
fn with_scopes(daemon: &mut TestDaemon) -> Units {
    daemon.extra_env.retain(|(key, _)| key != "DEVBOX_NO_SCOPE");
    daemon
        .extra_env
        .push(("DBUS_SESSION_BUS_ADDRESS".into(), bus()));
    // `systemctl --user` also wants the manager's socket below the runtime folder, which is the
    // fixture's own. A link to the socket alone: nothing can be written into the real folder.
    let run = daemon.socket.parent().expect("runtime folder");
    std::fs::create_dir(run.join("systemd")).expect("owned fixture");
    let real = bus()
        .replace("unix:path=", "")
        .replace("/bus", "/systemd/private");
    std::os::unix::fs::symlink(real, run.join("systemd/private")).expect("link");
    assert!(units(&daemon.instance).is_empty(), "a fresh instance");
    Units(daemon.instance.clone())
}

fn main_pid(unit: &str) -> String {
    let output = systemctl(&["show", "--property=MainPID", "--value", unit]);
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

#[tokio::test]
#[ignore = "needs systemd user"]
async fn a_restarted_unit_leaves_the_tool_alone() {
    let mut chat = Chat::new();
    let _units = with_scopes(&mut chat.daemon);
    let gate = chat.daemon.home.path().join("gate");
    let mut actions = held_turn(&gate);
    let answer = json!({"key":"$turn-answer","turn":"$turn","open":false,
        "body":{"kind":"answer","text":"done","questions":[]}});
    actions.extend([event("item", answer), turn_ended()]);
    chat.write_script(on("instruct", actions));
    let unit = format!("devbox-{}.service", chat.daemon.instance);
    let daemon = chat.daemon.command();
    let mut run = Command::new("systemd-run");
    run.env("DBUS_SESSION_BUS_ADDRESS", bus())
        .args(["--user", "--quiet", "--collect", "--unit", &unit])
        .args(["-p", "KillMode=mixed", "-p", "RuntimeMaxSec=300"]);
    for (key, value) in daemon.get_envs() {
        if let Some(value) = value {
            let mut pair = key.to_owned();
            pair.push("=");
            pair.push(value);
            run.arg("--setenv").arg(pair);
        }
    }
    if !chat.daemon.extra_env.iter().any(|(key, _)| key == "PATH") {
        let mut pair = std::ffi::OsString::from("PATH=");
        pair.push(std::env::var_os("PATH").expect("PATH"));
        run.arg("--setenv").arg(pair);
    }
    run.arg("--")
        .arg(daemon.get_program())
        .args(daemon.get_args());
    assert!(run.status().expect("systemd-run").success());
    let socket = chat.daemon.socket.clone();
    let listens = || std::os::unix::net::UnixStream::connect(&socket).is_ok();
    until("the daemon listens", listens).await;
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    until("the turn is open", || instructs(&chat.received()) == 1).await;
    state(&client, &id, "running").await;
    let (hosts, tools) = (chat.hosts(), chat.tools());
    assert!(!hosts.is_empty() && !tools.is_empty());
    let before = main_pid(&unit);
    drop(client);
    assert!(systemctl(&["restart", &unit]).status.success(), "restart");
    assert_ne!(main_pid(&unit), before);
    until("the daemon listens again", listens).await;
    let client = chat.daemon.client().await;
    assert_eq!((chat.hosts(), chat.tools()), (hosts, tools));
    std::fs::write(&gate, "").expect("gate");
    state(&client, &id, "idle").await;
    assert_eq!(of_kind(&items(&client, &id).await, "answer").len(), 1);
    assert_eq!(instructs(&chat.received()), 1);
}

#[tokio::test]
#[ignore = "needs systemd user"]
async fn a_command_line_tool_is_stopped_in_its_numbered_scope() {
    let mut daemon = TestDaemon::fixture();
    let _units = with_scopes(&mut daemon);
    daemon.paths.ensure_dirs().expect("owned fixture");
    std::fs::write(
        daemon.paths.instance_config_dir.join("tmux.conf"),
        devbox_terminal::TMUX_CONF,
    )
    .expect("owned fixture");
    daemon.write_config(
        "[[agents.profiles]]\nid='sleepy'\nlabel='Sleepy'\ncommand='sleep 300'\nhooks='none'\n",
    );
    let repo = daemon.git_repo("projects/scope");
    daemon.launch();
    let client = daemon.client().await;
    let project = daemon.add_project(&client, &repo).await;
    let id = daemon
        .create_agent(&client, &project, "sleepy", false)
        .await;
    daemon
        .wait_for(&client, &id, "running", Duration::from_secs(30))
        .await;
    let unit = AgentScope::unit(&daemon.instance, &id, 2);
    let ready = daemon.home.path().join("ready");
    // It ignores SIGTERM, so the scope ends by SIGKILL, which leaves a name to clear.
    let _line = ChildGuard(
        Command::new("systemd-run")
            .env("DBUS_SESSION_BUS_ADDRESS", bus())
            .args(["--user", "--scope", "--quiet", "--unit", &unit])
            .args(["-p", "TimeoutStopSec=2s", "-p", "RuntimeMaxSec=300", "--"])
            .args(["bash", "-c", "trap '' TERM; : > \"$0\"; sleep 300"])
            .arg(&ready)
            .spawn()
            .expect("scope"),
    );
    until("the line runs", || Path::exists(&ready)).await;
    assert!(units(&daemon.instance).contains(&unit));
    let check = call(&client, "agents.discard_check", json!({"id":id})).await;
    let expect = json!({"headOid":check["headOid"],
        "unmergedCommits":check["unmergedCommits"],
        "discardFingerprint":check["fingerprint"]});
    let params = json!({"id":id,"expect":expect});
    client
        .raw_call("agents.discard", params, None)
        .await
        .expect("discard");
    assert_eq!(units(&daemon.instance), Vec::<String>::new());
}

/// The process a tool of `chat` started apart.
fn spawned(chat: &Chat) -> i32 {
    let received = chat.received();
    let pid = received.iter().find_map(|line| line["spawned"].as_i64());
    pid.expect("spawned") as i32
}

/// A sleep in the scope of the generation that runs, started apart like a server.
fn leaves_a_sleep() -> [serde_json::Value; 3] {
    let sleep = json!({"spawn":["sleep","300"]});
    [accepted(), turn_started(), sleep]
}

#[tokio::test]
#[ignore = "needs systemd user"]
async fn a_server_outlives_its_tool() {
    let mut chat = Chat::new();
    let _units = with_scopes(&mut chat.daemon);
    chat.daemon.launch();
    let mut actions = leaves_a_sleep().to_vec();
    actions.push(json!({"exit":1}));
    chat.write_script(on("instruct", actions));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    state(&client, &id, "failed").await;
    let server = spawned(&chat);
    chat.write_script(json!([]));
    call(&client, "agents.reopen", json!({"id":id,"generation":1})).await;
    task_when(&client, &id, |task| task["chat"]["process"] == "on").await;
    let second = AgentScope::unit(&chat.daemon.instance, &id, 2);
    assert!(units(&chat.daemon.instance).contains(&second));
    assert!(alive(server), "what the tool left stays");
}

#[tokio::test]
#[ignore = "needs systemd user"]
async fn a_failed_opening_ends_only_its_own_scope() {
    let mut chat = Chat::new();
    let _units = with_scopes(&mut chat.daemon);
    chat.daemon.launch();
    let mut actions = leaves_a_sleep().to_vec();
    actions.extend([turn_ended(), json!({"exit":0})]);
    chat.write_script(on("instruct", actions));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    task_when(&client, &id, |task| task["chat"]["process"] == "off").await;
    let server = spawned(&chat);
    let failed = event("openFailed", json!({"type":"gone"}));
    chat.write_script(on("open", vec![failed, json!({"hang":true})]));
    call(&client, "agents.reopen", json!({"id":id,"generation":1})).await;
    let started = std::time::Instant::now();
    state(&client, &id, "failed").await;
    let second = AgentScope::unit(&chat.daemon.instance, &id, 2);
    while units(&chat.daemon.instance).contains(&second) {
        assert!(
            started.elapsed() < Duration::from_secs(15),
            "the scope ends"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(alive(server), "what the tool left stays");
}
