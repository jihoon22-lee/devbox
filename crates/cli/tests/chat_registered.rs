//! Conversations with a tool the user registered, with a real daemon, real hosts and
//! `fake-acp.py` in its plainest form, which refuses whatever it did not say it has.

mod support;

use devbox_cli::client::Client;
use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use serde_json::{Value, json};
use support::{acp::*, chat::*, hosts::gone, settings::*, shown::*, trust::*};

const NOTE: &str = "Devbox는 이 도구가 폴더의 어떤 설정을 쓰는지 모릅니다. 믿는 폴더에서만 쓰세요.";

/// What the profile has after the program, letter by letter.
fn own_texts(starts: &[Value]) -> Vec<Value> {
    let texts = |start: &Value| json!(start["arguments"].as_array().expect("arguments")[4..]);
    starts.iter().map(texts).collect()
}

fn methods(acp: &AcpChat) -> Vec<String> {
    let received = acp.received();
    let methods = received
        .iter()
        .map(|entry| entry["line"]["method"].as_str());
    methods.flatten().map(str::to_owned).collect()
}

async fn opened(acp: &AcpChat, client: &Client, prompt: &str) -> String {
    start_with(client, &acp.request(prompt), "use").await
}

#[tokio::test]
async fn nothing_starts_before_the_folder_is_answered_for() {
    let acp = AcpChat::launched(REGISTERED, json!({}));
    let client = acp.chat.daemon.client().await;
    let request = acp.request("hi");
    let question = asked(&client, "agents.start", request.clone()).await;
    assert_eq!(question["folder"], json!(acp.chat.folder));
    assert_eq!(question["files"], json!([]));
    assert_eq!(question["without"], false);
    assert_eq!(question["note"], NOTE);
    assert_eq!(question["acp"], json!(["goose", "acp", "$HOME", "a  *"]));
    assert!(!acp.chat.log().contains("a  *"));
    let (code, _) = refused(
        &client,
        "agents.start",
        with(&request, &question, "without"),
    )
    .await;
    assert_eq!(code, "agents.invalid_input");
    assert_eq!(acp.received(), Vec::<Value>::new());
    assert_eq!(acp.chat.hosts(), Vec::<i32>::new());

    let id = start(&client, with(&request, &question, "use")).await;
    state(&client, &id, "idle").await;
    assert_eq!(said(&client, &id).await, exchange("hi", "echo: hi"));
    // No shell read them, and nothing was added.
    let texts = json!(["acp", "$HOME", "a  *"]);
    assert_eq!(own_texts(&acp.starts()), std::slice::from_ref(&texts));
    assert_eq!(acp.starts()[0]["cwd"], json!(acp.chat.folder));
    assert_eq!(conversation(&client, &id).await["tool"], "registered:goose");

    // Asked once: the next one in this folder starts.
    let next = start(&client, acp.request("next")).await;
    state(&client, &next, "idle").await;
    assert_eq!(own_texts(&acp.starts()), [texts.clone(), texts]);
    for id in [id, next] {
        ends(&client, "agents.close", &id, false).await;
    }
    assert_eq!(acp.tools(), Vec::<i32>::new());
}

#[tokio::test]
async fn what_it_asks_is_answered_in_its_own_words() {
    let options = json!([
        {"optionId":"yes","kind":"allow_once","name":"Go on"},
        {"optionId":"captain","kind":"ask_captain","name":"Ask the captain"},
        {"optionId":"no","kind":"reject_always","name":"Never"},
    ]);
    let acp = AcpChat::launched(REGISTERED, json!({"options":options}));
    let marker = acp.chat.folder.join("marker");
    let client = acp.chat.daemon.client().await;
    let respond = |id: &str, shown: &Value, answer: Value| {
        json!({"id":id,"generation":1,"request":shown["body"]["id"],"shown":shown["shown"],
            "answer":answer})
    };
    let id = opened(&acp, &client, "run: echo x >> marker").await;
    let shown = card(&client, &id).await;
    let own_words = json!([
        {"value":"0","label":"Go on","refuses":false},
        {"value":"1","label":"Ask the captain","refuses":false},
        {"value":"2","label":"Never","refuses":true},
    ]);
    assert_eq!(shown["body"]["options"], own_words);
    assert_eq!(shown["body"]["answers"], json!(["refuse"]));
    // Not one of them is taken for ours.
    let once = response(&id, &shown, "allowOnce");
    let (code, _) = refused(&client, "agents.respond", once).await;
    assert_eq!(code, "agents.answer_invalid");
    let never = respond(&id, &shown, own(&shown, "Never"));
    call(&client, "agents.respond", never).await;
    state(&client, &id, "idle").await;
    assert!(!marker.exists());

    for (request, label) in [("one", "Go on"), ("two", "Ask the captain")] {
        let again = submission(&id, request, text("run: echo x >> marker"), "send");
        call(&client, "agents.submit", again).await;
        let shown = card(&client, &id).await;
        let allow = respond(&id, &shown, own(&shown, label));
        call(&client, "agents.respond", allow.clone()).await;
        state(&client, &id, "idle").await;
        let (code, _) = refused(&client, "agents.respond", allow).await;
        assert_eq!(code, "agents.request_closed", "{label}");
    }
    assert_eq!(std::fs::read_to_string(&marker).expect("ran"), "x\nx\n");
    let answered = acp.received().into_iter();
    let picked = answered.filter_map(|entry| {
        let outcome = &entry["line"]["result"]["outcome"];
        outcome["optionId"].as_str().map(str::to_owned)
    });
    assert_eq!(picked.collect::<Vec<_>>(), ["no", "yes", "captain"]);
    let rows = items(&client, &id).await;
    let commands = of_kind(&rows, "command").into_iter();
    let states: Vec<_> = commands.map(|command| &command["status"]).collect();
    assert_eq!(states, ["refused", "done", "done"]);
}

#[tokio::test]
async fn another_command_is_asked_about_again() {
    let setup = json!({"abilities":{"loadSession":true}});
    let mut acp = AcpChat::launched(REGISTERED, setup);
    let client = acp.chat.daemon.client().await;
    let id = opened(&acp, &client, "hi").await;
    state(&client, &id, "idle").await;
    drop(client);
    acp.chat.terminate(PATIENCE).await;
    acp.chat
        .daemon
        .write_config(&GOOSE.replace("a  *", "--other"));
    acp.chat.relaunch();
    let client = acp.chat.daemon.client().await;
    on_again(&client, &id, 1).await;
    let tools = acp.tools();
    kill(Pid::from_raw(tools[0]), Signal::SIGKILL).expect("kill");
    gone(tools[0]).await;
    off(&client, &id).await;

    let reopen = reopening(&id, 1);
    let question = asked(&client, "agents.reopen", reopen.clone()).await;
    assert_eq!(question["folder"], json!(acp.chat.folder));
    let more = submission(&id, "more", text("more"), "send");
    asked(&client, "agents.submit", more).await;
    asked(&client, "agents.start", acp.request("next")).await;
    assert_eq!(acp.starts().len(), 1);
    call(&client, "agents.reopen", with(&reopen, &question, "use")).await;
    on_again(&client, &id, 2).await;
    let other = json!(["acp", "$HOME", "--other"]);
    assert_eq!(own_texts(&acp.starts())[1], other);
    let read = conversation(&client, &id).await;
    assert_eq!(read["tool"], "registered:goose");
    // One answer counts for the folder, whichever way it was asked for.
    let next = start(&client, acp.request("next")).await;
    state(&client, &next, "idle").await;
}

/// Kills the tool and has the conversation opened again.
async fn killed_and_reopened(acp: &AcpChat, client: &Client) -> String {
    let request = acp.request("slow: 60");
    let id = start_with(client, &request, "use").await;
    // Writing the prompt opens the turn. The first reply confirms delivery.
    let instruction = request["requestId"].as_str().expect("request id");
    accepted_as(&acp.chat, instruction).await;
    turn_open(&acp.chat).await;
    let tools = acp.tools();
    assert_eq!(tools.len(), 1);
    kill(Pid::from_raw(tools[0]), Signal::SIGKILL).expect("kill");
    gone(tools[0]).await;
    state(client, &id, "failed").await;
    call(client, "agents.reopen", reopening(&id, 1)).await;
    id
}

#[tokio::test]
async fn a_killed_tool_goes_on_only_where_it_said_it_can() {
    for (abilities, method) in [
        (json!({"loadSession":true}), "session/load"),
        (
            json!({"sessionCapabilities":{"resume":{}}}),
            "session/resume",
        ),
    ] {
        // The tool can receive a prompt long before it produces its first content.
        let acp = AcpChat::launched(
            REGISTERED,
            json!({"abilities":abilities, "delays":{"session/prompt":0.2}}),
        );
        let client = acp.chat.daemon.client().await;
        let id = killed_and_reopened(&acp, &client).await;
        on_again(&client, &id, 2).await;
        let kept = acp.conversations();
        let reopened = acp.got(method);
        let reopened: Vec<_> = reopened.iter().map(|given| &given["sessionId"]).collect();
        assert_eq!(reopened, [&json!(kept[0])]);
        submit_now(&client, &id, "next", "send").await;
        accepted_as(&acp.chat, "next").await;
        state(&client, &id, "idle").await;
        assert_eq!(acp.told(), ["slow: 60", "next"]);
        // What it said again is not shown a second time.
        let rows = said(&client, &id).await;
        let times = |text: &str| rows.iter().filter(|(_, said)| said == text).count();
        assert_eq!((times("slow: 60"), times("echo: slow: 60")), (1, 0));
        assert_eq!(acp.got("session/new").len(), 1);
    }

    let acp = AcpChat::launched(REGISTERED, json!({}));
    let client = acp.chat.daemon.client().await;
    let id = killed_and_reopened(&acp, &client).await;
    let failed = |read: &Value| read["generation"] == 2 && read["failure"].is_object();
    let read = conversation_when(&client, &id, failed).await;
    let why = json!({"type":"open","why":{"type":"notReopened"}});
    assert_eq!(read["failure"], why);
    assert_eq!(acp.told(), ["slow: 60"]);
    let sent = ["initialize", "session/new", "session/prompt", "initialize"];
    assert_eq!(methods(&acp), sent);
}

/// Goes on with the conversation of the closed task `id`.
fn past(id: &str) -> Value {
    request(json!({"kind":"past","task":id}), "goose", "")
}

#[tokio::test]
async fn a_past_one_goes_on_only_where_it_said_it_can() {
    let acp = AcpChat::launched(REGISTERED, json!({"abilities":{"loadSession":true}}));
    let client = acp.chat.daemon.client().await;
    let id = opened(&acp, &client, "hi").await;
    state(&client, &id, "idle").await;
    ends(&client, "agents.close", &id, false).await;
    let next = start(&client, past(&id)).await;
    task_when(&client, &next, |task| task["chat"]["process"] == "on").await;
    let loaded = acp.got("session/load");
    let loaded: Vec<_> = loaded.iter().map(|given| &given["sessionId"]).collect();
    assert_eq!(loaded, [&json!(acp.conversations()[0])]);
    assert_eq!(acp.got("session/new").len(), 1);

    let acp = AcpChat::launched(REGISTERED, json!({}));
    let client = acp.chat.daemon.client().await;
    let id = opened(&acp, &client, "hi").await;
    state(&client, &id, "idle").await;
    ends(&client, "agents.close", &id, false).await;
    let check = json!({"profile":"goose","fresh":true});
    call(&client, "agents.capabilities", check).await;
    let starts = acp.starts().len();
    let answer = call(&client, "agents.past", json!({"id":id})).await;
    assert_eq!(answer["carryOn"], json!({"state":"no","reason":"tool"}));
    let (code, detail) = refused(&client, "agents.start", past(&id)).await;
    assert_eq!(code, "agents.past_unavailable");
    assert_eq!(detail, json!({"reason":"tool"}));
    assert_eq!(acp.starts().len(), starts);
}

#[tokio::test]
async fn the_check_asks_for_the_handshake_alone() {
    let setup = json!({"abilities":{"loadSession":true}});
    let acp = AcpChat::launched(REGISTERED, setup);
    let client = acp.chat.daemon.client().await;
    let ask = async |fresh: bool| {
        let params = json!({"profile":"goose","fresh":fresh});
        call(&client, "agents.capabilities", params).await
    };
    let ready = ask(true).await;
    assert_eq!(ready["state"], "ready", "{ready}");
    assert_eq!(
        (&ready["name"], &ready["version"]),
        (&json!("Goose ACP"), &json!("1.2.0"))
    );
    assert_eq!(ready["permissions"], json!([]));
    assert_eq!(ready["models"], Value::Null);
    assert_eq!(ready["ignored"], json!([]));
    let support = ready["support"].as_array().expect("support");
    let yes = support.iter().filter(|one| one[1] == "yes");
    assert_eq!(yes.collect::<Vec<_>>(), [&json!(["resume", "yes"])]);

    let folder = acp.chat.daemon.paths.data_dir.join("agent-probe");
    let starts = acp.starts();
    // Not even its version is asked for in another way.
    assert_eq!(own_texts(&starts), [json!(["acp", "$HOME", "a  *"])]);
    check_probe_folder(&starts[0]["cwd"], &folder);
    assert_eq!(methods(&acp), ["initialize"]);
    assert_eq!(std::fs::read_dir(&folder).expect("folder").count(), 0);
    assert_eq!(acp.tools(), Vec::<i32>::new());
    assert_eq!(ask(false).await, ready);
    assert_eq!(acp.starts().len(), 1);

    acp.set_up(json!({"protocol":2}));
    let other = json!({"state":"failed","message":"Devbox가 아는 ACP 판이 아닙니다."});
    assert_eq!(ask(true).await, other);
    std::fs::remove_file(acp.program()).expect("remove the tool");
    let missing = json!({"state":"missing","command":"goose"});
    assert_eq!(ask(true).await, missing);
}

#[tokio::test]
async fn registered_npx_waits_for_consent_to_its_exact_words() {
    for command in [
        r#"["npx", ["acp", "two words"]]"#,
        r#""npx acp 'two words'""#,
    ] {
        let mut acp = AcpChat::new(REGISTERED);
        let fake = acp.program();
        std::fs::copy(&fake, fake.with_file_name("npx")).expect("private npx");
        let config = GOOSE.replace("['goose','acp','$HOME','a  *']", command);
        acp.chat.daemon.write_config(&config);
        acp.chat.daemon.launch();
        let client = acp.chat.daemon.client().await;
        let request = acp.request("hi");
        let question = asked(&client, "agents.start", request.clone()).await;
        assert_eq!(question["acp"], json!(["npx", "acp", "two words"]));
        assert!(
            question["note"]
                .as_str()
                .expect("warning")
                .contains("작업 폴더에 같은 이름의 프로그램이 있으면 그것이 실행됩니다")
        );
        assert!(acp.starts().is_empty());
        let id = start(&client, with(&request, &question, "use")).await;
        state(&client, &id, "idle").await;
        assert_eq!(own_texts(&acp.starts()), [json!(["acp", "two words"])]);
    }
}

#[tokio::test]
async fn a_home_relative_program_reaches_the_host_under_the_owned_home() {
    for command in [r#"["~/bin/own-goose", "acp"]"#, r#""~/bin/own-goose acp""#] {
        let mut acp = AcpChat::new(REGISTERED);
        let fake = acp.program();
        std::fs::rename(&fake, fake.with_file_name("own-goose")).expect("owned executable");
        acp.chat
            .daemon
            .write_config(&GOOSE.replace("['goose','acp','$HOME','a  *']", command));
        acp.chat.daemon.launch();
        let client = acp.chat.daemon.client().await;
        let id = opened(&acp, &client, "hi").await;
        state(&client, &id, "idle").await;
        assert_eq!(own_texts(&acp.starts()), [json!(["acp"])]);
    }
}
