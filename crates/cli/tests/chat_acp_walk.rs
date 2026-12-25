//! The whole way of a conversation with OpenCode and with Antigravity, once each. What was said and
//! answered on it, and the values of variables, are in no log and not in the report for support.

mod support;

use devbox_cli::client::Client;
use devbox_protocol::message::ClientKind;
use devbox_secrets::crypto::Key;
use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use serde_json::{Value, json};
use support::{acp::*, chat::*, settings::*, shown::*, trust::*};

/// Every text of the way has it, and so have the two variables.
const PRIVATE: &str = "PRIVATE";
const TOKEN: (&str, &str) = ("WALK_TOKEN", "PRIVATE-token");
const CONFIG: &str = "OPENCODE_CONFIG_CONTENT";

/// The first line of `text` that holds what is private, or the tool's number of the conversation.
fn told(text: &[u8], conversation: &str) -> Option<String> {
    let lines = text
        .split(|byte| *byte == b'\n')
        .map(String::from_utf8_lossy);
    let mut lines = lines.filter(|line| line.contains(PRIVATE) || line.contains(conversation));
    lines.next().map(Into::into)
}

/// A daemon that logs all it can, with both variables. What the report for support looks at is not
/// asked of this PC.
fn launched(tool: Acp) -> AcpChat {
    let mut acp = AcpChat::new(tool);
    let more = &mut acp.chat.daemon.extra_env;
    more.push(("RUST_LOG".into(), "trace".into()));
    more.push((TOKEN.0.into(), TOKEN.1.into()));
    more.push((CONFIG.into(), r#"{"username":"PRIVATE-name"}"#.into()));
    for program in ["systemctl", "loginctl", "docker"] {
        acp.chat.fake(program, "#!/bin/sh\nexit 1\n");
    }
    // Without the folder of the notes the report leaves the log out.
    std::fs::create_dir_all(acp.chat.daemon.home.path().join("notes")).expect("notes");
    acp.chat.daemon.launch();
    acp
}

/// The variables did reach the tool.
fn has_the_variables(acp: &AcpChat) {
    let [tool] = acp.tools()[..] else {
        panic!("one tool runs")
    };
    let variables = std::fs::read(format!("/proc/{tool}/environ")).expect("variables");
    let token = format!("{}={}", TOKEN.0, TOKEN.1);
    let variables = String::from_utf8_lossy(&variables).into_owned();
    assert!(variables.split('\0').any(|it| it == token));
    if acp.tool == OPENCODE {
        let given = acp.starts()[0]["opencode"][CONFIG].to_string();
        assert!(given.contains("PRIVATE-name"), "{given}");
    }
}

/// Submits `words` in the present generation, under the number `request`.
async fn tell(client: &Client, id: &str, request: &str, words: &str, how: &str) {
    let mut params = submission(id, request, text(words), how);
    params["generation"] = conversation(client, id).await["generation"].clone();
    call(client, "agents.submit", params).await;
}

/// Hands the daemon a key, as the app does: the report leaves the log out while the secrets are
/// locked. Not before the last start of the daemon, which would ask Windows for the key.
async fn unlocked(acp: &AcpChat) {
    let daemon = &acp.chat.daemon;
    let app = Client::connect(&daemon.socket, ClientKind::App, &daemon.instance);
    let app = app.await.expect("app");
    let key = [7; 32];
    let first = json!({"keyId":Key::from_bytes(key).id(),"blob":b"sealed"});
    call(&app, "secrets.bootstrap", first).await;
    call(&app, "secrets.unlock", json!({"key":key})).await;
}

async fn whole_way(tool: Acp) {
    let mut acp = launched(tool);
    let client = acp.chat.daemon.client().await;
    let respond = async |id: &str, answer: Value| {
        let card = card(&client, id).await;
        let mut params = response(id, &card, "allowOnce");
        if !answer.is_null() {
            let field = &card["body"]["ask"]["fields"][0]["name"];
            let field = json!({"name":field,"values":[answer]});
            params["answer"] = json!({"type":"fields","fields":[field]});
        }
        call(&client, "agents.respond", params).await;
    };

    // Start and approval, another instruction with a question.
    let id = start(&client, acp.asking("run: echo PRIVATE-output")).await;
    respond(&id, Value::Null).await;
    state(&client, &id, "idle").await;
    has_the_variables(&acp);
    tell(&client, &id, "ask", "ask", "send").await;
    respond(&id, json!("PRIVATE-typed")).await;
    accepted_as(&acp.chat, "ask").await;
    state(&client, &id, "idle").await;
    let answered = said(&client, &id).await.pop().expect("an answer").1;
    assert!(answered.contains("PRIVATE-typed"), "{answered}");

    // One that joins what runs, and the stop.
    tell(&client, &id, "slow", "slow: 60", "send").await;
    accepted_as(&acp.chat, "slow").await;
    let running = conversation_when(&client, &id, |read| !read["turn"].is_null()).await;
    let turn = running["turn"]["id"].as_str().expect("turn").to_owned();
    let steer = format!("steer:{turn}");
    tell(&client, &id, "steered", "PRIVATE-steered", &steer).await;
    accepted_as(&acp.chat, "steered").await;
    let stop = json!({"id":id,"generation":1,"what":{"type":"turn","turn":turn}});
    call(&client, "agents.interrupt", stop).await;
    state(&client, &id, "idle").await;

    // The daemon starts anew beside the tool. The tool dies, and the conversation is opened again.
    let (hosts, tools) = (acp.chat.hosts(), acp.tools());
    drop(client);
    acp.chat.terminate(PATIENCE).await;
    acp.chat.relaunch();
    let client = acp.chat.daemon.client().await;
    on_in(&client, &id, 1).await;
    assert_eq!((acp.chat.hosts(), acp.tools()), (hosts, tools));
    kill(Pid::from_raw(acp.tools()[0]), Signal::SIGKILL).expect("the tool");
    off(&client, &id).await;
    call(&client, "agents.reopen", reopening(&id, 1)).await;
    on_in(&client, &id, 2).await;
    tell(&client, &id, "next", "PRIVATE-next", "send").await;
    accepted_as(&acp.chat, "next").await;
    state(&client, &id, "idle").await;
    tell(&client, &id, "fails", "fail: PRIVATE-error", "send").await;
    let failed = |items: &[Value]| json!(items).to_string().contains("PRIVATE-error");
    items_when(&client, &id, failed).await;
    conversation_when(&client, &id, |read| read["turn"].is_null()).await;
    let conversations = acp.conversations();
    let [conversation] = &conversations[..] else {
        panic!("one conversation: {conversations:?}")
    };
    let closed = ends(&client, "agents.close", &id, false).await;
    assert_eq!(closed["state"], "closed");
    until("the tool has ended", || acp.tools().is_empty()).await;

    // All of it was there to be told: the user reads it again.
    let shown = said(&client, &id).await;
    let shown = json!(shown).to_string();
    for text in [
        "echo PRIVATE-output",
        "PRIVATE-steered",
        "echo: PRIVATE-next",
    ] {
        assert!(shown.contains(text), "{tool:?} {text}: {shown}");
    }
    unlocked(&acp).await;
    let made = call(&client, "tools.support_bundle", json!({})).await;
    assert_eq!(made["logsOmitted"], Value::Null, "{made}");
    // Its files are kept as they are, not packed.
    let report = std::fs::read(made["path"].as_str().expect("path")).expect("report");
    let log = acp.chat.log();
    for (place, text) in [("report", &report[..]), ("log", log.as_bytes())] {
        let ready = String::from_utf8_lossy(text).contains("daemon ready");
        assert!(ready, "{tool:?}: the {place} has the lines of the daemon");
        assert_eq!(told(text, conversation), None, "{tool:?} {place}");
    }
}

#[tokio::test]
async fn nothing_of_the_whole_way_is_told() {
    for tool in BOTH {
        whole_way(tool).await;
    }
}
