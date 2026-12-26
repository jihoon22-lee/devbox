//! Conversations from `agents.start` to the first answer, with a real daemon, real hosts and the
//! scripted tool.

mod support;

use devbox_cli::client::Client;
use devbox_protocol::message::ClientKind;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use support::chat::*;

#[tokio::test]
async fn a_chat_starts_and_answers() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let sessions = || {
        let output = chat
            .daemon
            .environment("tmux")
            .args(["-L", &format!("devbox-{}", chat.daemon.instance)])
            .arg("list-sessions")
            .stdout(std::process::Stdio::piped())
            .output()
            .expect("tmux");
        String::from_utf8_lossy(&output.stdout).lines().count()
    };
    let before = sessions();
    let mut changes = client.subscribe("agents.changed").await.expect("subscribe");
    // agents.changed carries a revision and ID. Hold the reply while the test reads
    // the task, or the running state can already have been replaced by idle.
    let gate = chat.daemon.home.path().join("answer");
    let mut actions = held_turn(&gate);
    let body = json!({"kind":"answer","text":"echo: $text","questions":[]});
    actions.push(event(
        "item",
        json!({"key":"$turn-answer","turn":"$turn","open":false,"body":body}),
    ));
    actions.push(turn_ended());
    chat.write_script(on("instruct", actions));
    let started = call(&client, "agents.start", chat.request("hi")).await;
    let id = started["id"].as_str().expect("task id").to_owned();
    let mut states = vec![started["state"].as_str().expect("initial state").to_owned()];
    while states.last().is_none_or(|state| state != "idle") {
        let change = tokio::time::timeout(PATIENCE, changes.next_event())
            .await
            .expect("a change in time")
            .expect("event");
        let task: Value = serde_json::from_str(&change.payload).expect("JSON");
        if task["id"] == id.as_str() {
            let current = get(&client, &id).await;
            let state = current["state"].as_str().expect("state").to_owned();
            if states.last() != Some(&state) {
                if state == "running" {
                    std::fs::write(&gate, "").expect("release answer");
                }
                states.push(state);
            }
        }
    }
    assert_eq!(states, ["preparing", "running", "idle"]);
    let items = items(&client, &id).await;
    assert_eq!(of_kind(&items, "user")[0]["text"], "hi");
    assert_eq!(of_kind(&items, "answer")[0]["text"], "echo: hi");
    let received = chat.received();
    assert_eq!(instructs(&received), 1);
    assert_eq!(received[0]["folder"], chat.folder.to_str().expect("path"));
    let task = get(&client, &id).await;
    assert_eq!(task["terminalId"], Value::Null);
    assert_eq!(task["chat"]["process"], "on");
    assert_eq!(sessions(), before);
    assert_eq!(
        std::fs::read_dir(&chat.folder).expect("folder").count(),
        0,
        "nothing is written into the work folder"
    );
}

#[tokio::test]
async fn accepted_is_still_running() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("open-the-turn");
    chat.write_script(on(
        "instruct",
        vec![
            accepted(),
            json!({"sleep":500}),
            json!({"waitFor":gate}),
            turn_started(),
        ],
    ));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "hi").await;
    let waiting = items_when(&client, &id, |items| !of_kind(items, "user").is_empty()).await;
    assert_eq!(of_kind(&waiting, "user").len(), 1);
    assert_eq!(waiting[0]["turn"], Value::Null);
    let task = get(&client, &id).await;
    assert_eq!(task["state"], "running");
    assert_eq!(task["attention"], Value::Null);
    std::fs::write(&gate, "").expect("gate");
    let opened = items_when(&client, &id, |items| items[0]["turn"] != Value::Null).await;
    assert_eq!(of_kind(&opened, "user").len(), 1);
    assert_eq!(get(&client, &id).await["state"], "running");
}

#[tokio::test]
async fn a_stopping_daemon_lets_the_tool_run() {
    let mut chat = Chat::launched();
    let answer = event(
        "item",
        json!({"key":"a","turn":"$turn","open":true,
            "body":{"kind":"answer","text":"","questions":[]}}),
    );
    chat.write_script(on(
        "instruct",
        vec![
            accepted(),
            turn_started(),
            answer,
            event("append", json!({"key":"a","text":"half an "})),
            event("append", json!({"key":"a","text":"answer"})),
            json!({"waitFor":chat.daemon.home.path().join("never")}),
        ],
    ));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "hi").await;
    items_when(&client, &id, |items| {
        of_kind(items, "answer")
            .first()
            .is_some_and(|body| body["text"] == "half an answer")
    })
    .await;
    let (hosts, tools) = (chat.hosts(), chat.tools());
    assert!(!hosts.is_empty() && !tools.is_empty());
    drop(client);
    chat.terminate(Duration::from_secs(5)).await;
    assert_eq!(chat.hosts(), hosts);
    assert_eq!(chat.tools(), tools);
    let answers = chat
        .query("SELECT body FROM agents_items WHERE kind='answer'")
        .await;
    assert!(answers[0].contains("half an answer"), "{answers:?}");
}

#[tokio::test]
async fn a_stop_while_the_folder_is_made_keeps_the_start() {
    let mut chat = Chat::new();
    chat.fake(
        "git",
        "#!/bin/sh\ncase \" $* \" in *\" worktree add \"*) touch \"$HOME/adding\"; sleep 2;; esac\nexec /usr/bin/git \"$@\"\n",
    );
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let project = project(&chat, &client, &[]).await;
    let id = start(&client, in_worktree(&project)).await;
    let marker = chat.daemon.home.path().join("adding");
    until("git adds the work folder", || marker.exists()).await;
    drop(client);
    chat.terminate(Duration::from_secs(30)).await;
    let record = chat.record().await;
    assert_eq!(record["process"], "starting");
    let generation = chat
        .query("SELECT CAST(generation AS TEXT) FROM agents_chats")
        .await;
    assert_eq!(generation, ["1"]);
    let waiting = chat.query("SELECT state FROM agents_instructions").await;
    assert_eq!(waiting, ["queued"]);
    let task = chat.query("SELECT body FROM agents_tasks").await;
    let task: Value = serde_json::from_str(&task[0]).expect("task");
    assert_ne!(task["state"], "failed", "{task}");
    let socket = chat.daemon.paths.agent_socket(&id, 1);
    until("the host listens", || socket.exists()).await;
    assert!(!chat.hosts().is_empty());
}

#[tokio::test]
async fn the_same_request_starts_one_conversation() {
    let chat = Chat::launched();
    let request = chat.request("hi");
    let lost = chat.daemon.client().await;
    let _ = tokio::time::timeout(
        Duration::from_millis(1),
        lost.raw_call("agents.start", request.clone(), None),
    )
    .await;
    drop(lost);
    let client = chat.daemon.client().await;
    let first = start(&client, request.clone()).await;
    let second = start(&client, request).await;
    assert_eq!(first, second);
    state(&client, &first, "idle").await;
    let tasks = call(&client, "agents.list", json!({})).await;
    assert_eq!(tasks["items"].as_array().expect("tasks").len(), 1);
    let instructions = chat.query("SELECT id FROM agents_instructions").await;
    assert_eq!(instructions.len(), 1);
    assert_eq!(instructs(&chat.received()), 1);
}

#[tokio::test]
async fn preparation_is_an_item() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let config = "[agent]\nsetup=['echo ready', 'exit 3']\n";
    let project = project(&chat, &client, &[(".devbox/devbox.toml", config)]).await;
    let id = start(&client, in_worktree(&project)).await;
    let task = state(&client, &id, "failed").await;
    assert_eq!(task["reason"], "setup:3");
    let items = items_when(&client, &id, |items| {
        of_kind(items, "preparation")
            .first()
            .is_some_and(|body| body["exitCode"] == 3)
    })
    .await;
    let preparation = of_kind(&items, "preparation")[0];
    assert_eq!(output(preparation), "ready");
    assert_eq!(preparation["status"], "failed");
    assert_eq!(chat.received(), Vec::<Value>::new());
}

#[tokio::test]
async fn failed_starts_say_why() {
    let mut chat = Chat::new();
    let mut config = profile("synth", &chat.script);
    config += "[[agents.profiles]]\nid='missing'\nlabel='M'\ncommand='devbox-owned-missing-tool'\nhooks='synthetic'\n";
    chat.daemon.write_config(&config);
    chat.write_script(on(
        "open",
        vec![json!({"stderr":"no login"}), json!({"exit":4})],
    ));
    chat.daemon.launch();
    let client = chat.daemon.client().await;

    let mut request = chat.request("hi");
    request["profile"] = json!("missing");
    let (code, _) = refused(&client, "agents.start", request).await;
    assert_eq!(code, "agents.tool_missing");
    let tasks = call(&client, "agents.list", json!({})).await;
    assert_eq!(tasks["items"], json!([]));

    let id = chat.start(&client, "hi").await;
    let task = state(&client, &id, "failed").await;
    assert_eq!(task["reason"], "open_failed");
    let failure = chat.record().await["failure"].clone();
    assert_eq!(failure["why"]["message"], "no login", "{failure}");
    assert!(!chat.log().contains("no login"));

    let config = "[agent]\ncopy=['initial.txt']\n";
    let project = project(&chat, &client, &[(".devbox/devbox.toml", config)]).await;
    let id = start(&client, in_worktree(&project)).await;
    let task = state(&client, &id, "failed").await;
    let reason = task["reason"].as_str().expect("reason");
    assert!(reason.starts_with("copy_failed:exists:"), "{reason}");
    assert_eq!(
        task["chat"],
        json!({"generation":0,"process":"off","waiting":0,"unknown":false})
    );
}

#[tokio::test]
async fn a_start_without_an_answer_never_runs_later() {
    let mut chat = Chat::new();
    chat.daemon
        .extra_env
        .retain(|(key, _)| key != "DEVBOX_NO_SCOPE");
    let agents = chat.daemon.paths.data_dir.join("agents");
    chat.fake(
        "systemctl",
        &format!(
            "#!/bin/sh\nif ls '{}'/*/host-*.json >/dev/null 2>&1; then echo present; else echo gone; fi >>\"$HOME/systemctl.log\"\necho '[]'\n",
            agents.display()
        ),
    );
    chat.fake(
        "systemd-run",
        "#!/bin/sh\nwhile [ \"$1\" != -- ]; do shift; done\nshift\ni=0\nwhile [ ! -e \"$HOME/go\" ]; do i=$((i+1)); [ $i -gt 300 ] && exit 0; sleep 0.1; done\n\"$@\"\necho $? >\"$HOME/host-exit\"\n",
    );
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let started = Instant::now();
    let id = chat.start(&client, "hi").await;
    let task = state(&client, &id, "failed").await;
    assert!(started.elapsed() < Duration::from_secs(12));
    assert_eq!(task["reason"], "start_failed");
    let start_file = chat.daemon.paths.host_start_file(&id, 1);
    assert!(!start_file.exists());
    let home = chat.daemon.home.path();
    let listed = std::fs::read_to_string(home.join("systemctl.log")).expect("listed");
    assert_eq!(listed.lines().last(), Some("gone"), "{listed}");

    std::fs::write(home.join("go"), "").expect("go");
    let exit = home.join("host-exit");
    until("the late host ends", || {
        std::fs::read_to_string(&exit).is_ok_and(|code| code.ends_with('\n'))
    })
    .await;
    assert_eq!(std::fs::read_to_string(&exit).expect("code"), "1\n");
    assert!(!chat.daemon.paths.agent_socket(&id, 1).exists());
    assert_eq!(chat.received(), Vec::<Value>::new());
}

#[tokio::test]
async fn what_the_tool_kept_decides_how_it_opens() {
    let chat = Chat::launched();
    std::fs::write(
        format!("{}.state.json", chat.script.display()),
        json!({"conversation":"kept","accepted":[],"model":null}).to_string(),
    )
    .expect("state");
    let recall = chat.folder.join(".synthetic/recall.json");
    std::fs::create_dir(chat.folder.join(".synthetic")).expect("folder");
    std::fs::write(
        &recall,
        r#"{"conversation":{"id":"kept","used":true},"settings":{"permission":"wide"}}"#,
    )
    .expect("recall");
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "hi").await;
    state(&client, &id, "idle").await;
    let received = chat.received();
    let argv: Vec<&str> = received[0]["argv"]
        .as_array()
        .expect("argv")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert_eq!(&argv[argv.len() - 2..], ["--resume", "kept"]);
    let open = open_line(&received);
    assert_eq!(open["conversation"]["id"], "kept");
    assert_eq!(open["settings"]["permission"], "wide");

    let seen = received.len();
    std::fs::write(&recall, "{").expect("broken");
    let second = chat.start(&client, "again").await;
    state(&client, &second, "idle").await;
    let received = chat.received();
    let argv = received[seen]["argv"].to_string();
    assert!(argv.contains("--session-id"), "{argv}");
    let items = items(&client, &second).await;
    assert_eq!(of_kind(&items, "answer")[0]["text"], "echo: again");
    let log = chat.log();
    let line = log
        .lines()
        .find(|line| line.contains("record was not read"))
        .expect("logged");
    assert!(
        line.contains(&second) && line.contains("InvalidData"),
        "{line}"
    );
    assert!(
        !line.contains("recall") && !line.contains("/work"),
        "{line}"
    );
}

#[tokio::test]
async fn a_record_that_is_never_read_fails_the_start() {
    let mut chat = Chat::new();
    std::fs::create_dir(chat.folder.join(".synthetic")).expect("folder");
    nix::unistd::mkfifo(
        &chat.folder.join(".synthetic/recall.json"),
        nix::sys::stat::Mode::S_IRWXU,
    )
    .expect("fifo");
    chat.daemon
        .extra_env
        .push(("DEVBOX_TEST_OPENING_MS".into(), "300".into()));
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let started = Instant::now();
    let id = chat.start(&client, "hi").await;
    let task = state(&client, &id, "failed").await;
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(task["reason"], "start_failed");
    assert!(chat.hosts().is_empty());
    assert!(!chat.daemon.paths.host_start_file(&id, 1).exists());
    drop(client);
    chat.terminate(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn the_variables_of_a_tool_stay_with_the_tool() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let config = "[agent]\nsetup=['echo \"[$SYNTHETIC_SETTINGS]\"']\n";
    let project = project(
        &chat,
        &client,
        &[
            (".devbox/devbox.toml", config),
            (".synthetic/environment", "PRIVATE-env"),
        ],
    )
    .await;
    let id = start(&client, in_worktree(&project)).await;
    state(&client, &id, "idle").await;
    assert_eq!(chat.received()[0]["settings"], "PRIVATE-env");
    let items = items(&client, &id).await;
    assert_eq!(output(of_kind(&items, "preparation")[0]), "[]");
    let running: Vec<i32> = chat.hosts().into_iter().chain(chat.tools()).collect();
    assert!(running.len() >= 2);
    for pid in running {
        let line = std::fs::read(format!("/proc/{pid}/cmdline")).expect("cmdline");
        assert!(!String::from_utf8_lossy(&line).contains("PRIVATE-env"));
    }
    for sql in [
        "SELECT body FROM agents_tasks",
        "SELECT body FROM agents_runtime",
        "SELECT body||ifnull(adapter,'') FROM agents_chats",
        "SELECT body FROM agents_items",
        "SELECT body FROM agents_instructions",
    ] {
        let rows = chat.query(sql).await;
        // The adapter keeps what it opens with, which has no variables.
        assert!(!rows.concat().contains("PRIVATE-env"), "{sql}");
    }
    assert!(!chat.log().contains("PRIVATE-env"));

    // A folder where the file should be.
    let repo = chat.daemon.home.path().join("projects/app");
    std::fs::remove_file(repo.join(".synthetic/environment")).expect("remove");
    std::fs::create_dir(repo.join(".synthetic/environment")).expect("folder");
    std::fs::write(repo.join(".synthetic/environment/x"), "").expect("file");
    chat.daemon.git(&repo, &["add", "-A"]);
    chat.daemon.git(&repo, &["commit", "-qm", "folder"]);
    let seen = chat.received().len();
    let id = start(&client, in_worktree(&project)).await;
    let task = state(&client, &id, "failed").await;
    assert_eq!(task["reason"], "start_failed");
    let body = chat
        .query(&format!("SELECT body FROM agents_chats WHERE id='{id}'"))
        .await;
    let record: Value = serde_json::from_str(&body[0]).expect("record");
    assert_eq!(
        record["failure"]["text"],
        "도구에 줄 환경 변수를 만들지 못했습니다."
    );
    assert_eq!(chat.received().len(), seen);
    assert!(!chat.daemon.paths.agent_socket(&id, 1).exists());
    let log = chat.log();
    let line = log
        .lines()
        .find(|line| line.contains("no variables"))
        .expect("logged");
    assert!(line.contains("IsADirectory"), "{line}");
}

#[tokio::test]
async fn a_panic_stops_one_conversation_and_tells_nothing() {
    for fault in ["step.panic", "store.panic"] {
        let mut chat = Chat::new();
        chat.daemon
            .extra_env
            .push(("DEVBOX_TEST_FAULT".into(), fault.into()));
        chat.daemon.launch();
        let client = chat.daemon.client().await;
        let first = chat.start(&client, "hi").await;
        task_when(&client, &first, |task| task["chat"]["process"] == "unknown").await;
        assert!(!chat.tools().is_empty(), "{fault}");
        let second = chat.start(&client, "again").await;
        state(&client, &second, "idle").await;
        assert_eq!(get(&client, &first).await["chat"]["process"], "unknown");
        let log = chat.log();
        assert!(!log.contains("PRIVATE-text"), "{fault}");
        let crash = std::fs::read_dir(&chat.daemon.paths.log_dir)
            .expect("logs")
            .filter_map(|entry| entry.ok())
            .find(|entry| entry.file_name().to_string_lossy().starts_with("crash"));
        assert!(crash.is_some(), "{fault}");
    }
}

#[tokio::test]
async fn only_the_app_starts_a_conversation() {
    let chat = Chat::launched();
    for kind in [ClientKind::Cli, ClientKind::Mcp] {
        let client = Client::connect(&chat.daemon.socket, kind, &chat.daemon.instance)
            .await
            .expect("client");
        let (code, _) = refused(&client, "agents.start", chat.request("hi")).await;
        assert_eq!(code, "method_not_found");
        let (code, _) = refused(&client, "agents.timeline", json!({"id":"a"})).await;
        assert_eq!(code, "method_not_found");
    }
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "hi").await;
    state(&client, &id, "idle").await;
    let received = chat.received().len();
    let (code, _) = refused(&client, "agents.send", json!({"id":id,"text":"more"})).await;
    assert_eq!(code, "agents.chat_task");
    let (code, _) = refused(&client, "agents.resume", json!({"id":id})).await;
    assert_eq!(code, "agents.chat_task");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(chat.received().len(), received);
}

#[test]
fn synthetic_is_refused_outside_tests() {
    let config: devbox_core::Config = serde_json::from_value(json!({"agents":{"profiles":[
        {"id":"synth","label":"S","command":"true","hooks":"synthetic"}]}}))
    .expect("config");
    let (profiles, problems) = devbox_agents::profile::configured_lenient(&config.agents, false);
    assert!(profiles.is_empty());
    assert_eq!(problems.len(), 1, "{problems:?}");
    let (profiles, problems) = devbox_agents::profile::configured_lenient(&config.agents, true);
    assert_eq!((profiles.len(), problems.len()), (1, 0));
}

#[tokio::test]
async fn a_flood_does_not_stall() {
    let chat = Chat::launched();
    let closed = |key: &str| event("closed", json!({"key":key,"status":"done"}));
    chat.write_script(on(
        "instruct",
        vec![
            accepted(),
            turn_started(),
            json!({"flood":20 * 1024 * 1024}),
            closed("$turn-flood"),
            json!({"flood":1024 * 1024,"piece":64}),
            closed("$turn-flood2"),
            turn_ended(),
        ],
    ));
    let client = chat.daemon.client().await;
    let mut notices = client
        .subscribe("agents.timeline_changed")
        .await
        .expect("subscribe");
    let told = tokio::spawn(async move {
        let mut times = Vec::new();
        while let Some(_notice) = notices.next_event().await {
            times.push(Instant::now());
            if times.len() > 5000 {
                break;
            }
        }
        times
    });
    let id = chat.start(&client, "hi").await;
    let mut slowest = Duration::ZERO;
    let deadline = Instant::now() + Duration::from_secs(120);
    let times_until_idle = loop {
        let asked = Instant::now();
        let tasks = call(&client, "agents.list", json!({})).await;
        slowest = slowest.max(asked.elapsed());
        if tasks["items"][0]["state"] == "idle" {
            break Instant::now();
        }
        assert_ne!(tasks["items"][0]["state"], "failed", "{tasks}");
        assert!(Instant::now() < deadline, "the flood does not end");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert!(slowest < Duration::from_millis(200), "{slowest:?}");
    let items = items(&client, &id).await;
    let answers = of_kind(&items, "answer");
    assert_eq!(answers.len(), 2);
    for answer in &answers {
        assert!(answer["text"].as_str().expect("text").len() <= 1024 * 1024);
    }
    let first = answers[0]["text"].as_str().expect("text");
    assert_eq!(first.lines().filter(|line| *line == "…").count(), 1);
    drop(client);
    let times = told.await.expect("notices");
    let most = (0..times.len())
        .map(|from| {
            times[from..]
                .iter()
                .take_while(|at| **at - times[from] < Duration::from_secs(1))
                .count()
        })
        .max()
        .unwrap_or_default();
    assert!(
        most <= 21,
        "{most} notices in one second, {:?}",
        times_until_idle
    );
}

#[tokio::test]
async fn a_test_host_ends_with_its_owner() {
    let owner = std::process::Command::new("sleep").arg("300").spawn();
    let mut owner = support::ChildGuard(owner.expect("owner"));
    let mut chat = Chat::new();
    chat.daemon
        .extra_env
        .push(("DEVBOX_TEST_OWNER".into(), owner.0.id().to_string()));
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "hi").await;
    state(&client, &id, "idle").await;
    assert!(!chat.hosts().is_empty() && !chat.tools().is_empty());
    owner.0.kill().expect("kill the owner");
    owner.0.wait().expect("reap the owner");
    until("the host and its tool end", || {
        chat.hosts().is_empty() && chat.tools().is_empty()
    })
    .await;
}
