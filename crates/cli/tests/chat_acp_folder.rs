//! The settings files of a folder in conversations with OpenCode and Antigravity: nothing in them
//! runs before the user has answered for them, also when they appear while the tool is open. With a
//! real daemon and `fake-acp.py`.

mod support;

use devbox_cli::client::Client;
use serde_json::{Value, json};
use support::{acp::*, chat::*, settings::*, shown::*, trust::*};

const QUESTION: &str = "폴더의 도구 설정을 확인해야 이어 갑니다";

/// [계속] in the present generation, with the user's answers.
async fn resuming(client: &Client, id: &str) -> Value {
    let generation = conversation(client, id).await["generation"].clone();
    json!({"id":id,"generation":generation,"change":{"type":"resume"}})
}

/// A conversation that has answered `prompt`, in a folder that got a settings file since.
async fn open_beside_a_file(acp: &AcpChat, client: &Client, prompt: &str) -> String {
    let id = start(client, acp.request(prompt)).await;
    state(client, &id, "idle").await;
    put(&acp.chat.folder, acp.tool.file);
    id
}

/// `words` was held back: it is the first of what waits, and the queue asks about the folder.
async fn held_back(acp: &AcpChat, client: &Client, id: &str, words: &str) {
    let read = conversation(client, id).await;
    assert_eq!(read["queue"]["paused"], "trust", "{read}");
    assert_eq!(read["queue"]["items"][0]["id"], words, "{read}");
    assert_eq!(read["queue"]["items"][0]["state"], "queued", "{read}");
    assert!(!acp.told().contains(&words.to_owned()), "{:?}", acp.told());
}

#[tokio::test]
async fn nothing_starts_before_the_folder_is_answered_for() {
    for tool in BOTH {
        let acp = AcpChat::launched(tool, json!({}));
        put(&acp.chat.folder, tool.file);
        let client = acp.chat.daemon.client().await;
        let request = acp.request("hi");
        let question = asked(&client, "agents.start", request.clone()).await;
        assert_eq!(question["files"], json!([tool.file]));
        assert_eq!(question["without"], tool == OPENCODE);
        assert_eq!(acp.received(), Vec::<Value>::new(), "{tool:?}");
        assert_eq!(acp.chat.hosts(), Vec::<i32>::new(), "{tool:?}");
        let id = start(&client, with(&request, &question, "use")).await;
        state(&client, &id, "idle").await;
        assert_eq!(said(&client, &id).await, exchange("hi", "echo: hi"));
        // The file it was answered for changes nothing later.
        submit(&client, &id, "more", "send").await;
        accepted_as(&acp.chat, "more").await;
        assert_eq!(acp.starts().len(), 1, "{tool:?}");
    }
}

#[tokio::test]
async fn a_file_that_appears_is_asked_about_before_the_next_instruction() {
    for tool in BOTH {
        let acp = AcpChat::launched(tool, json!({}));
        let client = acp.chat.daemon.client().await;
        let id = open_beside_a_file(&acp, &client, "hi").await;
        let row = submit(&client, &id, "next", "send").await;
        assert_eq!(row["state"], "queued", "{tool:?}");
        held_back(&acp, &client, &id, "next").await;
        let task = state(&client, &id, "idle").await;
        assert_eq!(task["attention"]["message"], QUESTION, "{tool:?}");

        let resume = resuming(&client, &id).await;
        let question = asked(&client, "agents.queue", resume.clone()).await;
        assert_eq!(question["files"], json!([tool.file]));
        held_back(&acp, &client, &id, "next").await;
        assert_eq!(acp.starts().len(), 1, "{tool:?}");

        call(&client, "agents.queue", with(&resume, &question, "use")).await;
        accepted_as(&acp.chat, "next").await;
        let task = state(&client, &id, "idle").await;
        assert_ne!(task["attention"]["message"], QUESTION, "{tool:?}");
        let read = conversation(&client, &id).await;
        assert_eq!(
            (&read["generation"], &read["folderSettings"]),
            (&json!(2), &json!("use"))
        );
        assert_eq!(read["queue"]["paused"], Value::Null);
        submit_now(&client, &id, "last", "send").await;
        accepted_as(&acp.chat, "last").await;
        assert_eq!(acp.told(), ["hi", "next", "last"], "{tool:?}");
        assert_eq!(acp.conversations().len(), 1, "{tool:?}");
        assert_eq!(acp.starts().len(), 2, "{tool:?}");
    }
}

/// The way of a tool that can leave the files out, which does not look at them again.
#[tokio::test]
async fn an_answer_can_leave_the_new_file_out() {
    let acp = AcpChat::launched(OPENCODE, json!({}));
    let client = acp.chat.daemon.client().await;
    let id = open_beside_a_file(&acp, &client, "hi").await;
    submit(&client, &id, "next", "send").await;
    let resume = resuming(&client, &id).await;
    let question = asked(&client, "agents.queue", resume.clone()).await;
    let without = with(&resume, &question, "without");
    call(&client, "agents.queue", without).await;
    accepted_as(&acp.chat, "next").await;
    let variables = acp.starts()[1]["opencode"].clone();
    let disabled = variables["OPENCODE_CONFIG_PROJECT_DISABLE"].is_string();
    assert!(disabled, "{variables}");
    put(&acp.chat.folder, ".opencode/plugins/more.js");
    state(&client, &id, "idle").await;
    submit_now(&client, &id, "last", "send").await;
    accepted_as(&acp.chat, "last").await;
    assert_eq!(acp.told(), ["hi", "next", "last"]);
    assert_eq!(acp.starts().len(), 2);
}

#[tokio::test]
async fn opencode_that_was_told_to_ask_reads_no_new_file() {
    let acp = AcpChat::launched(OPENCODE, json!({}));
    let client = acp.chat.daemon.client().await;
    let id = start(&client, acp.asking("hi")).await;
    state(&client, &id, "idle").await;
    put(&acp.chat.folder, "opencode.json");
    submit(&client, &id, "next", "send").await;
    accepted_as(&acp.chat, "next").await;
    assert_eq!(acp.told(), ["hi", "next"]);
    assert_eq!(acp.starts().len(), 1);
}

#[tokio::test]
async fn a_file_that_is_gone_again_needs_no_answer() {
    let acp = AcpChat::launched(ANTIGRAVITY, json!({}));
    let client = acp.chat.daemon.client().await;
    let id = open_beside_a_file(&acp, &client, "hi").await;
    submit(&client, &id, "next", "send").await;
    held_back(&acp, &client, &id, "next").await;
    std::fs::remove_file(acp.chat.folder.join(acp.tool.file)).expect("the file");
    let resume = resuming(&client, &id).await;
    call(&client, "agents.queue", resume).await;
    accepted_as(&acp.chat, "next").await;
    assert_eq!(acp.told(), ["hi", "next"]);
    assert_eq!(acp.starts().len(), 1);
}

#[tokio::test]
async fn what_steers_a_turn_is_held_back_too() {
    for tool in BOTH {
        let acp = AcpChat::launched(tool, json!({}));
        let client = acp.chat.daemon.client().await;
        let id = start(&client, acp.request("slow: 4")).await;
        turn_open(&acp.chat).await;
        put(&acp.chat.folder, tool.file);
        let read = conversation(&client, &id).await;
        let turn = read["turn"]["id"].as_str().expect("turn");
        let row = submit(&client, &id, "steered", &format!("steer:{turn}")).await;
        assert_eq!(row["state"], "queued", "{tool:?}");
        held_back(&acp, &client, &id, "steered").await;
        // Answered while the turn runs: it is opened again after that.
        let resume = resuming(&client, &id).await;
        let question = asked(&client, "agents.queue", resume.clone()).await;
        call(&client, "agents.queue", with(&resume, &question, "use")).await;
        assert_eq!(acp.starts().len(), 1, "{tool:?}");
        accepted_as(&acp.chat, "steered").await;
        state(&client, &id, "idle").await;
        let said = said(&client, &id).await;
        assert!(said[1].1.contains("tick39"), "{said:?}");
        assert_eq!(said[2..], exchange("steered", "echo: steered"));
        assert_eq!(acp.told(), ["slow: 4", "steered"], "{tool:?}");
        assert_eq!(acp.starts().len(), 2, "{tool:?}");
    }
}

/// The reservations go on in their order, behind the one that was held back.
#[tokio::test]
async fn a_reservation_is_held_back_as_the_first() {
    let acp = AcpChat::launched(ANTIGRAVITY, json!({}));
    let client = acp.chat.daemon.client().await;
    let id = start(&client, acp.request("slow: 1")).await;
    turn_open(&acp.chat).await;
    put(&acp.chat.folder, acp.tool.file);
    for words in ["A", "B"] {
        submit(&client, &id, words, "queue").await;
    }
    let asks = |task: &Value| task["attention"]["message"] == QUESTION;
    let task = task_when(&client, &id, asks).await;
    assert_eq!(task["state"], "idle");
    held_back(&acp, &client, &id, "A").await;
    let resume = resuming(&client, &id).await;
    let question = asked(&client, "agents.queue", resume.clone()).await;
    call(&client, "agents.queue", with(&resume, &question, "use")).await;
    accepted_as(&acp.chat, "B").await;
    assert_eq!(acp.told(), ["slow: 1", "A", "B"]);
}

#[tokio::test]
async fn a_compaction_is_refused_with_the_question() {
    for tool in BOTH {
        let acp = AcpChat::launched(tool, json!({}));
        let client = acp.chat.daemon.client().await;
        let id = open_beside_a_file(&acp, &client, "hi").await;
        let compact = json!({"id":id,"generation":1});
        let question = asked(&client, "agents.compact", compact.clone()).await;
        assert_eq!(question["files"], json!([tool.file]));
        assert_eq!(acp.told(), ["hi"], "{tool:?}");
        std::fs::remove_file(acp.chat.folder.join(tool.file)).expect("the file");
        call(&client, "agents.compact", compact).await;
        until("the compaction is asked for", || acp.told().len() == 2).await;
        assert_eq!(acp.told()[1], "/compact", "{tool:?}");
    }
}

#[tokio::test]
async fn work_the_reopening_would_end_is_named_first() {
    let acp = AcpChat::launched(ANTIGRAVITY, json!({}));
    let client = acp.chat.daemon.client().await;
    let id = start(&client, acp.request("bg: sleep 300")).await;
    let shown = card(&client, &id).await;
    let allow = response(&id, &shown, "allowOnce");
    call(&client, "agents.respond", allow).await;
    state(&client, &id, "idle").await;
    put(&acp.chat.folder, acp.tool.file);
    submit(&client, &id, "next", "send").await;
    held_back(&acp, &client, &id, "next").await;
    let resume = resuming(&client, &id).await;
    let question = asked(&client, "agents.queue", resume.clone()).await;
    let resume = with(&resume, &question, "use");
    let resume = confirmed(&client, "agents.queue", resume).await;
    assert_eq!(acp.chat.processes("300").len(), 1);
    held_back(&acp, &client, &id, "next").await;
    call(&client, "agents.queue", resume).await;
    accepted_as(&acp.chat, "next").await;
    assert_eq!(acp.chat.processes("300"), Vec::<i32>::new());
    assert_eq!(acp.told(), ["bg: sleep 300", "next"]);
}

/// The restart has stopped the queue already, so [계속] is what asks.
#[tokio::test]
async fn an_opening_that_ended_without_the_daemon_sends_nothing_past_a_new_file() {
    for tool in BOTH {
        let mut acp = AcpChat::launched(tool, json!({"delays":{"session/new":1.5}}));
        let client = acp.chat.daemon.client().await;
        let id = start(&client, acp.request("hi")).await;
        until("it is being opened", || acp.got("session/new").len() == 1).await;
        drop(client);
        acp.chat.terminate(PATIENCE).await;
        put(&acp.chat.folder, tool.file);
        until("it has opened", || acp.conversations().len() == 1).await;
        acp.chat.relaunch();
        let client = acp.chat.daemon.client().await;
        let stopped = |read: &Value| !read["queue"]["paused"].is_null();
        let read = conversation_when(&client, &id, stopped).await;
        assert_eq!(read["queue"]["paused"], "restarted", "{tool:?} {read}");
        assert_eq!(read["queue"]["items"].as_array().map(Vec::len), Some(1));
        assert_eq!(acp.told(), Vec::<String>::new(), "{tool:?}");
        let resume = resuming(&client, &id).await;
        let question = asked(&client, "agents.queue", resume.clone()).await;
        assert_eq!(acp.told(), Vec::<String>::new(), "{tool:?}");
        call(&client, "agents.queue", with(&resume, &question, "use")).await;
        until("it is sent", || acp.told().len() == 1).await;
        state(&client, &id, "idle").await;
        assert_eq!(acp.told(), ["hi"], "{tool:?}");
    }
}

/// The stop is stored, and a daemon that starts later sends nothing by itself.
#[tokio::test]
async fn a_restart_does_not_send_what_was_held_back() {
    let mut acp = AcpChat::launched(ANTIGRAVITY, json!({}));
    let client = acp.chat.daemon.client().await;
    let id = open_beside_a_file(&acp, &client, "hi").await;
    submit(&client, &id, "next", "send").await;
    held_back(&acp, &client, &id, "next").await;
    drop(client);
    acp.chat.terminate(PATIENCE).await;
    acp.chat.relaunch();
    let client = acp.chat.daemon.client().await;
    held_back(&acp, &client, &id, "next").await;
    let resume = resuming(&client, &id).await;
    let question = asked(&client, "agents.queue", resume.clone()).await;
    call(&client, "agents.queue", with(&resume, &question, "use")).await;
    accepted_as(&acp.chat, "next").await;
    assert_eq!(acp.told(), ["hi", "next"]);
}
