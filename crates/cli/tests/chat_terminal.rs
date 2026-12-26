//! A conversation goes on in the terminal and comes back: with a real daemon, its own tmux server
//! and the scripted tool of each of the tools. What `agents.to_terminal` refuses is here too.

mod support;

use devbox_cli::client::Client;
use serde_json::{Value, json};
use std::{fs::File, path::Path, time::Instant};
use support::{acp::REGISTERED, chat::*, hosts::gone, rpc::PI, scripted::*, terminal::*, trust::*};

/// Those with a program for the terminal.
const TOOLS: [Tool; 6] = [
    Tool::Codex,
    Tool::Claude,
    Tool::OpenCode,
    Tool::Antigravity,
    Tool::Pi,
    Tool::Omp,
];

/// `agents.start` that goes on with the conversation of the task `id` of `profile`.
fn carry_on(id: &str, profile: &str) -> Value {
    let mut request = request(json!({"kind":"past","task":id}), profile, "");
    request["title"] = Value::Null;
    request
}

/// The task of `request` starts. No program runs in the terminal of the one before any more.
async fn comes_back(client: &Client, request: Value) -> String {
    let task = once_known(client, "agents.start", request).await;
    task["id"].as_str().expect("id").to_owned()
}

async fn may_go_on(client: &Client, id: &str) -> Value {
    call(client, "agents.past", json!({"id":id})).await["carryOn"].clone()
}

/// The moved `task` ends with the program in its terminal, which the user confirmed. Without the
/// scopes of systemd the daemon does not wait for the end of that program, so it is waited for here.
async fn closes(client: &Client, chat: &Chat, task: &Value) {
    let programs = chat.in_terminal(&task["sessionId"]);
    assert_eq!(programs.len(), 1, "one program");
    let end = json!({"id":task["id"],"stopRunning":true});
    call(client, "agents.close", end).await;
    gone(programs[0]).await;
}

async fn tasks(chat: &Chat) -> usize {
    chat.query("SELECT id FROM agents_tasks").await.len()
}

/// Every stored row of the conversation `id`.
async fn stored(chat: &Chat, id: &str) -> Vec<String> {
    let tables = [
        ("agents_tasks", "id"),
        ("agents_chats", "id"),
        ("agents_instructions", "chat"),
    ];
    let mut rows = vec![];
    for (table, column) in tables {
        let sql = format!("SELECT body FROM {table} WHERE {column}='{id}' ORDER BY rowid");
        rows.extend(chat.query(&sql).await);
    }
    rows
}

/// There, one line, back, one more answer. `overlaps`: how often two had it open at a time.
async fn there_and_back(
    client: &Client,
    chat: &Chat,
    first: &str,
    moved: &Value,
    overlaps: impl Fn() -> usize,
) {
    let conversation = chat.conversation_of(first).await;
    let task = &moved["task"];
    chat.answers_there(task, "there").await;
    assert_eq!(chat.hosts(), Vec::<i32>::new());
    closes(client, chat, task).await;

    let request = carry_on(first, task["profile"].as_str().expect("profile"));
    let back = comes_back(client, request).await;
    task_when(client, &back, |task| task["chat"]["process"] == "on").await;
    let instruction = submission(&back, "again", text("again"), "queue");
    call(client, "agents.submit", instruction).await;
    answers(client, &back).await;
    assert_eq!(chat.conversation_of(&back).await, conversation);
    assert_eq!(overlaps(), 0);
}

#[tokio::test]
async fn one_program_at_a_time_in_every_tool() {
    for tool in TOOLS {
        let scripted = Scripted::launched(tool);
        let chat = scripted.chat();
        let client = chat.daemon.client().await;
        let first = answered(&client, scripted.request("하나")).await;
        let moved = scripted.moves(&client, &first).await;
        there_and_back(&client, chat, &first, &moved, || scripted.overlaps()).await;
    }
    // The tool does not end when its input is closed, nor when it is asked to.
    let chat = Chat::launched();
    chat.write_script(json!([{"on":"open","do":[{"hang":true}, opened()]}]));
    let client = chat.daemon.client().await;
    let first = answered(&client, chat.request("하나")).await;
    let moved = moves(&client, &first).await;
    chat.write_script(json!([]));
    let log = chat.script.with_file_name("overlap.log");
    let overlaps = || std::fs::read_to_string(&log).map_or(0, |log| log.lines().count());
    there_and_back(&client, &chat, &first, &moved, overlaps).await;
}

fn opened() -> Value {
    let said = json!({"conversation":"$id","version":"1.0.0","replaced":false});
    event("opened", said)
}

#[tokio::test]
async fn it_does_not_come_back_while_the_terminal_runs() {
    for tool in TOOLS {
        let scripted = Scripted::launched(tool);
        let chat = scripted.chat();
        let client = chat.daemon.client().await;
        let id = answered(&client, scripted.request("하나")).await;
        let task = scripted.moves(&client, &id).await["task"].clone();
        chat.answers_there(&task, "there").await;
        let profile = task["profile"].as_str().expect("profile");
        let cannot = async |reason: &str| {
            let refusal = refused(&client, "agents.start", carry_on(&id, profile)).await;
            let expected = ("agents.past_unavailable".into(), json!({"reason":reason}));
            assert_eq!(refusal, expected, "{tool:?}");
            let no = json!({"state":"no","reason":reason});
            assert_eq!(may_go_on(&client, &id).await, no, "{tool:?}");
            assert_eq!(tasks(chat).await, 1, "{tool:?}");
            assert_eq!(chat.hosts(), Vec::<i32>::new(), "{tool:?}");
        };
        cannot("running").await;
        chat.leaves_there(&client, &task).await;
        cannot("open").await;
        ends_as_shown(&client, &id).await;
        let ready = json!({"state":"ready","alone":false});
        assert_eq!(may_go_on(&client, &id).await, ready, "{tool:?}");
        let back = comes_back(&client, carry_on(&id, profile)).await;
        task_when(&client, &back, |task| task["chat"]["process"] == "on").await;
        assert_eq!(scripted.overlaps(), 0, "{tool:?}");
    }
}

/// Without a confirmation: nothing runs.
async fn ends_as_shown(client: &Client, id: &str) {
    let end = json!({"id":id,"stopRunning":false});
    once_known(client, "agents.close", end).await;
}

/// Has the thread open, as a server that Codex left does. It goes when the file is dropped.
fn holds(codex: &support::codex::Codex, thread: &Value) -> File {
    let thread = thread["id"].as_str().expect("thread");
    let lock = codex.home.join(format!("fake-threads/{thread}.lock"));
    let file = File::options().write(true).open(lock).expect("lock");
    file.try_lock().expect("nobody has it open");
    file
}

#[tokio::test]
async fn codex_lets_go_after_a_while() {
    let scripted = Scripted::launched(Tool::Codex);
    let Scripted::Codex(codex) = &scripted else {
        unreachable!()
    };
    let chat = &codex.chat;
    let client = chat.daemon.client().await;
    let id = answered(&client, codex.request("하나")).await;
    let task = scripted.moves(&client, &id).await["task"].clone();
    chat.answers_there(&task, "there").await;
    closes(&client, chat, &task).await;

    let held = holds(codex, &chat.conversation_of(&id).await);
    let back = comes_back(&client, carry_on(&id, "codex")).await;
    let shown = async || call(&client, "agents.conversation", json!({"id":back})).await;
    let end = Instant::now() + PATIENCE;
    while shown().await["waitsTool"] != true {
        assert!(Instant::now() < end, "{}", shown().await);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let instruction = submission(&back, "later", text("later"), "queue");
    call(&client, "agents.submit", instruction).await;
    // Longer than it takes to ask once more.
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    assert_ne!(get(&client, &back).await["state"], "failed");
    assert_eq!(shown().await["waitsTool"], true);
    assert_eq!(codex.told(), ["하나"]);
    drop(held);
    answers(&client, &back).await;
    assert_eq!(shown().await.get("waitsTool"), None);
    assert_eq!(codex.told(), ["하나", "later"]);

    // No terminal had this one: whoever has it open does not go by itself.
    let other = answered(&client, codex.request("둘")).await;
    ends_as_shown(&client, &other).await;
    let _held = holds(codex, &chat.conversation_of(&other).await);
    let resumed = codex.sent("thread/resume").len();
    let failed = start(&client, carry_on(&other, "codex")).await;
    state(&client, &failed, "failed").await;
    let shown = call(&client, "agents.conversation", json!({"id":failed})).await;
    let why = json!({"type":"open","why":{"type":"inUse"}});
    assert_eq!(shown["failure"], why);
    assert_eq!(codex.sent("thread/resume").len(), resumed + 1, "asked once");
}

#[tokio::test]
async fn a_move_ends_the_host_and_opens_one_terminal() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let id = answered(&client, chat.request("하나")).await;
    let before = get(&client, &id).await;
    let processes = [chat.hosts(), chat.tools()].concat();
    assert!(processes.len() >= 2, "{processes:?}");
    let answer = moves(&client, &id).await;
    for process in processes {
        gone(process).await;
    }
    assert_eq!(answer["withdrawn"], json!([]));
    let task = &answer["task"];
    for field in [
        "title",
        "workdir",
        "location",
        "projectId",
        "branch",
        "createdMs",
    ] {
        assert_eq!(task[field], before[field], "{field}");
    }
    assert_eq!(task.get("chat"), None);
    chat.answers_there(task, "there").await;
    let sessions = chat
        .daemon
        .tmux(&["list-sessions", "-F", "#{session_name}"]);
    assert_eq!(
        sessions.trim(),
        task["terminalId"].as_str().expect("terminal")
    );
    // What was said in the conversation is still read.
    assert_eq!(of_kind(&items(&client, &id).await, "answer").len(), 1);
    for (method, params) in [
        ("agents.submit", submission(&id, "x", text("x"), "queue")),
        ("agents.reopen", json!({"id":id,"generation":1})),
        (
            "agents.to_terminal",
            json!({"id":id,"generation":1,"plan":"old","stopRunning":false}),
        ),
    ] {
        let (code, _) = refused(&client, method, params).await;
        assert_eq!(code, "agents.not_chat", "{method}");
    }
    // The conversation is a thing of the tool's, and its title of the user's.
    let log = chat.log();
    let conversation = chat.conversation_of(&id).await;
    assert!(log.contains(&id), "{log}");
    assert!(!log.contains(conversation["id"].as_str().expect("ID")));

    // The user registered this tool, and nobody knows its command for the terminal.
    let own = support::acp::AcpChat::launched(REGISTERED, json!({}));
    let client = own.chat.daemon.client().await;
    let id = start_with(&client, &own.request("하나"), "use").await;
    answers(&client, &id).await;
    let before = (stored(&own.chat, &id).await, own.chat.hosts(), own.tools());
    let refusal = refused(
        &client,
        "agents.to_terminal",
        to_terminal(&client, &id).await,
    )
    .await;
    let expected = ("agents.past_unavailable".into(), json!({"reason":"tool"}));
    assert_eq!(refusal, expected);
    let after = (stored(&own.chat, &id).await, own.chat.hosts(), own.tools());
    assert_eq!(after, before);
}

/// A turn that does `then` and stays open.
fn turn(then: Vec<Value>) -> Value {
    let mut actions = vec![accepted(), turn_started()];
    actions.extend(then);
    json!({"on":"instruct","do":actions})
}

fn approval() -> Value {
    let ask = json!({"type":"permission","action":"command","subject":"rm x"});
    let body = json!({"kind":"request","id":"r","ask":ask,"answers":["allowOnce","refuse"],
        "complete":true,"state":{"type":"open"}});
    event(
        "item",
        json!({"key":"r","turn":"$turn","open":true,"body":body}),
    )
}

/// The conversation has a turn, and nothing is on its way to the tool or from it any more: its rows
/// change no more by themselves.
async fn in_turn(chat: &Chat, id: &str, stops: bool) -> Value {
    let end = Instant::now() + PATIENCE;
    loop {
        let record: Value = serde_json::from_str(&stored(chat, id).await[1]).expect("record");
        if record["turn"].is_object()
            && record["sentWrite"] == record["written"]
            && record["stopping"].is_i64() == stops
        {
            return record["turn"]["id"].clone();
        }
        assert!(Instant::now() < end, "{record}");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

/// The user has said yes to everything that may be asked, and the conversation stays as it is.
async fn is_not_cut(chat: &Chat, client: &Client, id: &str, code: &str) {
    let before = (stored(chat, id).await, chat.hosts(), chat.tools());
    let mut params = to_terminal(client, id).await;
    params["stopRunning"] = json!(true);
    params["confirmed"] = json!("anything");
    let refusal = refused(client, "agents.to_terminal", params).await;
    assert_eq!(refusal.0, code, "{}", refusal.1);
    let after = (stored(chat, id).await, chat.hosts(), chat.tools());
    assert_eq!(after, before, "{code}");
}

#[tokio::test]
async fn a_running_turn_is_never_cut_by_a_move() {
    let running = "agents.turn_running";
    let stays = json!({"on":"interrupt","do":[]});
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    for (then, stops) in [(vec![], false), (vec![], true), (vec![approval()], false)] {
        let asks = !then.is_empty();
        chat.write_script(json!([turn(then), stays]));
        let id = chat.start(&client, "go").await;
        state(&client, &id, if asks { "waiting" } else { "running" }).await;
        let turn = in_turn(&chat, &id, false).await;
        if stops {
            let what = json!({"type":"turn","turn":turn});
            let stop = json!({"id":id,"generation":1,"what":what});
            call(&client, "agents.interrupt", stop).await;
            in_turn(&chat, &id, true).await;
        }
        is_not_cut(&chat, &client, &id, running).await;
        ends(&client, "agents.close", &id, true).await;
    }

    // Nobody knows whether the tool has this one.
    chat.write_script(json!([]));
    let id = answered(&client, chat.request("go")).await;
    let sql = format!("UPDATE agents_instructions SET state='unknown' WHERE chat='{id}'");
    chat.execute(&sql).await;
    is_not_cut(&chat, &client, &id, "agents.delivery_unknown").await;
    ends_as_shown(&client, &id).await;
}

#[tokio::test]
async fn left_work_is_named_before_a_move_ends_it() {
    let chat = Chat::launched();
    let sleep = json!({"spawn":["sleep","300"]});
    let answer = json!({"key":"$turn-answer","turn":"$turn","open":false,
        "body":{"kind":"answer","text":"done","questions":[]}});
    chat.write_script(json!([turn(vec![
        sleep,
        event("item", answer),
        turn_ended()
    ])]));
    let client = chat.daemon.client().await;
    let id = answered(&client, chat.request("go")).await;
    let server = chat.spawned()[0];
    let (code, left) = refused(
        &client,
        "agents.to_terminal",
        to_terminal(&client, &id).await,
    )
    .await;
    assert_eq!(code, "agents.work_running");
    assert_eq!(left["items"], json!(["sleep 300"]));
    assert!(support::hosts::alive(server) && !chat.hosts().is_empty());
    // The work dialog was open while the other window changed settings, without a new generation.
    let stale = confirmed(
        &client,
        "agents.to_terminal",
        to_terminal(&client, &id).await,
    )
    .await;
    let other = chat.daemon.client().await;
    let model = support::settings::set("model", json!("m2"));
    let changed = support::settings::configure(&other, &id, model, json!({})).await;
    assert_eq!(changed["generation"], stale["generation"]);
    let (code, _) = refused(&client, "agents.to_terminal", stale).await;
    assert_eq!(code, "agents.state_changed");
    assert!(support::hosts::alive(server) && !chat.hosts().is_empty());
    // Two that wait go back to the user, in the order in which they would have gone.
    change(&client, &id, json!({"type":"pause"})).await;
    for words in ["two", "three"] {
        submit(&client, &id, words, "queue").await;
    }
    let yes = confirmed(
        &client,
        "agents.to_terminal",
        to_terminal(&client, &id).await,
    )
    .await;
    let answer = call(&client, "agents.to_terminal", yes).await;
    assert_eq!(answer["withdrawn"], json!([text("two"), text("three")]));
    gone(server).await;
    chat.answers_there(&answer["task"], "there").await;
    let rows = chat.rows().await;
    assert_eq!(rows[1..], ["two:withdrawn", "three:withdrawn"]);
    assert_eq!(chat.told(), ["go"]);
}

/// Has the stored task go on to `session`, as the reports of a terminal do.
async fn goes_on_to(chat: &Chat, id: &str, session: &str) {
    let change = format!("'$.sessionId','{session}'");
    let sql = format!("UPDATE agents_tasks SET body=json_set(body,{change}) WHERE id='{id}'");
    chat.execute(&sql).await;
}

/// The synthetic tool keeps one conversation: from now on this one.
fn tool_has(script: &Path, conversation: &str) {
    let mut kept = script.to_owned().into_os_string();
    kept.push(".state.json");
    let state = std::fs::read_to_string(&kept).expect("the tool's state");
    let mut state: Value = serde_json::from_str(&state).expect("JSON");
    state["conversation"] = json!(conversation);
    std::fs::write(&kept, state.to_string()).expect("the tool's state");
}

#[tokio::test]
async fn a_moved_conversation_comes_back_as_a_chat() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    for other in [None, Some("typed")] {
        let id = answered(&client, chat.request("하나")).await;
        let moved = moves(&client, &id).await["task"].clone();
        chat.answers_there(&moved, "there").await;
        let mut session = moved["sessionId"].clone();
        if let Some(other) = other {
            goes_on_to(&chat, &id, other).await;
            session = json!(other);
        }
        closes(&client, &chat, &moved).await;
        if let Some(other) = other {
            tool_has(&chat.script, other);
        }
        let back = comes_back(&client, carry_on(&id, "synth")).await;
        let task = task_when(&client, &back, |task| task["chat"]["process"] == "on").await;
        assert_eq!(task["mode"], "chat");
        assert_eq!(task.get("wasChat"), None);
        assert_eq!(task["continues"], json!(id));
        let received = chat.received();
        let mut opens = received.iter().filter_map(|line| line.get("open"));
        let last = opens.next_back().expect("open");
        assert_eq!(last["conversation"], json!({"id":session,"used":true}));
        ends_as_shown(&client, &back).await;
    }

    // Nobody knows the file of another conversation of Pi.
    let scripted = support::rpc::RpcChat::launched(PI, json!({}));
    let chat = &scripted.chat;
    let client = chat.daemon.client().await;
    let id = answered(&client, scripted.request("하나")).await;
    let moved = moves(&client, &id).await["task"].clone();
    chat.answers_there(&moved, "there").await;
    let session = moved["sessionId"].as_str().expect("session").to_owned();
    goes_on_to(chat, &id, "019b1c2d-0000-7000-8000-000000000009").await;
    closes(&client, chat, &moved).await;
    let refusal = refused(&client, "agents.start", carry_on(&id, "pi")).await;
    let expected = ("agents.past_unavailable".into(), json!({"reason":"tool"}));
    assert_eq!(refusal, expected);
    assert_eq!(tasks(chat).await, 1);
    goes_on_to(chat, &id, &session).await;
    let back = comes_back(&client, carry_on(&id, "pi")).await;
    task_when(&client, &back, |task| task["chat"]["process"] == "on").await;
    let conversation = chat.conversation_of(&back).await;
    let file = conversation["id"].as_str().expect("record");
    assert!(file.contains(&session), "{file}");
}
