//! Opening a conversation again, with a real daemon, real hosts and the scripted tool.

mod support;

use serde_json::{Value, json};
use std::os::unix::process::ExitStatusExt;
use support::chat::*;

async fn reopen(client: &devbox_cli::client::Client, id: &str, generation: u32) -> Value {
    let params = json!({"id":id,"generation":generation});
    call(client, "agents.reopen", params).await
}

/// The same for one whose tool has to be ended first, once the user has said yes to that.
async fn reopen_confirmed(client: &devbox_cli::client::Client, id: &str, generation: u32) -> Value {
    let params = json!({"id":id,"generation":generation});
    let params = confirmed(client, "agents.reopen", params).await;
    call(client, "agents.reopen", params).await
}

async fn refusal(client: &devbox_cli::client::Client, id: &str, generation: u32) -> String {
    let params = json!({"id":id,"generation":generation});
    refused(client, "agents.reopen", params).await.0
}

/// Once the tool of `generation` is open.
async fn opened_as(client: &devbox_cli::client::Client, id: &str, generation: u32) -> Value {
    task_when(client, id, |task| {
        task["chat"]["generation"] == generation && task["chat"]["process"] == "on"
    })
    .await
}

async fn closed(client: &devbox_cli::client::Client, id: &str) -> Value {
    task_when(client, id, |task| task["chat"]["process"] == "off").await
}

async fn resume(client: &devbox_cli::client::Client, id: &str, generation: u32) {
    let params = json!({"id":id,"generation":generation,"change":{"type":"resume"}});
    call(client, "agents.queue", params).await;
}

async fn send(client: &devbox_cli::client::Client, id: &str, words: &str, generation: u32) {
    let mut params = submission(id, words, text(words), "send");
    params["generation"] = json!(generation);
    call(client, "agents.submit", params).await;
}

/// What each tool was opened with, in their order.
fn opens(chat: &Chat) -> Vec<Value> {
    let received = chat.received();
    received
        .iter()
        .filter_map(|line| line.get("open").cloned())
        .collect()
}

/// The first line of each tool: its arguments and variables.
fn starts(chat: &Chat) -> Vec<Value> {
    let mut lines = chat.received();
    lines.retain(|line| line.get("argv").is_some());
    lines
}

/// Changes what the tool kept of its conversation.
fn tool_kept(chat: &Chat, change: impl FnOnce(&mut Value)) {
    let mut path = chat.script.clone().into_os_string();
    path.push(".state.json");
    let kept = std::fs::read_to_string(&path).expect("state of the tool");
    let mut kept: Value = serde_json::from_str(&kept).expect("JSON");
    change(&mut kept);
    std::fs::write(path, kept.to_string()).expect("state of the tool");
}

fn tool_has(chat: &Chat, instruction: &str) {
    tool_kept(chat, |kept| {
        kept["accepted"]
            .as_array_mut()
            .expect("accepted")
            .push(json!(instruction));
    });
}

fn synthetic_file(chat: &Chat, name: &str, content: Option<&str>) {
    let folder = chat.folder.join(".synthetic");
    std::fs::create_dir_all(&folder).expect("folder");
    match content {
        Some(content) => std::fs::write(folder.join(name), content).expect("file"),
        None => std::fs::remove_file(folder.join(name)).expect("file"),
    }
}

fn opens_and_leaves() -> Value {
    let said = json!({"conversation":"$id","version":"1.0.0","replaced":false});
    on("open", vec![event("opened", said), json!({"exit":0})])
}

fn answers_and_leaves() -> Value {
    let actions = vec![accepted(), turn_started(), turn_ended(), json!({"exit":0})];
    on("instruct", actions)
}

async fn stops_at_start_stored() {
    let mut chat = Chat::faulted("start.stored");
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    drop(client);
    chat.dies().await;
    chat.relaunch();
    let client = chat.daemon.client().await;
    let task = state(&client, &id, "failed").await;
    assert_eq!(task["reason"], "start_failed");
    assert!(chat.rows().await[0].ends_with(":queued"));
    reopen(&client, &id, 1).await;
    opened_as(&client, &id, 2).await;
    resume(&client, &id, 2).await;
    chat.rows_when(|rows| rows[0].ends_with(":accepted")).await;
    state(&client, &id, "idle").await;
    assert_eq!(instructs(&chat.received()), 1);
}

async fn stops_at_reopen_stored() {
    let mut chat = Chat::faulted("reopen.stored");
    chat.write_script(opens_and_leaves());
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "").await;
    closed(&client, &id).await;
    chat.write_script(json!([]));
    let params = submission(&id, "go", text("go"), "send");
    // The daemon ends right after its answer, which may be lost with it.
    let _ = client.raw_call("agents.submit", params, None).await;
    drop(client);
    chat.dies().await;
    chat.relaunch();
    let client = chat.daemon.client().await;
    let task = state(&client, &id, "failed").await;
    assert_eq!(task["reason"], "start_failed");
    assert_eq!(task["chat"]["generation"], 2);
    assert_eq!(chat.rows().await, ["go:queued"]);
    reopen(&client, &id, 2).await;
    opened_as(&client, &id, 3).await;
    resume(&client, &id, 3).await;
    chat.rows_when(|rows| rows == ["go:accepted"]).await;
    state(&client, &id, "idle").await;
    assert_eq!(instructs(&chat.received()), 1);
}

#[tokio::test]
async fn the_two_stop_points_that_need_reopening() {
    stops_at_start_stored().await;
    stops_at_reopen_stored().await;
}

#[tokio::test]
async fn a_tool_that_dies_in_a_turn_sends_nothing_by_itself() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let actions = vec![turn_started(), json!({"waitFor":gate}), json!({"exit":1})];
    chat.write_script(on("instruct", actions));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    turn_open(&chat).await;
    submit(&client, &id, "A", "queue").await;
    std::fs::write(&gate, "").expect("gate");
    state(&client, &id, "failed").await;
    let rows = chat.rows().await;
    assert!(
        rows[0].ends_with(":unknown") && rows[1] == "A:queued",
        "{rows:?}"
    );
    assert_eq!(chat.record().await["paused"], "ended");
    let params = submission(&id, "B", text("B"), "send");
    let (code, _) = refused(&client, "agents.submit", params).await;
    assert_eq!(code, "agents.chat_off");
    let params = json!({"id":id,"generation":1,"change":{"type":"resume"}});
    let (code, _) = refused(&client, "agents.queue", params).await;
    assert_eq!(code, "agents.chat_off");
    chat.write_script(json!([]));
    let task = reopen(&client, &id, 1).await;
    assert_ne!(task["state"], "failed", "{task}");
    opened_as(&client, &id, 2).await;
    assert_eq!(instructs(&chat.received()), 1);
    send(&client, &id, "B", 2).await;
    chat.rows_when(|rows| rows.iter().any(|row| row == "B:accepted"))
        .await;
    state(&client, &id, "idle").await;
    assert_eq!(chat.told(), ["go", "B"]);
    assert!(chat.rows().await.contains(&"A:queued".to_owned()));
}

async fn a_stop_that_is_not_answered() {
    let chat = Chat::launched();
    chat.write_script(json!([
        {"on":"instruct","do":[accepted(), turn_started()]},
        {"on":"interrupt","do":[]},
    ]));
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    turn_open(&chat).await;
    let turn = chat.record().await["turn"]["id"].clone();
    let params = json!({"id":id,"generation":1,"what":{"type":"turn","turn":turn}});
    call(&client, "agents.interrupt", params).await;
    submit(&client, &id, "A", "queue").await;
    assert_eq!(refusal(&client, &id, 1).await, "agents.turn_running");
    // As if ten seconds had passed.
    chat.execute("UPDATE agents_chats SET body=json_set(body,'$.stopping',0)")
        .await;
    chat.write_script(json!([]));
    reopen_confirmed(&client, &id, 1).await;
    opened_as(&client, &id, 2).await;
    assert_eq!(chat.record().await["paused"], "ended");
    assert_eq!(chat.told(), ["go"]);
    resume(&client, &id, 2).await;
    chat.rows_when(|rows| rows.iter().any(|row| row == "A:accepted"))
        .await;
    assert_eq!(chat.told(), ["go", "A"]);
}

async fn an_instruction_without_a_word() {
    let chat = Chat::launched();
    chat.write_script(on("instruct", Vec::new()));
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    send(&client, &id, "X", 1).await;
    until("the tool has X", || chat.told() == ["X"]).await;
    submit(&client, &id, "A", "queue").await;
    assert_eq!(refusal(&client, &id, 1).await, "agents.turn_running");
    // As if thirty seconds had passed.
    chat.execute("UPDATE agents_instructions SET body=json_set(body,'$.sentMs',0) WHERE id='X'")
        .await;
    tool_has(&chat, "X");
    chat.write_script(json!([]));
    reopen_confirmed(&client, &id, 1).await;
    opened_as(&client, &id, 2).await;
    chat.rows_when(|rows| rows.iter().any(|row| row == "X:accepted"))
        .await;
    assert_eq!(chat.rows().await, ["X:accepted", "A:queued"]);
    assert_eq!(chat.record().await["paused"], "ended");
    assert_eq!(chat.told(), ["X"]);
}

#[tokio::test]
async fn reopening_never_sends_what_waits() {
    a_stop_that_is_not_answered().await;
    an_instruction_without_a_word().await;
}

/// The turn of X ends without a word on X, with A reserved. `found`: the tool's history has X.
async fn checks_a_delivery(found: bool) {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let actions = vec![turn_started(), json!({"waitFor":gate}), turn_ended()];
    chat.write_script(on("instruct", actions));
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    send(&client, &id, "X", 1).await;
    turn_open(&chat).await;
    submit(&client, &id, "A", "queue").await;
    std::fs::write(&gate, "").expect("gate");
    chat.rows_when(|rows| rows.iter().any(|row| row == "X:unknown"))
        .await;
    state(&client, &id, "idle").await;
    tool_has(&chat, "X");
    if !found {
        synthetic_file(&chat, "recall.json", Some(r#"{"unsettled":[]}"#));
    }
    chat.write_script(json!([]));
    reopen(&client, &id, 1).await;
    opened_as(&client, &id, 2).await;
    let expected = if found { json!(["X"]) } else { json!([]) };
    assert_eq!(opens(&chat)[1]["unsettled"], expected);
    let row = if found { "X:accepted" } else { "X:unknown" };
    chat.rows_when(|rows| rows.iter().any(|one| one == row))
        .await;
    assert_eq!(chat.record().await["paused"], "ended");
    assert_eq!(instructs(&chat.received()), 1);
    if found {
        assert_eq!(of_kind(&items(&client, &id).await, "user").len(), 1);
    }
}

#[tokio::test]
async fn checking_a_delivery_sends_nothing() {
    checks_a_delivery(true).await;
    checks_a_delivery(false).await;
}

#[tokio::test]
async fn a_closed_chat_opens_for_an_instruction() {
    let chat = Chat::launched();
    chat.write_script(answers_and_leaves());
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    closed(&client, &id).await;
    send(&client, &id, "B", 1).await;
    chat.rows_when(|rows| rows.iter().any(|row| row == "B:accepted"))
        .await;
    // Its tool leaves again, and a reservation opens it like a send.
    closed(&client, &id).await;
    chat.write_script(json!([]));
    let mut params = submission(&id, "C", text("C"), "queue");
    params["generation"] = json!(2);
    call(&client, "agents.submit", params).await;
    chat.rows_when(|rows| rows.iter().any(|row| row == "C:accepted"))
        .await;
    state(&client, &id, "idle").await;
    opened_as(&client, &id, 3).await;
    let first = opens(&chat)[0]["fresh"].clone();
    let argv = starts(&chat)[1]["argv"].clone();
    assert_eq!(argv[1], "--resume", "{argv}");
    assert_eq!(argv[2], first);
    assert_eq!(chat.told(), ["go", "B", "C"]);
}

#[tokio::test]
async fn reopening_asks_what_the_tool_kept() {
    let chat = Chat::launched();
    chat.write_script(on("instruct", vec![json!({"exit":1})]));
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    send(&client, &id, "X", 1).await;
    state(&client, &id, "failed").await;
    assert_eq!(chat.rows().await, ["X:unknown"]);
    chat.write_script(json!([]));
    synthetic_file(&chat, "environment", Some("kept-value"));
    let cases = [
        (Some(r#"{"unsettled":[]}"#), json!([])),
        (None, json!(["X"])),
        (Some("{PRIVATE-content"), json!(["X"])),
    ];
    for (number, (recall, unsettled)) in (1..).zip(cases) {
        match recall {
            Some(recall) => synthetic_file(&chat, "recall.json", Some(recall)),
            None => synthetic_file(&chat, "recall.json", None),
        }
        reopen(&client, &id, number).await;
        opened_as(&client, &id, number + 1).await;
        let at = number as usize;
        assert_eq!(opens(&chat)[at]["unsettled"], unsettled, "{number}");
        assert_eq!(starts(&chat)[at]["settings"], "kept-value");
        assert_eq!(chat.rows().await, ["X:unknown"]);
    }
    let log = chat.log();
    assert!(log.contains("InvalidData"));
    let folder = chat.folder.to_str().expect("path");
    for private in ["PRIVATE-content", "recall.json", folder] {
        assert!(!log.contains(private), "{private}: {log}");
    }
}

/// The tool answers the opening with another conversation than the one asked for.
async fn another_one_after_an_instruction() {
    let chat = Chat::launched();
    chat.write_script(answers_and_leaves());
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    closed(&client, &id).await;
    let said = json!({"conversation":"other","version":"1.0.0","replaced":false});
    chat.write_script(on("open", vec![event("opened", said)]));
    send(&client, &id, "B", 1).await;
    let task = state(&client, &id, "failed").await;
    assert_eq!(task["reason"], "open_failed");
    chat.rows_when(|rows| rows.iter().any(|row| row == "B:queued"))
        .await;
    assert_eq!(chat.record().await["paused"], "ended");
    closed(&client, &id).await;
    assert_eq!(chat.told(), ["go"]);
    assert_ne!(chat.record().await["conversation"]["id"], "other");
}

async fn another_one_before_any_instruction() {
    let chat = Chat::launched();
    chat.write_script(opens_and_leaves());
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "").await;
    closed(&client, &id).await;
    let before = chat.record().await["conversation"]["id"].clone();
    tool_kept(&chat, |kept| kept["conversation"] = json!("other"));
    chat.write_script(json!([]));
    reopen(&client, &id, 1).await;
    opened_as(&client, &id, 2).await;
    assert_ne!(chat.record().await["conversation"]["id"], before);
    let items = items_when(&client, &id, |items| !items.is_empty()).await;
    assert_eq!(notices(&items, "newConversation").len(), 1);
    assert_eq!(instructs(&chat.received()), 0);
}

#[tokio::test]
async fn another_conversation_is_never_continued() {
    another_one_after_an_instruction().await;
    another_one_before_any_instruction().await;
}

#[tokio::test]
async fn what_cannot_be_opened_says_so() {
    let mut chat = Chat::new();
    chat.fake(
        "git",
        "#!/bin/sh\ncase \" $* \" in *\" worktree add \"*) exit 1;; esac\nexec /usr/bin/git \"$@\"\n",
    );
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let project = project(&chat, &client, &[]).await;
    let never = start(&client, in_worktree(&project)).await;
    state(&client, &never, "failed").await;
    assert_eq!(
        refusal(&client, &never, 0).await,
        "agents.resume_unavailable"
    );

    chat.write_script(on("instruct", vec![accepted(), turn_started()]));
    let id = chat.opened(&client).await;
    assert_eq!(refusal(&client, &id, 1).await, "agents.chat_open");
    assert_eq!(refusal(&client, &id, 2).await, "agents.chat_changed");
    send(&client, &id, "go", 1).await;
    state(&client, &id, "running").await;
    assert_eq!(refusal(&client, &id, 1).await, "agents.turn_running");
    assert_eq!(starts(&chat).len(), 1);

    chat.write_script(opens_and_leaves());
    let gone = chat.start(&client, "").await;
    closed(&client, &gone).await;
    std::fs::remove_dir_all(&chat.folder).expect("work folder");
    assert_eq!(refusal(&client, &gone, 1).await, "agents.folder_invalid");
    let params = submission(&gone, "lost", text("lost"), "send");
    let (code, _) = refused(&client, "agents.submit", params).await;
    assert_eq!(code, "agents.folder_invalid");
    // What only waits opens nothing, so a folder that is gone does not matter to it.
    let params = json!({"id":gone,"generation":1,"change":{"type":"pause"}});
    call(&client, "agents.queue", params).await;
    chat.execute(&format!(
        "UPDATE agents_chats SET body=json_set(body,'$.paused','user') WHERE id='{gone}'"
    ))
    .await;
    let params = submission(&gone, "later", text("later"), "queue");
    call(&client, "agents.submit", params).await;
    chat.execute(&format!(
        "UPDATE agents_chats SET body='{{' WHERE id='{gone}'"
    ))
    .await;
    assert_eq!(
        refusal(&client, &gone, 1).await,
        "agents.resume_unavailable"
    );
    assert_eq!(starts(&chat).len(), 2);
    let rows = chat
        .query("SELECT id FROM agents_instructions WHERE id='lost'")
        .await;
    assert!(rows.is_empty(), "nothing was stored");
}

/// Binds the socket of generation 1 in a process of its own that only refuses the protocol, with
/// the command line of a host of this task and generation.
const FOREIGN_HOST: &str = r#"
import json, os, signal, socket, struct, sys
if "DEAF" in os.environ:
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
server = socket.socket(socket.AF_UNIX)
server.bind(sys.argv[1])
server.listen()
header = json.dumps({"type": "refused", "protocol": 99, "reason": "protocol"}).encode()
while True:
    peer, _ = server.accept()
    # Who only looks whether somebody listens leaves at once.
    try:
        if peer.recv(65536):
            peer.sendall(struct.pack("<II", len(header), 0) + header)
    except OSError:
        pass
    peer.close()
"#;

/// An opened conversation whose host is gone, with the daemon stopped and nothing on its socket.
async fn without_its_host(chat: &mut Chat) -> (String, std::path::PathBuf) {
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    drop(client);
    chat.daemon.stop();
    support::hosts::end_hosts(&chat.daemon.instance);
    until("the host is gone", || chat.hosts().is_empty()).await;
    let socket = chat.daemon.paths.agent_socket(&id, 1);
    let _ = std::fs::remove_file(&socket);
    (id, socket)
}

async fn unknown(client: &devbox_cli::client::Client, id: &str) {
    task_when(client, id, |task| task["chat"]["process"] == "unknown").await;
}

/// A host of another protocol is told to end by the signal alone. One that is `deaf` to it is
/// ended with the processes of the task, which the user has confirmed.
async fn a_host_of_another_protocol(deaf: bool) {
    let mut chat = Chat::launched();
    let (id, socket) = without_its_host(&mut chat).await;
    let mut host = std::process::Command::new("python3");
    if deaf {
        host.env("DEAF", "1").env("DEVBOX_AGENT_ID", &id);
    }
    let mut host = host
        .args(["-I", "-c", FOREIGN_HOST])
        .arg(&socket)
        .args(["--instance", &chat.daemon.instance, "agent-host"])
        .args(["--task", &id, "--generation", "1"])
        .env("DEVBOX_INSTANCE", &chat.daemon.instance)
        .spawn()
        .map(support::ChildGuard)
        .expect("host");
    until("the host listens", || socket.exists()).await;
    chat.relaunch();
    let client = chat.daemon.client().await;
    unknown(&client, &id).await;
    reopen_confirmed(&client, &id, 1).await;
    opened_as(&client, &id, 2).await;
    let patience = std::time::Instant::now() + PATIENCE;
    let ended = loop {
        if let Some(ended) = host.0.try_wait().expect("host") {
            break ended;
        }
        assert!(std::time::Instant::now() < patience, "the host has ended");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    };
    let signal = if deaf { 9 } else { 15 };
    assert_eq!(ended.signal(), Some(signal), "deaf: {deaf}");
}

/// A host of this version that cannot be taken up, because what is stored of the adapter is of
/// another one.
async fn a_host_that_cannot_be_taken_up() {
    let mut chat = Chat::launched();
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    drop(client);
    chat.terminate(PATIENCE).await;
    chat.execute(r#"UPDATE agents_chats SET adapter='{"version":99,"state":""}'"#)
        .await;
    chat.relaunch();
    let client = chat.daemon.client().await;
    unknown(&client, &id).await;
    reopen_confirmed(&client, &id, 1).await;
    opened_as(&client, &id, 2).await;
}

/// Greets as generation 1 and then does nothing, whatever it is told. Its pid is nobody's.
async fn greets_and_stays(listener: tokio::net::UnixListener, task: String) {
    use devbox_harness::wire::{FromHost, PROTOCOL, ToHost, read_frame, write_frame};
    let mut held = Vec::new();
    while let Ok((mut stream, _)) = listener.accept().await {
        if let Ok(Some(_)) = read_frame::<ToHost>(&mut stream).await {
            let answer = FromHost::Hello {
                protocol: PROTOCOL,
                task: task.clone(),
                generation: 1,
                host_pid: 0,
                first_seq: 1,
                next_seq: 1000,
                last_write: 0,
            };
            let _ = write_frame(&mut stream, &answer, &[]).await;
        }
        held.push(stream);
    }
}

async fn a_host_that_never_leaves() {
    let mut chat = Chat::launched();
    let (id, socket) = without_its_host(&mut chat).await;
    chat.execute(r#"UPDATE agents_chats SET adapter='{"version":99,"state":""}'"#)
        .await;
    let listener = tokio::net::UnixListener::bind(&socket).expect("fake host");
    let fake = tokio::spawn(greets_and_stays(listener, id.clone()));
    chat.relaunch();
    let client = chat.daemon.client().await;
    unknown(&client, &id).await;
    let asked = json!({"id":id,"generation":1});
    let confirmed = confirmed(&client, "agents.reopen", asked).await;
    let (code, _) = refused(&client, "agents.reopen", confirmed.clone()).await;
    assert_eq!(code, "agents.old_process");
    fake.abort();
    let _ = fake.await;
    let _ = std::fs::remove_file(&socket);
    call(&client, "agents.reopen", confirmed).await;
    opened_as(&client, &id, 2).await;
}

#[tokio::test]
async fn a_conversation_with_a_process_of_before_can_be_opened_again() {
    a_host_of_another_protocol(false).await;
    a_host_of_another_protocol(true).await;
    a_host_that_cannot_be_taken_up().await;
    a_host_that_never_leaves().await;
}
