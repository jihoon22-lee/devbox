//! One real daemon, its hosts and agent-tools, with a scripted conversation.
#[path = "delegation_tools/callers.rs"]
mod callers;
#[path = "delegation_tools/omp.rs"]
mod omp;
#[path = "delegation_tools/stopping.rs"]
mod stopping;
mod support;

use devbox_cli::client::{Client, Subscription};
use serde_json::{Value, json};
use std::{fs, path::PathBuf, time::Duration};
use support::chat::*;
use support::settings::on_in;
use tokio::time::{sleep, timeout};

fn configured() -> Chat {
    let chat = Chat::new();
    chat.write_script(json!([{"on":"words","items":true,"child":true,"sync":true}]));
    chat
}

fn parent_request(chat: &Chat, prompt: &str) -> Value {
    let mut request = chat.request(prompt);
    request["settings"] = json!({"permission":"wide"});
    // The synthetic profile runs through python3, so its child step is All even in narrow mode.
    request["delegation"] = json!([{
        "name":"worker","profile":"synth","settings":{"permission":"narrow"},
        "place":{"kind":"folder","path":chat.folder},"shared":true,"confirm":true,"step":"all"
    }]);
    request
}

async fn children(app: &Client, parent: &str) -> Value {
    call(app, "agents.children", json!({"id":parent})).await
}

async fn open(chat: &mut Chat, words: &str) -> (Client, String) {
    chat.daemon.launch();
    let app = chat.daemon.client().await;
    let id = start(&app, parent_request(chat, words)).await;
    (app, id)
}

async fn link(app: &Client, id: &str, wanted: &str) {
    timeout(PATIENCE, async {
        while children(app, id).await["link"] != wanted {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect(wanted);
    assert_eq!(
        call(app, "agents.delegation", json!({"id":id})).await["link"],
        wanted
    );
}

async fn send(app: &Client, id: &str, words: &str) {
    let args = submission(
        id,
        &uuid::Uuid::new_v4().simple().to_string(),
        text(words),
        "send",
    );
    call(app, "agents.submit", args).await;
}

async fn answer(app: &Client, id: &str) -> String {
    state(app, id, "idle").await;
    let rows = items(app, id).await;
    of_kind(&rows, "answer").last().expect("answer")["text"]
        .as_str()
        .expect("answer text")
        .into()
}

async fn word(app: &Client, id: &str, words: &str) -> String {
    send(app, id, words).await;
    answer(app, id).await
}

fn begin(words: &str) -> String {
    format!(
        "call: start_child {}",
        json!({"target":"t1","instruction":words})
    )
}

async fn child(app: &Client, id: &str, n: usize) -> String {
    children(app, id).await["children"][n - 1]["task"]
        .as_str()
        .expect("child")
        .into()
}

async fn calls(chat: &Chat, wanted: &str, n: usize) {
    timeout(PATIENCE, async {
        loop {
            let states = chat.query("SELECT state FROM agents_calls").await;
            if states == vec![wanted; n] {
                break;
            }
            sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .expect(wanted);
}

#[tokio::test]
async fn the_whole_way() {
    let mut chat = configured();
    let (app, id) = open(&mut chat, "call: list_targets {}").await;
    let list = answer(&app, &id).await;
    link(&app, &id, "on").await;
    let list: Value =
        serde_json::from_str(list.strip_prefix("결과: ").expect("result line")).expect("targets");
    assert_eq!(list["targets"][0]["target"], "t1");
    assert_eq!(list["targets"][0]["available"], true);
    let reply = word(&app, &id, &begin("tools")).await;
    assert!(reply.contains("Started child-1"), "{reply}");
    let worker = child(&app, &id, 1).await;
    assert_eq!(answer(&app, &worker).await, "결과: 없음");
    let rows = items(&app, &worker).await;
    assert!(
        rows.iter()
            .any(|r| r["body"]["kind"] == "user" && r["byParent"] == true)
    );
    let status = word(&app, &id, r#"call: child_status {"child":"child-1"}"#).await;
    assert!(
        status.contains("child-1 (worker, Synthetic): finished"),
        "{status}"
    );
    if status.contains("secret storage is locked") {
        assert!(!status.contains("결과: 없음"));
    } else {
        assert!(
            status.contains("<child_answer_") && status.contains("\n결과: 없음\n</child_answer_")
        );
    }
    assert_eq!(
        word(
            &app,
            &id,
            r#"call: send_child {"child":"child-1","instruction":"slow: 90"}"#
        )
        .await,
        "결과: Sent."
    );
    state(&app, &worker, "running").await;
    assert_eq!(
        word(&app, &id, r#"call: stop_child {"child":"child-1"}"#).await,
        "결과: Stopping."
    );
    state(&app, &worker, "idle").await;
    calls(&chat, "told", 5).await;
}

struct Gate(PathBuf);
impl Gate {
    fn new(chat: &mut Chat, point: &str) -> Self {
        let dir = chat.daemon.home.path();
        if !chat
            .daemon
            .extra_env
            .iter()
            .any(|(k, _)| k == "DEVBOX_TEST_AGENTS_GATE")
        {
            chat.daemon
                .extra_env
                .push(("DEVBOX_TEST_AGENTS_GATE".into(), dir.display().to_string()));
        }
        let path = dir.join(format!("{point}.stop"));
        fs::write(&path, "").expect("set gate");
        Self(path)
    }
    async fn reached(&self) {
        until("gate", || self.0.with_extension("reached").exists()).await;
    }
    fn release(self) {
        fs::remove_file(self.0).expect("release gate");
    }
}

fn starts(n: usize) -> String {
    let one = json!(["start_child",{"target":"t1","instruction":"slow: 120"}]);
    format!("calls: {}", json!(vec![one; n]))
}

async fn budget(chat: &Chat, app: &Client, id: &str, n: usize) {
    assert_eq!(children(app, id).await["used"], n);
    assert_eq!(chat.query("SELECT id FROM agents_tasks").await.len(), n + 1);
    assert_eq!(
        chat.query("SELECT state FROM agents_children WHERE state='bound'")
            .await
            .len(),
        n
    );
}

#[tokio::test]
async fn four_calls_and_a_cut_connection() {
    use devbox_harness::{
        client::{HostClient, HostTarget},
        wire::Entry,
    };
    let mut chat = configured();
    chat.write_script(json!([{"on":"words","child":true,"sync":true,"replies":true}]));
    let seat = Gate::new(&mut chat, "seat.bound");
    let ack = Gate::new(&mut chat, "calls.stored");
    let (app, id) = open(&mut chat, &starts(4)).await;
    ack.reached().await;
    seat.reached().await;
    let target = HostTarget {
        task: id.clone(),
        generation: 1,
        socket: chat.daemon.paths.agent_socket(&id, 1),
    };
    let (mut cut, _) = HostClient::connect(&target, 0)
        .await
        .expect("take the connection");
    timeout(PATIENCE, async {
        let mut seen = 0;
        while seen < 4 {
            if matches!(cut.next().await.expect("replay").entry, Entry::Asked { .. }) {
                seen += 1;
            }
        }
    })
    .await
    .expect("unacknowledged calls");
    drop(cut);
    ack.release();
    calls(&chat, "asked", 4).await;
    seat.release();
    let results = answer(&app, &id).await;
    assert_eq!(results.lines().count(), 4, "{results}");
    for name in ["child-1", "child-2"] {
        assert_eq!(
            results.matches(&format!("Started {name}")).count(),
            1,
            "{results}"
        );
    }
    assert_eq!(
        results.matches("2 children are running").count(),
        2,
        "{results}"
    );
    calls(&chat, "told", 4).await;
    check_replies(&chat, 2, "2 children are running");
    budget(&chat, &app, &id, 2).await;
    assert_eq!(
        chat.query("SELECT state FROM agents_children").await.len(),
        2
    );
}

#[tokio::test]
async fn a_daemon_killed_with_four_calls() {
    for (point, n) in [("seat.held", 0), ("seat.bound", 1)] {
        let mut chat = configured();
        chat.write_script(json!([{"on":"words","child":true,"sync":true,"replies":true}]));
        let seat = Gate::new(&mut chat, point);
        chat.daemon
            .extra_env
            .push(("DEVBOX_TEST_FAULT".into(), point.into()));
        let (app, id) = open(&mut chat, &starts(4)).await;
        seat.reached().await;
        calls(&chat, "asked", 4).await;
        assert_eq!(
            chat.query("SELECT state FROM agents_children").await,
            [if n == 0 { "held" } else { "bound" }]
        );
        drop(app);
        seat.release();
        chat.dies().await;
        chat.relaunch();
        let app = chat.daemon.client().await;
        let results = answer(&app, &id).await;
        assert_eq!(results.lines().count(), 4, "{results}");
        assert_eq!(results.matches("Started child-1").count(), n, "{results}");
        assert_eq!(
            results.matches("Devbox was restarted").count(),
            4 - n,
            "{results}"
        );
        calls(&chat, "told", 4).await;
        check_replies(&chat, n, "Devbox was restarted");
        budget(&chat, &app, &id, n).await;
    }
}

fn kill(pids: Vec<i32>) {
    assert_eq!(pids.len(), 1);
    nix::sys::signal::kill(
        nix::unistd::Pid::from_raw(pids[0]),
        nix::sys::signal::Signal::SIGKILL,
    )
    .expect("owned fixture");
}

async fn changed(events: &mut Subscription, id: &str) {
    let event = timeout(PATIENCE, events.next_event())
        .await
        .expect("changed")
        .expect("event");
    let task: Value = serde_json::from_str(&event.payload).expect("change payload");
    assert_eq!(task["id"], id);
}

#[tokio::test]
async fn a_server_that_dies_is_followed_by_another() {
    for again in [true, false] {
        let mut chat = configured();
        if !again {
            chat.daemon
                .extra_env
                .push(("DEVBOX_TEST_NO_AGAIN".into(), "1".into()));
        }
        let (app, id) = open(&mut chat, &begin("done")).await;
        let first = answer(&app, &id).await;
        assert!(first.contains("Started child-1"), "{first}");
        let worker = child(&app, &id, 1).await;
        state(&app, &worker, "idle").await;
        calls(&chat, "told", 1).await;
        let mut events = app
            .subscribe("agents.changed")
            .await
            .expect("server changes");
        kill(chat.processes("agent-tools"));
        changed(&mut events, &id).await;
        link(&app, &id, if again { "on" } else { "missing" }).await;
        if again {
            let list = word(&app, &id, "call: list_targets {}").await;
            assert!(list.contains("\"startsLeft\":2"), "{list}");
            calls(&chat, "told", 2).await;
            assert_eq!(
                chat.query("SELECT call FROM agents_calls ORDER BY call")
                    .await,
                ["1", "2"]
            );
        } else {
            state(&app, &id, "idle").await;
            call(&app, "agents.reopen", json!({"id":id,"generation":1})).await;
            on_in(&app, &id, 2).await;
            link(&app, &id, "on").await;
        }
        budget(&chat, &app, &id, 1).await;
    }
}

fn socket(chat: &Chat, id: &str) -> PathBuf {
    chat.daemon.paths.agent_ask_socket(id, 1)
}

fn server(chat: &Chat, id: &str) -> String {
    format!(
        "{} agent-tools {}",
        devbox_core::sh_quote(env!("CARGO_BIN_EXE_devbox")),
        devbox_core::sh_quote(socket(chat, id).to_str().expect("socket path"))
    )
}

#[tokio::test]
async fn a_screen_hears_of_the_connection() {
    let mut chat = configured();
    let gate = chat.folder.join("listen");
    chat.write_script(json!([{"on":"words","late":gate}]));
    chat.daemon
        .extra_env
        .push(("DEVBOX_TEST_CONNECT_MS".into(), "500".into()));
    let (app, id) = open(&mut chat, "ready").await;
    state(&app, &id, "idle").await;
    let mut events = app
        .subscribe("agents.changed")
        .await
        .expect("connection changes");
    assert_eq!(children(&app, &id).await["link"], "waiting");
    changed(&mut events, &id).await;
    assert_eq!(children(&app, &id).await["link"], "missing");
    no_more_changes(&mut events, &chat, &app, &id).await;
    let mut events = app.subscribe("agents.changed").await.expect("come");
    fs::write(gate, "").expect("launch server");
    changed(&mut events, &id).await;
    assert_eq!(children(&app, &id).await["link"], "on");
    no_more_changes(&mut events, &chat, &app, &id).await;
    let other = chat.start(&app, "ready").await;
    state(&app, &other, "idle").await;
    let mut events = app
        .subscribe("agents.changed")
        .await
        .expect("refusal changes");
    word(
        &app,
        &other,
        &format!("shell: exec {} </dev/null", server(&chat, &id)),
    )
    .await;
    timeout(PATIENCE, async {
        loop {
            let event = events.next_event().await.expect("changed");
            let task: Value = serde_json::from_str(&event.payload).expect("change payload");
            if task["id"] == id {
                break;
            }
        }
    })
    .await
    .expect("refusal announced");
    no_more_changes(&mut events, &chat, &app, &id).await;
    assert_eq!(notices(&items(&app, &id).await, "askerRefused").len(), 1);
    assert_eq!(children(&app, &id).await["link"], "on");
}

#[tokio::test]
async fn nothing_is_left_of_a_killed_host() {
    for down in [false, true] {
        let mut chat = configured();
        let (mut app, id) = open(&mut chat, "ready").await;
        state(&app, &id, "idle").await;
        link(&app, &id, "on").await;
        let ask = socket(&chat, &id);
        let script = ask.with_extension("js");
        let other = ask.with_file_name("unrelated-1.js");
        fs::write(&script, "").expect("script");
        fs::write(&other, "").expect("unrelated file");
        let host = chat.hosts();
        let live = if down {
            let live = start(&app, parent_request(&chat, "ready")).await;
            link(&app, &live, "on").await;
            drop(app);
            chat.terminate(PATIENCE).await;
            Some(live)
        } else {
            None
        };
        kill(host);
        if let Some(live) = live {
            chat.relaunch();
            app = chat.daemon.client().await;
            link(&app, &live, "on").await;
            assert!(socket(&chat, &live).exists());
        }
        until("generation files gone", || {
            !ask.exists() && !script.exists()
        })
        .await;
        assert!(other.exists());
    }
}

#[tokio::test]
async fn a_users_server_called_devbox_is_not_ours() {
    let mut chat = configured();
    let (app, id) = open(&mut chat, "foreign: start_child").await;
    state(&app, &id, "idle").await;
    let parent_tool = chat.tools();
    assert!(
        word(&app, &id, &begin("tools"))
            .await
            .contains("Started child-1")
    );
    state(&app, &child(&app, &id, 1).await, "idle").await;
    let rows = items(&app, &id).await;
    let tools = rows
        .iter()
        .filter(|r| r["body"]["kind"] == "tool")
        .collect::<Vec<_>>();
    assert_eq!(tools.len(), 2);
    assert_eq!(tools[0]["body"]["server"], "devbox");
    assert!(tools[0].get("own").is_none());
    assert_eq!(tools[1]["body"]["name"], "start_child");
    assert_eq!(tools[1]["own"], true);
    kill(parent_tool);
    task_when(&app, &id, |t| t["chat"]["process"] == "off").await;
    call(&app, "agents.reopen", json!({"id":id,"generation":1})).await;
    on_in(&app, &id, 2).await;
    link(&app, &id, "on").await;
    assert!(!socket(&chat, &id).exists());
    let received = chat.received();
    let new = received
        .iter()
        .find(|r| r["open"]["generation"] == 2)
        .expect("second opening");
    let server = &new["open"]["delegate"]["server"];
    assert!(server.is_string());
    assert_ne!(tools[1]["body"]["server"], *server);
    let after = items(&app, &id).await;
    assert!(after.iter().any(|item| item == tools[1]));
}

#[tokio::test]
async fn delegation_logs_do_not_name_the_socket_or_the_work() {
    let mut chat = configured();
    let (app, id) = open(&mut chat, &begin("private-fixture-instruction")).await;
    assert!(answer(&app, &id).await.contains("Started child-1"));
    let worker = child(&app, &id, 1).await;
    state(&app, &worker, "idle").await;
    drop(app);
    chat.terminate(PATIENCE).await;
    let log = chat.log();
    assert!(log.contains("daemon ready"));
    for path in [&chat.daemon.socket, &socket(&chat, &id), &chat.folder] {
        assert!(
            !log.contains(path.to_str().expect("fixture path")),
            "path in log"
        );
    }
    assert!(!log.contains("private-fixture-instruction"));
    assert!(!log.contains("Started child-1"));
}

fn check_replies(chat: &Chat, started: usize, refusal: &str) {
    let mut replies = chat
        .received()
        .into_iter()
        .filter(|v| v["reply"].is_number())
        .collect::<Vec<_>>();
    replies.sort_by_key(|v| v["reply"].as_u64());
    assert_eq!(replies.len(), 4, "{replies:?}");
    for (i, reply) in replies.iter().enumerate() {
        assert_eq!(reply["reply"], i + 3);
        let wanted = if i < started {
            format!("Started child-{} ", i + 1)
        } else {
            refusal.into()
        };
        assert!(
            reply["text"].as_str().expect("reply").contains(&wanted),
            "{reply}"
        );
    }
}

// After the transition's first event, count until an independent task
// fences the subscription. No quiet interval can prove absence.
async fn no_more_changes(events: &mut Subscription, chat: &Chat, app: &Client, id: &str) {
    let marker = chat.start(app, "marker").await;
    timeout(PATIENCE, async {
        let mut count = 1;
        loop {
            let event = events.next_event().await.expect("event");
            let task: Value = serde_json::from_str(&event.payload).expect("task");
            if task["id"] == id {
                count += 1;
            }
            if task["id"] == marker {
                break;
            }
        }
        assert_eq!(count, 1);
    })
    .await
    .expect("marker");
    state(app, &marker, "idle").await;
}
