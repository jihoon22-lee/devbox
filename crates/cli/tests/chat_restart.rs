//! Conversations across a restart and a sudden end of the daemon, the host and the tool, with a
//! real daemon, real hosts and the scripted tool.

mod support;

use devbox_cli::client::Client;
use devbox_harness::{
    client::{HostClient, HostTarget},
    host::start::{self, StartFile},
    wire::{FromHost, PROTOCOL, ToHost, read_frame, write_frame},
};
use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use serde_json::{Value, json};
use std::time::Duration;
use support::chat::*;
use support::hosts::{alive, gone};

async fn answers_while_down(sudden: bool) {
    let mut chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    chat.write_script(held(&gate, 2));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    turn_open(&chat).await;
    assert_eq!(get(&client, &id).await["attention"], Value::Null);
    let (hosts, tools) = (chat.hosts(), chat.tools());
    drop(client);
    if sudden {
        chat.daemon.stop();
    } else {
        chat.terminate(PATIENCE).await;
    }
    std::fs::write(&gate, "").expect("gate");
    let done = gate.with_extension("done");
    until("the turn ended twice", || done.exists()).await;
    chat.relaunch();
    let client = chat.daemon.client().await;
    let task = state(&client, &id, "idle").await;
    assert_eq!((chat.hosts(), chat.tools()), (hosts, tools));
    assert_eq!(instructs(&chat.received()), 1);
    assert_eq!(task["attention"]["seq"], 1, "{task}");
    let items = items(&client, &id).await;
    let kinds: Vec<_> = items.iter().map(|item| &item["body"]["kind"]).collect();
    assert_eq!(kinds, ["user", "answer"]);
}

#[tokio::test]
async fn only_the_daemon_restarts() {
    answers_while_down(false).await;
    answers_while_down(true).await;
}

#[tokio::test]
async fn a_lost_connection_sends_the_next_instruction_once() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    chat.write_script(held(&gate, 1));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    turn_open(&chat).await;
    submit(&client, &id, "A", "queue").await;
    let target = HostTarget {
        socket: chat.daemon.paths.agent_socket(&id, 1),
        task: id.clone(),
        generation: 1,
    };
    // The daemon takes the connection back after a second; the test takes it again until the end
    // of the turn has come to it.
    let (mut taken, _) = HostClient::connect(&target, 0).await.expect("connect");
    std::fs::write(&gate, "").expect("gate");
    let saw = tokio::time::timeout(PATIENCE, async {
        loop {
            while let Some(entry) = taken.next().await {
                if String::from_utf8_lossy(&entry.body).contains("turnEnded") {
                    return;
                }
            }
            (taken, _) = HostClient::connect(&target, 0).await.expect("connect");
        }
    })
    .await;
    saw.expect("the end of the turn in time");
    drop(taken);
    chat.rows_when(|rows| rows.iter().any(|row| row == "A:accepted"))
        .await;
    state(&client, &id, "idle").await;
    assert_eq!(chat.told().iter().filter(|text| *text == "A").count(), 1);
    assert_eq!(chat.record().await["paused"], Value::Null);
}

#[tokio::test]
async fn a_host_whose_end_was_not_acknowledged_leaves() {
    let mut chat = Chat::faulted("apply.stored");
    chat.write_script(on(
        "instruct",
        vec![accepted(), turn_started(), json!({"exit":1})],
    ));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    drop(client);
    chat.dies().await;
    assert!(!chat.hosts().is_empty(), "nothing confirmed the end");
    let items_before = chat.query("SELECT body FROM agents_items").await;
    chat.relaunch();
    let client = chat.daemon.client().await;
    let socket = chat.daemon.paths.agent_socket(&id, 1);
    until("the host leaves", || {
        chat.hosts().is_empty() && !socket.exists()
    })
    .await;
    let task = get(&client, &id).await;
    assert_eq!(task["state"], "failed");
    assert_eq!(task["attention"]["seq"], 1);
    let items_after = chat.query("SELECT body FROM agents_items").await;
    assert_eq!(items_after, items_before);
    // The greeting confirmed the end: it left by itself.
    assert!(!chat.log().contains("ending a host"), "{}", chat.log());
}

async fn kills_the_host(while_down: bool) {
    let mut chat = Chat::launched();
    chat.write_script(on(
        "instruct",
        vec![
            accepted(),
            turn_started(),
            json!({"hang":true}),
            json!({"spawn":["sleep","300"]}),
        ],
    ));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    until("the tool left a server", || {
        chat.received()
            .iter()
            .any(|line| line.get("spawned").is_some())
    })
    .await;
    turn_open(&chat).await;
    let spawned = chat
        .received()
        .iter()
        .find_map(|line| line["spawned"].as_i64())
        .expect("sleep") as i32;
    let tools = chat.tools();
    assert!(!tools.is_empty());
    if while_down {
        chat.daemon.stop();
    }
    for host in chat.hosts() {
        kill(Pid::from_raw(host), Signal::SIGKILL).expect("kill the host");
    }
    if while_down {
        chat.relaunch();
    }
    for tool in tools {
        gone(tool).await;
    }
    let client = chat.daemon.client().await;
    let task = state(&client, &id, "failed").await;
    assert_eq!(task["reason"], "session_lost");
    assert!(alive(spawned), "what the tool left stays");
    kill(Pid::from_raw(spawned), Signal::SIGKILL).expect("end the sleep");
}

#[tokio::test]
async fn a_killed_host_leaves_no_second_writer() {
    kills_the_host(false).await;
    kills_the_host(true).await;
}

#[tokio::test]
async fn a_restored_database_does_not_continue_the_host() {
    let mut chat = Chat::launched();
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "A").await;
    state(&client, &id, "idle").await;
    drop(client);
    chat.terminate(PATIENCE).await;
    let db = chat.daemon.paths.db_path.clone();
    let files: Vec<_> = ["", "-wal", "-shm"]
        .into_iter()
        .map(|end| {
            let mut path = db.clone().into_os_string();
            path.push(end);
            (path.clone(), std::fs::read(path).ok())
        })
        .collect();
    chat.relaunch();
    let client = chat.daemon.client().await;
    submit(&client, &id, "B", "send").await;
    chat.rows_when(|rows| rows.iter().any(|row| row == "B:accepted"))
        .await;
    state(&client, &id, "idle").await;
    drop(client);
    chat.terminate(PATIENCE).await;
    for (path, content) in files {
        match content {
            Some(content) => std::fs::write(path, content).expect("copy"),
            None => {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    chat.relaunch();
    let client = chat.daemon.client().await;
    until("the host ends", || chat.hosts().is_empty()).await;
    task_when(&client, &id, |task| task["chat"]["process"] == "off").await;
    let items = items_when(&client, &id, |items| {
        !notices(items, "outputLost").is_empty()
    })
    .await;
    assert_eq!(notices(&items, "outputLost").len(), 1);
    assert_eq!(instructs(&chat.received()), 2);
    // The next instruction opens the same conversation again.
    let mut params = submission(&id, "C", text("C"), "send");
    params["generation"] = get(&client, &id).await["chat"]["generation"].clone();
    call(&client, "agents.submit", params).await;
    until("the tool has C", || instructs(&chat.received()) == 3).await;
    let mut starts = chat.received();
    starts.retain(|line| line.get("argv").is_some());
    assert_eq!(starts[1]["argv"][1], "--resume");
    assert_eq!(starts[1]["argv"][2], starts[0]["argv"][2]);
}

#[tokio::test]
async fn a_host_the_database_never_knew_is_ended() {
    let mut chat = Chat::launched();
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    drop(client);
    chat.terminate(PATIENCE).await;
    let file = chat.daemon.paths.host_start_file(&id, 2);
    let later = StartFile {
        ask: None,
        check: None,
        protocol: PROTOCOL,
        socket: chat.daemon.paths.agent_socket(&id, 2),
        folder: chat.folder.clone(),
        prepare: Vec::new(),
        tool: "exec sleep 600".into(),
        path: None,
        environment: Vec::new(),
    };
    start::write(&file, &later).expect("start file");
    let mut host = chat
        .daemon
        .environment(env!("CARGO_BIN_EXE_devbox"))
        .args(["--instance", &chat.daemon.instance, "agent-host"])
        .args(["--task", &id, "--generation", "2"])
        .env("DEVBOX_AGENT_ID", &id)
        .spawn()
        .expect("host");
    until("the host listens", || later.socket.exists()).await;
    chat.relaunch();
    let client = chat.daemon.client().await;
    gone(host.id() as i32).await;
    let _ = host.wait();
    let items = items_when(&client, &id, |items| {
        !notices(items, "outputLost").is_empty()
    })
    .await;
    assert_eq!(notices(&items, "outputLost").len(), 1);
    let generation = chat
        .query("SELECT CAST(generation AS TEXT) FROM agents_chats")
        .await;
    assert_eq!(generation, ["2"]);
    assert!(chat.log().contains("ending a host"), "{}", chat.log());
    // The host of the generation before is ended too.
    until("no host is left", || chat.hosts().is_empty()).await;
}

#[tokio::test]
async fn a_quiet_turn_still_closes_after_a_restart() {
    let mut chat = Chat::launched();
    let quiet = event(
        "turnStarted",
        json!({"turn":"own","by":"tool","quiet":true}),
    );
    chat.write_script(on(
        "instruct",
        vec![
            accepted(),
            turn_started(),
            turn_ended(),
            quiet,
            json!({"raw":"{\"wakeMs\":2000}"}),
        ],
    ));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    for _ in 0..3000 {
        if chat.record().await["turn"]["quiet"] == true {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    drop(client);
    chat.daemon.stop();
    assert_eq!(chat.record().await["turn"]["id"], "own", "still open");
    chat.relaunch();
    let client = chat.daemon.client().await;
    items_when(&client, &id, |items| {
        !notices(items, "endedQuietly").is_empty()
    })
    .await;
}

/// Launches again after the daemon ended at its fault.
async fn comes_back(chat: &mut Chat) -> Client {
    chat.dies().await;
    chat.relaunch();
    chat.daemon.client().await
}

/// What the tool was given of each kind, `open`, `instruct` and `answer`.
fn given(chat: &Chat) -> (usize, usize, usize) {
    let received = chat.received();
    let count = |of: &str| {
        let is = |line: &&Value| line["command"]["type"] == of;
        received.iter().filter(is).count()
    };
    let opens = received.iter().filter(|line| line.get("open").is_some());
    (opens.count(), count("instruct"), count("answer"))
}

async fn stops_at_host_started() {
    let mut chat = Chat::faulted("host.started");
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    drop(client);
    chat.dies().await;
    let recall = chat.folder.join(".synthetic");
    std::fs::create_dir(&recall).expect("folder");
    let kept = json!({"conversation":{"id":"other","used":true}});
    std::fs::write(recall.join("recall.json"), kept.to_string()).expect("recall");
    chat.relaunch();
    let client = chat.daemon.client().await;
    let task = task_when(&client, &id, |task| task["chat"]["process"] == "on").await;
    assert_eq!(task["chat"]["waiting"], 1);
    assert_eq!(chat.record().await["paused"], "restarted");
    assert_eq!(given(&chat), (1, 0, 0));
    change(&client, &id, json!({"type":"resume"})).await;
    chat.rows_when(|rows| rows[0].ends_with(":accepted")).await;
    state(&client, &id, "idle").await;
    assert_eq!(given(&chat), (1, 1, 0));
    let received = chat.received();
    let open = open_line(&received);
    assert_eq!(open["conversation"], Value::Null);
    let argv = received[0]["argv"].as_array().expect("argv");
    let flag = argv.iter().position(|word| word == "--session-id");
    assert_eq!(argv[flag.expect("flag") + 1], open["fresh"]);
}

async fn stops_at_send_stored() {
    let mut chat = Chat::faulted("send.stored");
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    drop(client);
    let client = comes_back(&mut chat).await;
    chat.rows_when(|rows| rows[0].ends_with(":queued")).await;
    assert!(!chat.record().await["paused"].is_null());
    assert_eq!(given(&chat), (1, 0, 0));
    change(&client, &id, json!({"type":"resume"})).await;
    chat.rows_when(|rows| rows[0].ends_with(":accepted")).await;
    state(&client, &id, "idle").await;
    assert_eq!(given(&chat), (1, 1, 0));
}

async fn stops_at_send_written() {
    let mut chat = Chat::faulted("send.written");
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    drop(client);
    let client = comes_back(&mut chat).await;
    chat.rows_when(|rows| rows[0].ends_with(":accepted")).await;
    state(&client, &id, "idle").await;
    assert_eq!(of_kind(&items(&client, &id).await, "answer").len(), 1);
    assert_eq!(given(&chat), (1, 1, 0));
}

async fn stops_at_answer_stored() {
    let mut chat = Chat::faulted("answer.stored");
    let body = json!({"kind":"request","id":"r","answers":["allowOnce","refuse"],
        "ask":{"type":"permission","action":"command","subject":"rm x"},
        "complete":true,"state":{"type":"open"}});
    let card = event(
        "item",
        json!({"key":"r","turn":"$turn","open":true,"body":body}),
    );
    chat.write_script(on("instruct", vec![accepted(), turn_started(), card]));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    let open_card = |items: &[Value]| {
        let open =
            |item: &&Value| item["body"]["id"] == "r" && item["body"]["state"]["type"] == "open";
        items.iter().find(open).map(|item| item["shown"].clone())
    };
    let answer = |shown: Value| {
        json!({"id":id,"generation":1,"request":"r","shown":shown,
            "answer":{"type":"choice","choice":"allowOnce"}})
    };
    let shown = open_card(&items_when(&client, &id, |items| open_card(items).is_some()).await);
    let params = answer(shown.expect("card"));
    let _ = client.raw_call("agents.respond", params, None).await;
    drop(client);
    let client = comes_back(&mut chat).await;
    let shown = open_card(&items_when(&client, &id, |items| open_card(items).is_some()).await);
    assert_eq!(given(&chat), (1, 1, 0));
    call(&client, "agents.respond", answer(shown.expect("card"))).await;
    until("the answer reaches the tool", || given(&chat).2 == 1).await;
    assert_eq!(given(&chat), (1, 1, 1));
}

async fn stops_at_apply_stored() {
    let mut chat = Chat::faulted("apply.stored");
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    drop(client);
    let client = comes_back(&mut chat).await;
    let task = state(&client, &id, "idle").await;
    assert_eq!(task["attention"]["seq"], 1);
    assert_eq!(given(&chat), (1, 1, 0));
}

#[tokio::test]
async fn every_stop_point_leaves_one_instruction() {
    stops_at_host_started().await;
    stops_at_send_stored().await;
    stops_at_send_written().await;
    stops_at_answer_stored().await;
    stops_at_apply_stored().await;
}

#[tokio::test]
async fn an_unknown_host_is_left_alone() {
    let mut chat = Chat::launched();
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    drop(client);
    chat.daemon.stop();
    support::hosts::end_hosts(&chat.daemon.instance);
    until("the host is gone", || chat.hosts().is_empty()).await;
    let socket = chat.daemon.paths.agent_socket(&id, 1);
    let _ = std::fs::remove_file(&socket);
    let listener = tokio::net::UnixListener::bind(&socket).expect("fake host");
    let (heard, mut hellos) = tokio::sync::mpsc::unbounded_channel();
    let task = id.clone();
    let fake = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            while let Ok(Some((message, body))) = read_frame::<ToHost>(&mut stream).await {
                let _ = heard.send((message, body));
                let answer = FromHost::Hello {
                    protocol: 99,
                    task: task.clone(),
                    generation: 1,
                    host_pid: 1,
                    first_seq: 1,
                    next_seq: 1,
                    last_write: 0,
                };
                let _ = write_frame(&mut stream, &answer, &[]).await;
            }
        }
    });
    chat.relaunch();
    let client = chat.daemon.client().await;
    task_when(&client, &id, |task| task["chat"]["process"] == "unknown").await;
    assert!(!items(&client, &id).await.iter().any(Value::is_null));
    let params = submission(&id, "A", text("A"), "send");
    let (code, _) = refused(&client, "agents.submit", params).await;
    assert_eq!(code, "agents.old_process");
    let resume = json!({"id":id,"generation":1,"change":{"type":"resume"}});
    let (code, _) = refused(&client, "agents.queue", resume).await;
    assert_eq!(code, "agents.old_process");
    // Longer than the wait between two looks for the host.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let (message, body) = hellos.try_recv().expect("a greeting");
    assert!(matches!(message, ToHost::Hello { .. }) && body.is_empty());
    assert!(hellos.try_recv().is_err(), "only the greeting");
    fake.abort();
    let _ = fake.await;
    let _ = std::fs::remove_file(&socket);
    task_when(&client, &id, |task| task["chat"]["process"] == "off").await;
}

#[tokio::test]
async fn a_folder_left_half_made_fails_once() {
    let mut chat = Chat::new();
    chat.fake(
        "git",
        "#!/bin/sh\ncase \" $* \" in *\" worktree add \"*) touch \"$HOME/adding\"; sleep 5; exit 1;; esac\nexec /usr/bin/git \"$@\"\n",
    );
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let project = project(&chat, &client, &[]).await;
    let id = start(&client, in_worktree(&project)).await;
    let marker = chat.daemon.home.path().join("adding");
    until("git adds the work folder", || marker.exists()).await;
    drop(client);
    chat.daemon.stop();
    chat.relaunch();
    let client = chat.daemon.client().await;
    let task = get(&client, &id).await;
    assert_eq!(task["state"], "failed");
    assert_eq!(task["reason"], "start_failed");
    assert_eq!(task["chat"]["generation"], 0);
    assert_eq!(task["chat"]["waiting"], 0);
    let rows = chat.query("SELECT state FROM agents_instructions").await;
    assert_eq!(rows, ["withdrawn"]);
    assert_eq!(chat.hosts(), Vec::<i32>::new());
}

#[tokio::test]
async fn a_start_stopped_with_the_daemon_goes_on() {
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
    chat.terminate(PATIENCE).await;
    chat.relaunch();
    let client = chat.daemon.client().await;
    task_when(&client, &id, |task| task["chat"]["process"] == "on").await;
    let rows = chat.rows().await;
    assert!(rows[0].ends_with(":queued"), "{rows:?}");
    assert_eq!(chat.record().await["paused"], "restarted");
    change(&client, &id, json!({"type":"resume"})).await;
    chat.rows_when(|rows| rows[0].ends_with(":accepted")).await;
    state(&client, &id, "idle").await;
    assert_eq!(instructs(&chat.received()), 1);
}

#[tokio::test]
async fn chats_come_back_without_tmux() {
    let mut chat = Chat::launched();
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    drop(client);
    chat.terminate(PATIENCE).await;
    chat.daemon.tmux_failure_wrapper("list-sessions");
    let marker = chat.daemon.home.path().join("fail-tmux");
    std::fs::write(&marker, "").expect("marker");
    chat.relaunch();
    let client = chat.daemon.client().await;
    let problems = || async {
        let info = call(&client, "system.info", json!({})).await;
        info["startupProblems"].as_array().map_or(0, Vec::len)
    };
    assert_eq!(problems().await, 1);
    submit(&client, &id, "A", "send").await;
    chat.rows_when(|rows| rows.iter().any(|row| row == "A:accepted"))
        .await;
    let before = state(&client, &id, "idle").await;
    std::fs::remove_file(&marker).expect("tmux answers");
    let deadline = std::time::Instant::now() + PATIENCE;
    while problems().await > 0 {
        assert!(std::time::Instant::now() < deadline, "tmux is read");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let after = get(&client, &id).await;
    assert_eq!(after["state"], before["state"]);
    assert_eq!(after["chat"], before["chat"]);
}

#[tokio::test]
async fn a_broken_record_does_not_stop_the_daemon() {
    let mut chat = Chat::launched();
    let client = chat.daemon.client().await;
    let broken = chat.start(&client, "one").await;
    state(&client, &broken, "idle").await;
    let whole = chat.start(&client, "two").await;
    state(&client, &whole, "idle").await;
    drop(client);
    chat.terminate(PATIENCE).await;
    chat.execute(&format!(
        "UPDATE agents_chats SET body='{{' WHERE id='{broken}'"
    ))
    .await;
    chat.relaunch();
    let client = chat.daemon.client().await;
    let task = get(&client, &broken).await;
    assert_eq!(task["chat"]["process"], "unknown");
    assert_eq!(of_kind(&items(&client, &broken).await, "answer").len(), 1);
    submit(&client, &whole, "A", "send").await;
    items_when(&client, &whole, |items| of_kind(items, "answer").len() == 2).await;
}
