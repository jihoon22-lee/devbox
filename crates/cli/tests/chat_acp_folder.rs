//! The settings files of a folder in conversations with OpenCode and Antigravity: no tool is
//! started and no instruction goes out before the user has answered for them, also when they appear
//! while the tool is open. With a real daemon and `fake-acp.py`.

mod support;

use devbox_cli::client::Client;
use nix::{sys::stat::Mode, unistd::mkfifo};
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
        // The turn is open before the tool has said that it took the instruction.
        let taken = |rows: &[String]| rows[0].ends_with(":accepted");
        acp.chat.rows_when(taken).await;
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

/// What happens between a yes that opens nothing yet and the opening.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Since {
    Nothing,
    /// The work that was shown is over, and the tool has begun other work by itself.
    OwnTurn,
    Restart,
}

/// The tool has refused a model, and nothing is opened before the user has said what becomes of
/// that. The yes was for what ran when it was given.
async fn a_yes_is_asked_for_again(since: Since) {
    let mut acp = AcpChat::new(ANTIGRAVITY);
    let refusal = json!({"code":-32602,"message":"not that one"});
    acp.set_up(json!({"errors":{"session/set_config_option":refusal}}));
    acp.profile("agy --dangerously-skip-permissions");
    // The command ends with what it is written, and the tool goes on with that by itself.
    let gate = acp.chat.folder.join("gate");
    mkfifo(&gate, Mode::S_IRUSR | Mode::S_IWUSR).expect("pipe");
    acp.chat.daemon.launch();
    let mut client = acp.chat.daemon.client().await;
    let mut request = acp.request("bg: cat gate");
    request["profile"] = json!("other");
    let id = start(&client, request).await;
    state(&client, &id, "idle").await;
    put(&acp.chat.folder, acp.tool.file);
    submit(&client, &id, "next", "send").await;
    held_back(&acp, &client, &id, "next").await;
    let model = set("model", json!("gemini-4-carbon"));
    configure(&client, &id, model, json!({})).await;
    let is_refused = |read: &Value| read["pending"][0]["state"] == "refused";
    conversation_when(&client, &id, is_refused).await;

    let resume = resuming(&client, &id).await;
    let question = asked(&client, "agents.queue", resume.clone()).await;
    let resume = with(&resume, &question, "use");
    let resume = confirmed(&client, "agents.queue", resume).await;
    call(&client, "agents.queue", resume).await;
    let work = match since {
        Since::Nothing => "cat gate",
        Since::OwnTurn => {
            // One that its own turn does not wait for.
            std::fs::write(&gate, "run: sleep 301 &").expect("told");
            until("it works again", || acp.chat.processes("301").len() == 1).await;
            // The process can start before the daemon has stored the new turn. Wait for
            // its command first, so the previous turn's idle state cannot satisfy this check.
            items_when(&client, &id, |items| {
                of_kind(items, "command")
                    .iter()
                    .any(|body| body["command"] == "sleep 301 &")
            })
            .await;
            state(&client, &id, "idle").await;
            "sleep 301"
        }
        Since::Restart => {
            drop(client);
            acp.chat.terminate(PATIENCE).await;
            acp.chat.relaunch();
            client = acp.chat.daemon.client().await;
            "cat gate"
        }
    };
    assert_eq!(acp.starts().len(), 1, "{since:?}");
    configure(&client, &id, cancel("model"), json!({})).await;
    let task = task_when(&client, &id, |task| {
        task["attention"]["message"] == QUESTION
    })
    .await;
    assert_eq!(task["state"], "idle", "{since:?}");

    let resume = resuming(&client, &id).await;
    let (code, detail) = refused(&client, "agents.queue", resume.clone()).await;
    assert_eq!(code, "agents.work_running", "{since:?} {detail}");
    assert_eq!(detail["items"], json!([work]), "{since:?}");
    assert_eq!(acp.starts().len(), 1, "{since:?}");
    assert_eq!(acp.told(), ["bg: cat gate"], "{since:?}");
    let resume = confirmed(&client, "agents.queue", resume).await;
    call(&client, "agents.queue", resume).await;
    accepted_as(&acp.chat, "next").await;
    let argument = work.rsplit(' ').next().expect("argument");
    assert_eq!(acp.chat.processes(argument), Vec::<i32>::new(), "{since:?}");
    assert_eq!(acp.told(), ["bg: cat gate", "next"], "{since:?}");
    assert_eq!(acp.starts().len(), 2, "{since:?}");
}

#[tokio::test]
async fn a_yes_that_opened_nothing_is_asked_for_again() {
    a_yes_is_asked_for_again(Since::Nothing).await;
}

#[tokio::test]
async fn a_yes_does_not_count_for_what_the_tool_began_since() {
    a_yes_is_asked_for_again(Since::OwnTurn).await;
}

#[tokio::test]
async fn a_yes_does_not_outlive_the_daemon() {
    a_yes_is_asked_for_again(Since::Restart).await;
}

/// The daemon ends when it has stored that the instruction goes out, before it could store that it
/// was held back.
#[tokio::test]
async fn a_daemon_that_ends_before_the_hold_is_stored_sends_nothing_past_a_new_file() {
    for tool in BOTH {
        let mut acp = AcpChat::launched(tool, json!({}));
        let client = acp.chat.daemon.client().await;
        let id = start(&client, acp.request("hi")).await;
        state(&client, &id, "idle").await;
        drop(client);
        acp.chat.terminate(PATIENCE).await;
        let fault = ("DEVBOX_TEST_FAULT".into(), "send.stored".into());
        acp.chat.daemon.extra_env.push(fault);
        acp.chat.daemon.launch();
        let client = acp.chat.daemon.client().await;
        on_in(&client, &id, 1).await;
        put(&acp.chat.folder, tool.file);
        // Its answer may be lost with the daemon.
        let params = submission(&id, "next", text("next"), "send");
        let _ = client.raw_call("agents.submit", params, None).await;
        drop(client);
        acp.chat.dies().await;
        let rows = acp.chat.rows().await;
        assert_eq!(rows.last().map(String::as_str), Some("next:sending"));
        acp.chat.relaunch();
        let client = acp.chat.daemon.client().await;
        let stopped = |read: &Value| !read["queue"]["paused"].is_null();
        let read = conversation_when(&client, &id, stopped).await;
        assert_eq!(read["queue"]["items"][0]["id"], "next", "{tool:?} {read}");
        assert_eq!(read["queue"]["items"][0]["state"], "queued", "{tool:?}");
        let resume = resuming(&client, &id).await;
        let question = asked(&client, "agents.queue", resume.clone()).await;
        assert_eq!(question["files"], json!([tool.file]));
        assert_eq!(acp.told(), ["hi"], "{tool:?}");
        call(&client, "agents.queue", with(&resume, &question, "use")).await;
        accepted_as(&acp.chat, "next").await;
        assert_eq!(acp.told(), ["hi", "next"], "{tool:?}");
    }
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

#[tokio::test]
async fn redirected_settings_are_in_the_question_and_the_next_look() {
    for present in [true, false] {
        let mut acp = AcpChat::new(OPENCODE);
        acp.profile("OPENCODE_CONFIG=local.json opencode");
        acp.chat.daemon.launch();
        let client = acp.chat.daemon.client().await;
        let mut request = acp.request("hi");
        request["profile"] = json!("other");
        if present {
            put(&acp.chat.folder, "local.json");
            let question = asked(&client, "agents.start", request).await;
            assert_eq!(question["files"], json!(["local.json"]));
            assert_eq!(question["without"], false);
            assert!(acp.starts().is_empty());
        } else {
            let id = start(&client, request).await;
            state(&client, &id, "idle").await;
            put(&acp.chat.folder, "local.json");
            submit(&client, &id, "next", "send").await;
            held_back(&acp, &client, &id, "next").await;
        }
    }
}
