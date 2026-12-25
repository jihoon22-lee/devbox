//! Conversations and tool scopes on a real user systemd. Every unit here is named after this
//! run's own test instance, `devbox-test-<8>…`, and is ended also when a test fails.

mod support;

use devbox_cli::client::Client;
use devbox_core::agent_scope::AgentScope;
use devbox_harness::{
    host::start::{self, StartFile},
    wire::PROTOCOL,
};
use serde_json::json;
use std::{
    path::Path,
    process::{Command, Output},
    time::Duration,
};
use support::hosts::{alive, gone};
use support::private;
use support::{ChildGuard, TestDaemon};
use support::{chat::*, codex::Codex, scripted::Scripted};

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
    // A variable the fixture takes away may still come from the manager's own environment.
    for (key, value) in daemon.get_envs() {
        match value {
            Some(value) => {
                let mut pair = key.to_owned();
                pair.push("=");
                pair.push(value);
                run.arg("--setenv").arg(pair);
            }
            None => {
                let mut unset = std::ffi::OsString::from("UnsetEnvironment=");
                unset.push(key);
                run.arg("-p").arg(unset);
            }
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
    *chat.spawned().first().expect("spawned")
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

#[tokio::test]
#[ignore = "needs systemd user"]
async fn a_tool_that_does_not_close_is_ended_with_what_was_named() {
    let mut chat = Chat::new();
    let _units = with_scopes(&mut chat.daemon);
    chat.daemon.launch();
    let mut actions = leaves_a_sleep().to_vec();
    actions.push(json!({"hang":true}));
    chat.write_script(json!([
        {"on":"instruct","do":actions},
        {"on":"interrupt","do":[]},
    ]));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    turn_open(&chat).await;
    until("the tool left a server", || !chat.spawned().is_empty()).await;
    let server = spawned(&chat);
    let turn = chat.record().await["turn"]["id"].clone();
    let params = json!({"id":id,"generation":1,"what":{"type":"turn","turn":turn}});
    call(&client, "agents.interrupt", params).await;
    // As if ten seconds had passed.
    chat.execute("UPDATE agents_chats SET body=json_set(body,'$.stopping',0)")
        .await;
    chat.write_script(json!([]));
    let params = json!({"id":id,"generation":1});
    let left = refused(&client, "agents.reopen", params.clone()).await;
    assert_eq!(left.1["items"], json!(["sleep 300"]));
    let params = confirmed(&client, "agents.reopen", params).await;
    assert!(alive(server), "nothing ends before the user has said so");
    call(&client, "agents.reopen", params).await;
    task_when(&client, &id, |task| task["chat"]["process"] == "on").await;
    assert!(!alive(server), "what was named is ended");
    let second = AgentScope::unit(&chat.daemon.instance, &id, 2);
    assert_eq!(units(&chat.daemon.instance), [second]);
}

/// A host of `generation` in its numbered scope, as a daemon of before left it. Its tool leaves a
/// server apart in that scope; `deaf` also makes it ignore SIGTERM.
async fn old_host(chat: &Chat, id: &str, generation: u32, deaf: bool) -> (ChildGuard, i32) {
    let pid_file = chat.daemon.home.path().join(format!("server-{generation}"));
    let trap = if deaf { "trap '' TERM; " } else { "" };
    let tool = format!(
        "setsid sleep 300 </dev/null >/dev/null 2>&1 & echo $! > '{}'; {trap}exec sleep 600",
        pid_file.display()
    );
    let file = chat.daemon.paths.host_start_file(id, generation);
    let spec = StartFile {
        protocol: PROTOCOL,
        socket: chat.daemon.paths.agent_socket(id, generation),
        folder: chat.folder.clone(),
        prepare: Vec::new(),
        tool: tool.into(),
        path: None,
        environment: Vec::new(),
    };
    start::write(&file, &spec).expect("start file");
    let mut host = chat.daemon.environment(env!("CARGO_BIN_EXE_devbox"));
    host.args(["--instance", &chat.daemon.instance, "agent-host"])
        .args(["--task", id, "--generation", &generation.to_string()]);
    let unit = AgentScope::unit(&chat.daemon.instance, id, generation);
    let mut run = Command::new("systemd-run");
    for (key, value) in host.get_envs() {
        match value {
            Some(value) => run.env(key, value),
            None => run.env_remove(key),
        };
    }
    run.env("DBUS_SESSION_BUS_ADDRESS", bus())
        .env("DEVBOX_AGENT_ID", id)
        .args(["--user", "--scope", "--quiet", "--unit", &unit])
        .args(["-p", "RuntimeMaxSec=300", "--"])
        .arg(host.get_program())
        .args(host.get_args());
    let run = ChildGuard(run.spawn().expect("scope"));
    let read = || std::fs::read_to_string(&pid_file).ok()?.trim().parse().ok();
    // The shell tells the pid before `setsid` has run, and until then a signal to the tool's group
    // ends the server too.
    let apart = |pid: i32| {
        let name = std::fs::read_to_string(format!("/proc/{pid}/comm"));
        name.is_ok_and(|name| name == "sleep\n")
    };
    until("the tool left a server", || {
        spec.socket.exists() && read().is_some_and(apart)
    })
    .await;
    (run, read().expect("server"))
}

#[tokio::test]
#[ignore = "needs systemd user"]
async fn hosts_of_before_end_without_what_their_tools_left() {
    const STORED: u32 = 20;
    let mut chat = Chat::new();
    let _units = with_scopes(&mut chat.daemon);
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    drop(client);
    chat.terminate(PATIENCE).await;
    // Several that end at once, so that the moment between the closed connection and the
    // removed socket is met, and one that does not end when asked.
    let mut scopes = Vec::new();
    let mut servers = Vec::new();
    for generation in 2..=10 {
        let (run, server) = old_host(&chat, &id, generation, generation == 10).await;
        scopes.push(run);
        servers.push((generation, server));
    }
    chat.execute(&format!("UPDATE agents_chats SET generation={STORED}"))
        .await;
    chat.relaunch();
    let _client = chat.daemon.client().await;
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while !chat.hosts().is_empty() || chat.record().await["process"] != "off" {
        assert!(std::time::Instant::now() < deadline, "the hosts end");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let listed = units(&chat.daemon.instance);
    for (generation, server) in &servers {
        assert!(
            alive(*server),
            "the server of generation {generation} lives"
        );
        let unit = AgentScope::unit(&chat.daemon.instance, &id, *generation);
        assert!(listed.contains(&unit), "{unit} still runs");
    }
    // The tests' own: the scopes go with them.
    for (_, server) in &servers {
        let server = nix::unistd::Pid::from_raw(*server);
        let _ = nix::sys::signal::kill(server, nix::sys::signal::Signal::SIGKILL);
        gone(server.as_raw()).await;
    }
}

#[tokio::test]
#[ignore = "needs systemd user"]
async fn a_tool_that_asks_to_be_killed_keeps_its_scope() {
    let mut chat = Chat::new();
    let _units = with_scopes(&mut chat.daemon);
    chat.daemon.launch();
    let mut actions = leaves_a_sleep().to_vec();
    actions.extend([
        json!({"hang":true}),
        turn_ended(),
        json!({"raw":"{\"process\":\"kill\"}"}),
    ]);
    chat.write_script(on("instruct", actions));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    task_when(&client, &id, |task| task["chat"]["process"] == "off").await;
    assert!(chat.tools().is_empty());
    assert!(alive(spawned(&chat)), "what the tool left stays");
    let first = AgentScope::unit(&chat.daemon.instance, &id, 1);
    assert!(units(&chat.daemon.instance).contains(&first));
}

#[tokio::test]
#[ignore = "needs systemd user"]
async fn a_detached_server_is_found_and_ended() {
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
    let scopes = [1, 2].map(|of| AgentScope::unit(&chat.daemon.instance, &id, of));
    let listed = units(&chat.daemon.instance);
    assert!(scopes.iter().all(|unit| listed.contains(unit)));
    assert_eq!(
        still_runs(&client, "agents.close", &id).await,
        json!({"turn":false,"items":["sleep 300"],"total":1,"known":true})
    );
    assert!(alive(server));
    let closed = ends(&client, "agents.close", &id, true).await;
    assert_eq!(closed["state"], "closed");
    assert!(!alive(server));
    assert_eq!(units(&chat.daemon.instance), Vec::<String>::new());
}

#[tokio::test]
#[ignore = "needs systemd user"]
async fn resources_count_a_conversation() {
    let mut chat = Chat::new();
    let _units = with_scopes(&mut chat.daemon);
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    let counted = call(&client, "agents.resources", json!({})).await;
    assert_eq!(counted["items"][0]["id"], id, "{counted}");
    let memory = counted["items"][0]["memoryBytes"].as_u64();
    assert!(memory.is_some_and(|bytes| bytes > 0), "{counted}");
    ends(&client, "agents.close", &id, false).await;
    let counted = call(&client, "agents.resources", json!({})).await;
    assert_eq!(counted["items"], json!([]));
}

/// What systemd wrote about `unit`, once its start is there.
async fn journal(unit: &str) -> Vec<u8> {
    let read = || {
        let output = Command::new("/usr/bin/timeout")
            .args(["30s", "journalctl", "--user", "--no-pager", "-u", unit])
            .output()
            .expect("journalctl");
        output.stdout
    };
    let told = |text: &[u8]| String::from_utf8_lossy(text).contains("Started ");
    until("the journal has the start", || told(&read())).await;
    read()
}

/// systemd names a scope after its command line, and the journal keeps that.
#[tokio::test]
#[ignore = "needs systemd user"]
async fn the_scope_journal_says_nothing() {
    let mut chat = Chat::new();
    let _units = with_scopes(&mut chat.daemon);
    chat.folder = chat.folder.with_file_name(private::FOLDER);
    std::fs::create_dir(&chat.folder).expect("work folder");
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let walked = private::walk(&chat, &client).await;
    for generation in 1..=private::LAUNCHES {
        let unit = AgentScope::unit(&chat.daemon.instance, &walked.id, generation);
        walked.untold("journal", &journal(&unit).await);
    }
}

/// `codex app-server --listen unix` of somebody else: with the command line of what the scripted
/// Codex leaves behind, but started by this test, and ended by its number alone.
fn somebody_elses_server() -> ChildGuard {
    use std::os::unix::process::CommandExt;
    let mut server = Command::new("/bin/bash");
    // It waits for an input that never comes.
    server
        .arg0("codex")
        .args(["-c", "read -t 600 _", "app-server", "--listen", "unix"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null());
    ChildGuard(server.spawn().expect("a server"))
}

#[tokio::test]
#[ignore = "needs systemd user"]
async fn the_codex_daemon_ends_with_its_task() {
    let mut codex = Codex::new();
    let _units = with_scopes(&mut codex.chat.daemon);
    codex.set_up(json!({"linger":true}));
    codex.chat.daemon.launch();
    let other = somebody_elses_server();
    let scripted = Scripted::Codex(codex);
    let chat = scripted.chat();
    let client = chat.daemon.client().await;
    let id = chat_task(&client, scripted.request("하나")).await;
    let task = scripted.moves(&client, &id).await["task"].clone();
    chat.answers_there(&task, "there").await;
    let scope = AgentScope::unit(&chat.daemon.instance, &id, 2);
    assert_eq!(units(&chat.daemon.instance), [scope]);

    // Codex is closed, and what it left goes on.
    chat.leaves_there(&client, &task).await;
    let received = scripted.received();
    let left = received.iter().find_map(|line| line["left"].as_array());
    let left = left.expect("what it left").iter();
    let left: Vec<_> = left.map(|pid| pid.as_i64().expect("pid") as i32).collect();
    assert_eq!(left.len(), 2);
    assert!(left.iter().all(|&pid| alive(pid)));
    ends(&client, "agents.close", &id, false).await;
    for pid in left {
        gone(pid).await;
    }
    assert_eq!(units(&chat.daemon.instance), Vec::<String>::new());

    // Nobody has the thread open any more, so it opens at the first try.
    let mut request = request(json!({"kind":"past","task":id}), "codex", "");
    request["title"] = json!(null);
    let back = start(&client, request).await;
    task_when(&client, &back, |task| task["chat"]["process"] == "on").await;
    let Scripted::Codex(codex) = &scripted else {
        unreachable!()
    };
    assert_eq!(codex.sent("thread/resume").len(), 1);
    assert_eq!(scripted.overlaps(), 0);
    let pid = other.0.id() as i32;
    assert!(alive(pid), "it was never this task's");
    let words = std::fs::read(format!("/proc/{pid}/cmdline")).expect("command line");
    let words = String::from_utf8_lossy(&words).replace('\0', " ");
    assert!(words.ends_with("app-server --listen unix "), "{words}");
}

/// A new conversation whose first instruction was answered.
async fn chat_task(client: &Client, request: serde_json::Value) -> String {
    let id = start(client, request).await;
    items_when(client, &id, |items| !of_kind(items, "answer").is_empty()).await;
    state(client, &id, "idle").await;
    id
}
