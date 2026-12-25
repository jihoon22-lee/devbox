//! `agents.capabilities` for OpenCode and Antigravity, with a real daemon and `fake-acp.py`: what
//! they can do is asked without a conversation, which either tool would keep.

mod support;

use devbox_cli::client::Client;
use serde_json::{Value, json};
use std::time::Duration;
use support::{acp::*, chat::*, settings::*};

async fn ask(client: &Client, profile: &str) -> Value {
    let params = json!({"profile":profile,"fresh":true});
    call(client, "agents.capabilities", params).await
}

/// What the daemon says of `tool` while the scripted one is set up as `setup` says.
async fn answer(acp: &AcpChat, client: &Client, setup: &Value) -> Value {
    acp.set_up(setup.clone());
    ask(client, acp.tool.profile).await
}

/// The value, the label and the efforts of each model.
fn models(ready: &Value) -> Vec<Value> {
    let models = ready["models"].as_array().expect("models");
    let told = |model: &Value| json!([model["value"], model["label"], model["efforts"]]);
    models.iter().map(told).collect()
}

fn support_of<'a>(ready: &'a Value, item: &str) -> &'a Value {
    let support = ready["support"].as_array().expect("support");
    let found = support.iter().find(|one| one[0] == item);
    &found.expect("item")[1]
}

/// How often the tool was started to list its models.
fn lists(acp: &AcpChat) -> usize {
    let lists = |start: &Value| {
        let words = start["arguments"].as_array().expect("arguments");
        words.contains(&json!("models"))
    };
    acp.starts().iter().filter(|start| lists(start)).count()
}

#[tokio::test]
async fn a_tool_is_asked_without_a_conversation() {
    let three = json!(["low", "medium", "high"]);
    let rows = [
        (
            OPENCODE,
            "2.6.3",
            vec![
                json!(["mock/m1", "mock/m1", []]),
                json!(["mock/m2", "mock/m2", []]),
            ],
            vec!["ask"],
            [json!(["acp"]), json!(["models", "--standalone"])],
        ),
        (
            ANTIGRAVITY,
            "1.6.3",
            vec![
                json!([
                    "gemini-4-neon",
                    "Gemini 4 Neon",
                    ["low", "medium", "high", "xhigh"]
                ]),
                json!(["gemini-4-carbon", "Gemini 4 Carbon", three]),
                json!(["gemini-3.6-flash", "Gemini 3.6 Flash", three]),
                json!(["gemini-3.1-pro", "Gemini 3.1 Pro", ["low", "high"]]),
            ],
            vec!["plan", "default", "accept-edits"],
            [json!(["acp", "--process-per-session"]), json!(["models"])],
        ),
    ];
    for (tool, version, listed, permissions, runs) in rows {
        let acp = AcpChat::launched(tool, json!({}));
        let client = acp.chat.daemon.client().await;
        let ready = ask(&client, tool.profile).await;
        assert_eq!(ready["state"], "ready", "{ready}");
        assert_eq!(ready["version"], version);
        assert_eq!(models(&ready), listed);
        let offered = ready["permissions"].as_array().expect("permissions");
        let offered: Vec<_> = offered.iter().map(|choice| &choice["value"]).collect();
        assert_eq!(offered, permissions);
        assert_eq!(
            ready["features"],
            json!({"steer":true,"compact":true,"slashText":true,"work":true,"images":true})
        );
        assert_eq!(ready["support"].as_array().expect("support").len(), 11);
        assert_eq!(ready["ignored"], json!([]));

        // One handshake and one list, in a folder of Devbox's own, and nothing is left of them.
        let folder = acp.chat.daemon.paths.data_dir.join("agent-probe");
        let starts = acp.starts();
        let words = |start: &Value| {
            check_probe_folder(&start["cwd"], &folder);
            assert_eq!(start["cwd"], starts[0]["cwd"]);
            json!(start["arguments"].as_array().expect("arguments")[4..])
        };
        assert_eq!(starts.iter().map(words).collect::<Vec<_>>(), runs);
        let lines = acp.received().into_iter();
        let methods: Vec<_> = lines
            .filter(|entry| entry.get("line").is_some())
            .map(|entry| entry["line"]["method"].clone())
            .collect();
        assert_eq!(methods, ["initialize"], "{tool:?}");
        assert_eq!(acp.conversations(), Vec::<String>::new());
        assert_eq!(std::fs::read_dir(&folder).expect("folder").count(), 0);
        assert_eq!(acp.tools(), Vec::<i32>::new());
        // Asked once: a window that opens later is told what is known.
        let known = json!({"profile":tool.profile});
        assert_eq!(call(&client, "agents.capabilities", known).await, ready);
        assert_eq!(acp.starts().len(), 2);
    }
}

/// The check of OpenCode and a first opening start it in the same data folder, so neither begins
/// while the other runs.
#[tokio::test]
async fn opencode_is_not_asked_while_it_is_first_opened() {
    let acp = AcpChat::launched(OPENCODE, json!({"delays":{"session/new":3}}));
    let client = acp.chat.daemon.client().await;
    let first = start(&client, acp.asking("")).await;
    until("it is being opened", || acp.got("session/new").len() == 1).await;
    let waits = async {
        tokio::time::sleep(Duration::from_millis(1000)).await;
        assert_eq!(acp.starts().len(), 1);
    };
    let (ready, ()) = tokio::join!(ask(&client, OPENCODE.profile), waits);
    assert_eq!(ready["state"], "ready", "{ready}");
    assert_eq!(conversation(&client, &first).await["process"], "on");
    assert_eq!(acp.starts().len(), 3);
}

#[tokio::test]
async fn opencode_is_not_first_opened_while_it_is_asked() {
    let acp = AcpChat::launched(OPENCODE, json!({"delays":{"initialize":3}}));
    let client = acp.chat.daemon.client().await;
    let opens = async {
        until("it is asked", || acp.got("initialize").len() == 1).await;
        // What starts from now on answers at once.
        acp.set_up(json!({}));
        let first = start(&client, acp.asking("")).await;
        tokio::time::sleep(Duration::from_millis(1000)).await;
        assert_eq!((acp.starts().len(), acp.chat.hosts().len()), (1, 0));
        first
    };
    let (ready, first) = tokio::join!(ask(&client, OPENCODE.profile), opens);
    assert_eq!(ready["state"], "ready", "{ready}");
    conversation_when(&client, &first, |chat| chat["process"] == "on").await;
    assert_eq!(acp.starts().len(), 3);
}

#[tokio::test]
async fn a_tool_that_is_not_ready_says_why() {
    for (tool, needs) in [(OPENCODE, "2.6.3"), (ANTIGRAVITY, "1.6.3")] {
        let mut acp = AcpChat::new(tool);
        acp.profile(&format!("{} --no-such-option", tool.program));
        acp.chat.daemon.launch();
        let client = acp.chat.daemon.client().await;
        let old = json!({"state":"old","version":"1.0.0","needs":needs});
        let version = json!({"version":"1.0.0"});
        assert_eq!(answer(&acp, &client, &version).await, old);

        // OpenCode has models to use without signing in.
        let signed_out = answer(&acp, &client, &json!({"signedOut":true})).await;
        let state = if tool == OPENCODE { "ready" } else { "signIn" };
        assert_eq!(signed_out["state"], state, "{signed_out}");

        let said = "The data folder cannot be opened";
        let error = json!({"errors":{"initialize":{"code":-32603,"message":said}}});
        let failed = json!({"state":"failed","message":said});
        assert_eq!(answer(&acp, &client, &error).await, failed);
        // The tool's own words, which name the option.
        acp.set_up(json!({}));
        let failed = ask(&client, "other").await;
        assert_eq!(failed["state"], "failed", "{failed}");
        let message = failed["message"].as_str().expect("message");
        assert!(message.contains("--no-such-option"), "{message}");
        let log = acp.chat.log();
        assert!(!log.contains(said) && !log.contains("no-such"), "{log}");

        std::fs::remove_file(acp.program()).expect("remove the tool");
        let missing = json!({"state":"missing","command":tool.program});
        assert_eq!(answer(&acp, &client, &json!({})).await, missing);
        assert_eq!(acp.got("session/new"), Vec::<Value>::new());
    }
}

#[tokio::test]
async fn what_opencode_does_not_say_does_not_work() {
    let acp = AcpChat::launched(OPENCODE, json!({}));
    let client = acp.chat.daemon.client().await;
    let rows = [
        ("steering", ["steer", "work"]),
        ("opencode/child-session-updates", ["work", "steer"]),
    ];
    for (word, [lost, kept]) in rows {
        let ready = answer(&acp, &client, &json!({"lacks":[word]})).await;
        let told = |item| (support_of(&ready, item), &ready["features"][item]);
        assert_eq!(told(lost), (&json!("no"), &json!(false)), "{word}");
        assert_eq!(told(kept), (&json!("yes"), &json!(true)), "{word}");
    }
}

#[tokio::test]
async fn a_list_that_failed_is_asked_for_once_more() {
    for tool in BOTH {
        let acp = AcpChat::launched(tool, json!({}));
        let client = acp.chat.daemon.client().await;
        let ready = answer(&acp, &client, &json!({"failedLists":1})).await;
        assert!(!models(&ready).is_empty(), "{tool:?}");
        assert_eq!(lists(&acp), 2, "{tool:?}");
        // Without a list it is ready all the same.
        let ready = answer(&acp, &client, &json!({"failedLists":4})).await;
        assert_eq!(
            (&ready["state"], &ready["models"]),
            (&json!("ready"), &Value::Null)
        );
        assert_eq!(lists(&acp), 4, "{tool:?}");
    }
}

#[tokio::test]
async fn the_options_a_conversation_with_antigravity_drops_are_named() {
    let named = |name: &str, rights: bool| json!({"name":name,"rights":rights});
    let cases = [
        ("agy --mode plan", vec![named("--mode", true)]),
        // This one counts in a conversation as well.
        ("agy --sandbox --mode plan", vec![named("--mode", false)]),
        (
            "env agy --model gemini-4-carbon --effort low",
            vec![named("--model", false), named("--effort", false)],
        ),
    ];
    for (command, dropped) in cases {
        let mut acp = AcpChat::new(ANTIGRAVITY);
        acp.profile(command);
        acp.chat.daemon.launch();
        let client = acp.chat.daemon.client().await;
        let ready = ask(&client, "other").await;
        assert_eq!(ready["state"], "ready", "{ready}");
        assert_eq!(ready["ignored"], json!(dropped), "{command}");
    }
}

/// The same profile is checked before the probe, admission and stopping an existing host.
#[tokio::test]
async fn a_changed_command_cannot_move_the_conversation_or_run_a_launcher() {
    for (tool, command) in [
        (OPENCODE, "npx opencode-ai"),
        (ANTIGRAVITY, "npx agy"),
        (OPENCODE, "opencode --log-level INFO ../other"),
        (ANTIGRAVITY, "agy --add-dir=../other"),
    ] {
        let mut acp = AcpChat::new(tool);
        acp.profile(tool.program);
        acp.chat
            .fake("npx", "#!/bin/sh\ntouch \"$HOME/npx-ran\"\nexit 1\n");
        acp.chat.daemon.launch();
        let client = acp.chat.daemon.client().await;
        let request = || {
            let mut request = acp.request("hi");
            request["profile"] = json!("other");
            request
        };
        let id = start(&client, request()).await;
        state(&client, &id, "idle").await;
        let hosts = acp.chat.hosts();
        let again = request();
        drop(client);
        acp.chat.terminate(PATIENCE).await;
        acp.profile(command);
        acp.chat.relaunch();
        let client = acp.chat.daemon.client().await;
        on_in(&client, &id, 1).await;
        let answer = ask(&client, "other").await;
        assert_eq!(answer["state"], "terminal", "{command}: {answer}");
        let reopen = json!({"id":id,"generation":1,"askAgain":true});
        for (method, params) in [("agents.start", again), ("agents.reopen", reopen)] {
            let (code, _) = refused(&client, method, params).await;
            assert_eq!(code, "agents.chat_unsupported", "{command}");
        }
        assert!(!acp.chat.daemon.home.path().join("npx-ran").exists());
        assert_eq!(acp.starts().len(), 1);
        assert_eq!(acp.chat.hosts(), hosts);
        assert_eq!(conversation(&client, &id).await["generation"], 1);
    }
}

#[tokio::test]
async fn a_changed_family_keeps_the_original_host_and_queue() {
    let mut acp = AcpChat::new(ANTIGRAVITY);
    acp.profile("agy");
    acp.chat.daemon.launch();
    let client = acp.chat.daemon.client().await;
    let mut request = acp.request("hi");
    request["profile"] = json!("other");
    let id = start(&client, request).await;
    state(&client, &id, "idle").await;
    let hosts = acp.chat.hosts();
    let rows = acp.chat.rows().await;
    drop(client);
    acp.chat.terminate(PATIENCE).await;
    acp.tool = OPENCODE;
    acp.profile("opencode");
    let path = acp.chat.folder.join(ANTIGRAVITY.file);
    std::fs::create_dir_all(path.parent().expect("test fixture")).expect("test fixture");
    std::fs::write(path, "{}").expect("test fixture");
    acp.chat.relaunch();
    let client = acp.chat.daemon.client().await;
    on_in(&client, &id, 1).await;
    let change = configuration(&client, &id, set("model", json!("new")), json!({})).await;
    for (method, params) in [
        (
            "agents.submit",
            submission(&id, "more", text("more"), "send"),
        ),
        (
            "agents.submit",
            submission(&id, "later", text("later"), "queue"),
        ),
        ("agents.configure", change),
        (
            "agents.reopen",
            json!({"id":id,"generation":1,"askAgain":true}),
        ),
    ] {
        let (code, detail) = refused(&client, method, params).await;
        assert_eq!(code, "agents.chat_tool_changed");
        assert_eq!(
            detail,
            json!({"original":"Antigravity","current":"OpenCode"})
        );
    }
    assert_eq!(acp.chat.rows().await, rows);
    assert_eq!(acp.chat.hosts(), hosts);
    assert_eq!(acp.got("session/prompt").len(), 1);
    assert_eq!(conversation(&client, &id).await["permissions"], json!([]));
}

#[tokio::test]
async fn an_ambiguous_config_is_terminal_only_before_the_probe() {
    let mut acp = AcpChat::new(OPENCODE);
    acp.profile("OPENCODE_CONFIG_DIR=/proc/self/cwd opencode");
    acp.chat.daemon.launch();
    let client = acp.chat.daemon.client().await;
    let answer = ask(&client, "other").await;
    assert_eq!(answer["state"], "terminal");
    assert!(
        answer["message"]
            .as_str()
            .expect("test fixture")
            .contains("설정 경로")
    );
    let mut request = acp.request("hi");
    request["profile"] = json!("other");
    assert_eq!(
        refused(&client, "agents.start", request).await.0,
        "agents.chat_settings_path"
    );
    assert!(acp.starts().is_empty());
}

#[tokio::test]
async fn acp_lookup_is_shared_by_admission_and_opening() {
    for tool in BOTH {
        let acp = AcpChat::launched(tool, json!({}));
        let user = acp.chat.daemon.home.path();
        let profile = user.join(".profile");
        let body = std::fs::read_to_string(&profile).expect("fixture profile");
        let silent =
            "if [ \"$0\" = devbox-probe ]; then echo \"$1\" >> \"$HOME/asked\"; exit 0; fi\n";
        std::fs::write(&profile, format!("{silent}{body}")).expect("silent shell");
        let client = acp.chat.daemon.client().await;
        let id = start(&client, acp.request("hi")).await;
        state(&client, &id, "idle").await;
        let asked = std::fs::read_to_string(user.join("asked")).expect("shell attempts");
        assert_eq!(asked, format!("{}\n", tool.program));
    }
}

#[tokio::test]
async fn acp_lookup_is_shared_by_profiles_with_literal_settings() {
    for (tool, command) in [
        (OPENCODE, "OPENCODE_CONFIG=local.json opencode"),
        (ANTIGRAVITY, "env LANG=C agy"),
    ] {
        let mut acp = AcpChat::new(tool);
        acp.profile(command);
        std::fs::remove_file(acp.program()).expect("remove scripted tool");
        acp.chat.daemon.launch();
        let client = acp.chat.daemon.client().await;
        let missing = json!({"state":"missing", "command":tool.program});
        assert_eq!(ask(&client, "other").await, missing);
        assert!(acp.starts().is_empty());
    }
}
