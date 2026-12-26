//! `agents.capabilities`, with a real daemon and the scripted tools.

mod support;

use devbox_cli::client::Client;
use serde_json::{Value, json};
use std::process::Stdio;
use support::chat::*;
use support::claude::Claude;
use support::codex::*;

async fn ask(client: &Client, profile: &str) -> Value {
    call(client, "agents.capabilities", json!({"profile":profile})).await
}

async fn ask_again(client: &Client, profile: &str) -> Value {
    let params = json!({"profile":profile,"fresh":true});
    call(client, "agents.capabilities", params).await
}

fn a_profile(id: &str, command: &str, hooks: &str) -> String {
    let command = serde_json::to_string(command).expect("TOML string");
    format!("[[agents.profiles]]\nid='{id}'\nlabel='{id}'\ncommand={command}\nhooks='{hooks}'\n")
}

fn support_of<'a>(answer: &'a Value, item: &str) -> &'a str {
    let support = answer["support"].as_array().expect("support");
    let found = support.iter().find(|one| one[0] == item).expect("item");
    found[1].as_str().expect("support")
}

/// The methods the app servers received.
fn methods(codex: &Codex) -> Vec<String> {
    let received = codex.received();
    let named = received
        .iter()
        .filter_map(|line| line["line"]["method"].as_str());
    named.map(str::to_owned).collect()
}

#[tokio::test]
async fn a_terminal_only_tool_starts_nothing() {
    let mut codex = Codex::new();
    let gone = a_profile("plain", "no-such-tool", "none");
    codex.chat.daemon.write_config(&gone);
    codex.chat.daemon.launch();
    let client = codex.chat.daemon.client().await;
    assert_eq!(ask(&client, "plain").await, json!({"state":"unsupported"}));
    assert!(
        !codex
            .chat
            .daemon
            .paths
            .data_dir
            .join("agent-probe")
            .exists()
    );
    let params = json!({"profile":"nobody"});
    let (code, _) = refused(&client, "agents.capabilities", params).await;
    assert_eq!(code, "agents.profile_not_found");
}

#[tokio::test]
async fn missing_old_signed_out_and_broken_tools_say_so() {
    let codex = Codex::launched(json!({}));
    let client = codex.chat.daemon.client().await;
    std::fs::remove_file(codex.program()).expect("remove the tool");
    assert_eq!(
        ask(&client, "codex").await,
        json!({"state":"missing","command":"codex"})
    );
    // Installed since: asking again looks it up again.
    codex.replace_program();
    codex.set_up(json!({"version":"0.179.9"}));
    assert_eq!(
        ask_again(&client, "codex").await,
        json!({"state":"old","version":"0.179.9","needs":"0.180.0"})
    );
    codex.set_up(json!({"signedIn":false}));
    assert_eq!(ask_again(&client, "codex").await, json!({"state":"signIn"}));
    let said = "Error: approval_policy = \"untrusted\" is no longer supported";
    codex.set_up(json!({"broken":said}));
    assert_eq!(
        ask(&client, "codex").await,
        json!({"state":"failed","message":said})
    );
    let log = codex.chat.log();
    assert!(log.contains("asked a tool what it can do"), "{log}");
    assert!(!log.contains("no longer supported"), "{log}");
}

#[tokio::test]
async fn a_tool_that_cannot_open_is_asked_again() {
    let codex = Codex::launched(json!({}));
    let client = codex.chat.daemon.client().await;
    assert_eq!(ask(&client, "codex").await["state"], "ready");
    codex.set_up(json!({"signedIn":false}));
    let id = start(&client, codex.request("hi")).await;
    state(&client, &id, "failed").await;
    assert_eq!(ask(&client, "codex").await, json!({"state":"signIn"}));
}

#[tokio::test]
async fn claude_is_asked_without_a_conversation() {
    let claude = Claude::launched(json!({}));
    let client = claude.chat.daemon.client().await;
    let ready = ask(&client, "claude").await;
    assert_eq!(ready["state"], "ready", "{ready}");
    assert_eq!(ready["version"], "2.1.357");
    let values = |list: &str| {
        let list = ready[list].as_array().expect("a list");
        let values = list.iter().map(|one| one["value"].clone());
        values.collect::<Value>()
    };
    assert_eq!(values("models"), json!(["claude-opus-5-6", "sonnet"]));
    assert_eq!(
        values("permissions"),
        json!(["plan", "default", "acceptEdits", "bypassPermissions"])
    );
    assert_eq!(ready["support"].as_array().expect("support").len(), 11);
    assert_eq!(ready["ignored"], json!([]));

    let folder = claude.chat.daemon.paths.data_dir.join("agent-probe");
    let received = claude.received();
    assert_eq!(received.len(), 3, "{received:?}");
    check_probe_folder(&received[0]["start"]["cwd"], &folder);
    assert_eq!(claude.arguments("--safe-mode"), [["--safe-mode"]]);
    assert_eq!(received[1]["line"]["request"]["subtype"], "initialize");
    assert_eq!(received[2]["end"], "eof");
    assert_eq!(std::fs::read_dir(&folder).expect("folder").count(), 0);
    assert!(!claude.config.join("projects").exists());
    assert_eq!(claude.tools(), Vec::<i32>::new());
}

#[tokio::test]
async fn an_old_signed_out_or_broken_claude_says_so() {
    let mut claude = Claude::new();
    let wrapped = a_profile("wrapped", "env claude", "claude");
    claude.chat.daemon.write_config(&wrapped);
    claude.chat.daemon.launch();
    let client = claude.chat.daemon.client().await;
    let old = |version: &str| json!({"state":"old","version":version,"needs":"2.1.357"});
    let unknown = "error: unknown option '--safe-mode'";
    let gone = "Error: Settings file not found: /x";
    let broken = json!({"state":"failed","message":gone});
    let before = json!({"version":"2.1.200","startError":unknown});
    let cases = [
        ("claude", json!({"version":"2.1.356"}), old("2.1.356")),
        (
            "claude",
            json!({"signedIn":false}),
            json!({"state":"signIn"}),
        ),
        ("claude", json!({"startError":gone}), broken),
        // It ended without its version, which its program tells.
        ("claude", before.clone(), old("2.1.200")),
        // What another program tells, or what is not too old, would be a wrong reason.
        ("wrapped", before, old("")),
        ("claude", json!({"startError":unknown}), old("")),
    ];
    for (profile, setup, expected) in cases {
        claude.set_up(setup.clone());
        assert_eq!(ask_again(&client, profile).await, expected, "{setup}");
    }
    let log = claude.chat.log();
    assert!(log.contains("asked a tool what it can do"), "{log}");
    assert!(
        !log.contains("not found: /x") && !log.contains("--safe-mode"),
        "{log}"
    );
}

fn two_models() -> Value {
    let model = |id: &str, is_default: bool| {
        json!({"id":id,"model":id,"displayName":id,"hidden":false,
            "supportedReasoningEfforts":[{"reasoningEffort":"medium","description":"medium"}],
            "defaultReasoningEffort":"medium","isDefault":is_default})
    };
    json!([model("one", true), model("two", false)])
}

#[tokio::test]
async fn ready_lists_models_and_permissions() {
    let codex = Codex::launched(json!({"models":two_models()}));
    let client = codex.chat.daemon.client().await;
    let ready = ask(&client, "codex").await;
    assert_eq!(ready["state"], "ready", "{ready}");
    assert_eq!(
        (&ready["version"], &ready["worked"]),
        (&json!("0.180.0"), &Value::Null)
    );
    assert_eq!(ready["models"].as_array().expect("models").len(), 2);
    let permissions = ready["permissions"].as_array().expect("permissions");
    let values: Vec<_> = permissions.iter().map(|choice| &choice["value"]).collect();
    assert_eq!(values, ["read-only", "workspace", "full"]);
    assert_eq!(ready["support"].as_array().expect("support").len(), 11);
    assert_eq!(
        ready["features"],
        json!({"steer":true,"compact":true,"slashText":false,"work":true,"images":true})
    );
    assert_eq!(ready["ignored"], json!([]));
}

#[tokio::test]
async fn two_windows_share_one_probe() {
    let slow = json!({"delay":{"initialize":0.5}});
    let codex = Codex::launched(slow.clone());
    let one = codex.chat.daemon.client().await;
    let two = codex.chat.daemon.client().await;
    let asked = || codex.sent("initialize").len();
    let (first, second) = tokio::join!(ask(&one, "codex"), ask(&two, "codex"));
    assert_eq!(first, second);
    assert_eq!(ask(&one, "codex").await, first);
    assert_eq!(asked(), 1);
    codex.replace_program();
    ask(&one, "codex").await;
    assert_eq!(asked(), 2);
    ask_again(&one, "codex").await;
    assert_eq!(asked(), 3);

    // Signing in changes no file, so that answer is shared and not remembered.
    let mut signed_out = slow;
    signed_out["signedIn"] = json!(false);
    codex.set_up(signed_out);
    codex.replace_program();
    let (first, second) = tokio::join!(ask(&one, "codex"), ask(&two, "codex"));
    assert_eq!(
        (&first["state"], &second["state"]),
        (&json!("signIn"), &json!("signIn"))
    );
    assert_eq!(asked(), 4);
    ask(&one, "codex").await;
    assert_eq!(asked(), 5);
}

#[tokio::test]
async fn asking_leaves_nothing() {
    for version in ["0.180.0", "0.181.0"] {
        let codex = Codex::launched(json!({"version":version}));
        let client = codex.chat.daemon.client().await;
        assert_eq!(ask(&client, "codex").await["state"], "ready");
        let settings = std::fs::read(codex.home.join("config.toml")).expect("settings");
        assert_eq!(settings, SETTINGS.as_bytes());
        assert_eq!(
            methods(&codex),
            ["initialize", "initialized", "account/read", "model/list"]
        );
        let folder = codex.chat.daemon.paths.data_dir.join("agent-probe");
        check_probe_folder(&codex.received()[0]["cwd"], &folder);
        assert_eq!(std::fs::read_dir(&folder).expect("folder").count(), 0);
        assert_eq!(codex.servers(), Vec::<i32>::new());
        assert_eq!(
            codex.chat.query("SELECT id FROM agents_tasks").await.len(),
            0
        );
    }
}

#[tokio::test]
async fn a_newer_codex_shows_what_it_lost() {
    let codex = Codex::launched(json!({"version":"0.181.0","missing":["turn/steer"]}));
    let client = codex.chat.daemon.client().await;
    let ready = ask(&client, "codex").await;
    assert_eq!(ready["state"], "ready", "{ready}");
    assert_eq!(support_of(&ready, "steer"), "no");
    assert_eq!(ready["features"]["steer"], false);
    assert_eq!(ready["features"]["compact"], true);

    let gate = codex.chat.daemon.home.path().join("gate");
    let id = start(&client, codex.request(&format!("hold: {}", gate.display()))).await;
    turn_open(&codex.chat).await;
    let conversation = call(&client, "agents.conversation", json!({"id":id})).await;
    assert_eq!(conversation["features"]["steer"], false, "{conversation}");
    let listed = items_when(&client, &id, |items| !items.is_empty()).await;
    let how = format!("steer:{}", listed[0]["turn"].as_str().expect("turn"));
    let steer = submission(&id, "more", text("more"), &how);
    let (code, _) = refused(&client, "agents.submit", steer).await;
    assert_eq!(code, "agents.steer_unavailable");
    std::fs::write(&gate, "").expect("gate");
    state(&client, &id, "idle").await;

    codex.set_up(json!({"version":"0.181.0","missing":["turn/interrupt"]}));
    let failed = ask_again(&client, "codex").await;
    assert_eq!(failed["state"], "failed", "{failed}");
    let message = failed["message"].as_str().expect("message");
    assert!(message.contains("turn/interrupt"), "{message}");

    codex.set_up(json!({"version":"0.181.0","schemaFails":true}));
    let unknown = ask_again(&client, "codex").await;
    for item in ["approval", "steer", "compact", "work"] {
        assert_eq!(support_of(&unknown, item), "unknown");
    }
    assert_eq!(
        unknown["features"],
        json!({"steer":false,"compact":false,"slashText":false,"work":false,"images":true})
    );
}

#[tokio::test]
async fn an_option_a_conversation_drops_is_named() {
    let mut codex = Codex::new();
    let narrow = a_profile("narrow", "codex --sandbox read-only", "codex");
    let chained = a_profile("chained", "true && codex", "codex");
    codex
        .chat
        .daemon
        .write_config(&format!("{narrow}{chained}"));
    codex.chat.daemon.launch();
    let client = codex.chat.daemon.client().await;
    let narrow = ask(&client, "narrow").await;
    assert_eq!(
        narrow["ignored"],
        json!([{"name":"--sandbox","rights":true}])
    );
    let chained = ask(&client, "chained").await;
    assert_eq!(chained["state"], "terminal", "{chained}");
}

#[tokio::test]
async fn a_conversation_that_worked_is_remembered() {
    let mut codex = Codex::launched(json!({}));
    let client = codex.chat.daemon.client().await;
    start(&client, codex.request("fail: other")).await;
    until("the turn ended", || codex.completed() == 1).await;
    assert_eq!(ask(&client, "codex").await["worked"], Value::Null);
    let id = start(&client, codex.request("hi")).await;
    state(&client, &id, "idle").await;
    assert_eq!(ask(&client, "codex").await["worked"], "0.180.0");
    drop(client);
    codex.chat.terminate(PATIENCE).await;
    codex.chat.relaunch();
    let client = codex.chat.daemon.client().await;
    assert_eq!(ask(&client, "codex").await["worked"], "0.180.0");
}

/// What the stored conversation of `id` says about the version of its tool.
async fn version_of(chat: &Chat, id: &str) -> Value {
    let sql = format!("SELECT body FROM agents_chats WHERE id='{id}'");
    let body = chat.query(&sql).await.remove(0);
    serde_json::from_str::<Value>(&body).expect("record")["version"].clone()
}

#[tokio::test]
async fn a_tool_that_hides_its_version_is_asked_with_an_option() {
    let chat = Chat::launched();
    let probed = json!({"probed":{"type":"ready","support":[]}});
    let opened = json!({"type":"opened","value":{"conversation":"$id","replaced":false}});
    chat.write_script(json!([
        {"on":"probe","do":[{"raw":probed.to_string()}]},
        {"on":"open","do":[{"event":opened}]},
    ]));
    // As the daemon reads it: through the user's login shell.
    let mut python = chat.daemon.environment("bash");
    python
        .args(["-lic", "python3 --version"])
        .stdout(Stdio::piped());
    let said = python.output().expect("python3").stdout;
    let said = String::from_utf8(said).expect("text");
    let expected = json!(said.split_whitespace().last().expect("version"));
    let client = chat.daemon.client().await;

    // Nothing is remembered of the tool: the version is read beside the opening.
    let first = chat.opened(&client).await;
    let deadline = std::time::Instant::now() + PATIENCE;
    while version_of(&chat, &first).await != expected {
        assert!(std::time::Instant::now() < deadline, "no version in time");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(ask(&client, "synth").await["worked"], Value::Null);
    submit(&client, &first, "go", "send").await;
    state(&client, &first, "idle").await;
    let ready = ask(&client, "synth").await;
    assert_eq!(
        (&ready["version"], &ready["worked"]),
        (&expected, &expected)
    );

    // Remembered by now, so it is there with the opening.
    let second = chat.opened(&client).await;
    assert_eq!(version_of(&chat, &second).await, expected);
}

fn times_opened(codex: &Codex) -> usize {
    codex.sent("initialize").len()
}

#[tokio::test]
async fn an_opening_that_takes_too_long_is_forgotten() {
    let mut codex = Codex::new();
    let limit = ("DEVBOX_TEST_OPEN_MS".into(), "1000".into());
    codex.chat.daemon.extra_env.push(limit);
    codex.chat.daemon.launch();
    let client = codex.chat.daemon.client().await;
    assert_eq!(ask(&client, "codex").await["state"], "ready");
    ask(&client, "codex").await;
    assert_eq!(times_opened(&codex), 1);
    codex.set_up(json!({"delay":{"initialize":30}}));
    let id = start(&client, codex.request("hi")).await;
    state(&client, &id, "failed").await;
    codex.set_up(json!({}));
    let before = times_opened(&codex);
    ask(&client, "codex").await;
    assert_eq!(times_opened(&codex), before + 1);
}

#[tokio::test]
async fn an_opening_of_an_earlier_daemon_is_forgotten_too() {
    let mut codex = Codex::launched(json!({
        "delay":{"thread/start":12}, "error":{"thread/start":"cannot open this"}
    }));
    let client = codex.chat.daemon.client().await;
    let id = start(&client, codex.request("hi")).await;
    until("the opening waits", || {
        !codex.sent("thread/start").is_empty()
    })
    .await;
    drop(client);
    codex.chat.terminate(PATIENCE).await;
    codex.set_up(json!({}));
    codex.chat.relaunch();
    let client = codex.chat.daemon.client().await;
    assert_eq!(ask(&client, "codex").await["state"], "ready");
    let asked = times_opened(&codex);
    let task = get(&client, &id).await;
    assert_ne!(task["state"], "failed", "it failed before the question");
    state(&client, &id, "failed").await;
    ask(&client, "codex").await;
    assert_eq!(times_opened(&codex), asked + 1);
}

/// How often the synthetic tool of `synth` was started.
fn runs(chat: &Chat) -> usize {
    let received = chat.received();
    received
        .iter()
        .filter(|line| line.get("argv").is_some())
        .count()
}

#[tokio::test]
async fn a_stopping_daemon_starts_no_further_check() {
    let mut chat = Chat::launched();
    // It never answers and does not end with its input.
    chat.write_script(on("probe", vec![json!({"hang":true})]));
    let mut windows = tokio::task::JoinSet::new();
    for _ in 0..3 {
        let client = chat.daemon.client().await;
        windows.spawn(async move {
            let params = json!({"profile":"synth"});
            let _ = client.raw_call("agents.capabilities", params, None).await;
        });
    }
    until("the tool is asked", || {
        chat.received()
            .iter()
            .any(|line| line.get("probe").is_some())
    })
    .await;
    // For the two other questions to be waiting.
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    let stopped = std::time::Instant::now();
    chat.terminate(PATIENCE).await;
    let took = stopped.elapsed();
    assert_eq!(runs(&chat), 1, "after {took:?}");
    assert!(took < std::time::Duration::from_secs(5), "{took:?}");
}

#[tokio::test]
async fn a_closed_window_leaves_the_question_to_the_others() {
    let codex = Codex::launched(json!({"delay":{"initialize":1}}));
    let one = codex.chat.daemon.client().await;
    let two = codex.chat.daemon.client().await;
    let first = tokio::spawn(async move { ask(&one, "codex").await });
    until("the tool is asked", || times_opened(&codex) == 1).await;
    let second = tokio::spawn(async move { ask(&two, "codex").await });
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    first.abort();
    assert_eq!(second.await.expect("second window")["state"], "ready");
    assert_eq!(times_opened(&codex), 1);
}

#[tokio::test]
async fn a_version_of_a_wrapper_is_not_the_tools() {
    let mut chat = Chat::new();
    let script = chat.daemon.home.path().join("synth.json");
    let line = profile("synth", &script).replace("command=\"", "command=\"env A=1 ");
    chat.daemon.write_config(&line);
    chat.daemon.launch();
    let probed = json!({"probed":{"type":"ready","support":[]}});
    chat.write_script(json!([{"on":"probe","do":[{"raw":probed.to_string()}]}]));
    let client = chat.daemon.client().await;
    let ready = ask(&client, "synth").await;
    assert_eq!(ready["state"], "ready", "{ready}");
    assert_eq!(ready["version"], Value::Null, "{ready}");
}

#[tokio::test]
async fn a_start_asks_a_silent_login_shell_once_for_its_opening() {
    let codex = Codex::launched(json!({}));
    let user = codex.chat.daemon.home.path();
    let profile = user.join(".profile");
    let body = std::fs::read_to_string(&profile).expect("profile");
    let silent = "if [ \"$0\" = devbox-probe ]; then echo \"$1\" >> \"$HOME/asked\"; exit 0; fi\n";
    std::fs::write(&profile, format!("{silent}{body}")).expect("profile");
    let asked = || std::fs::read_to_string(user.join("asked")).unwrap_or_default();
    let client = codex.chat.daemon.client().await;
    let id = start(&client, codex.request("hi")).await;
    state(&client, &id, "idle").await;
    // The host starts with the program that admission already found.
    assert_eq!(asked(), "codex\n");
}

#[tokio::test]
async fn a_probe_leaves_the_profiles_files_for_the_opening() {
    let mut claude = Claude::new();
    let file = claude.chat.folder.join("chosen file.json");
    std::fs::write(&file, "{}").expect("project settings");
    let absolute = format!(
        "env A=1 claude --settings='{}' --plugin-dir sub",
        file.display()
    );
    let relative = "claude --settings 'chosen file.json' --add-dir other --mcp-config ./server.json --agents own.json";
    let profiles =
        a_profile("absolute", &absolute, "claude") + &a_profile("relative", relative, "claude");
    claude.chat.daemon.write_config(&profiles);
    claude.set_up(json!({"signedIn":false}));
    claude.chat.daemon.launch();
    let client = claude.chat.daemon.client().await;
    let one = ask(&client, "absolute").await;
    let two = ask(&client, "relative").await;
    assert_eq!(claude.starts().len(), 2);
    for start in claude.starts() {
        let args = start["args"].to_string();
        for omitted in [
            "--settings",
            "chosen file",
            "--add-dir",
            "other",
            "--plugin-dir",
            "sub",
            "--mcp-config",
            "server.json",
            "--agents",
            "own.json",
        ] {
            assert!(!args.contains(omitted), "{args}");
        }
    }
    assert_eq!(one["state"], "ready", "{one}");
    assert_eq!(two["state"], "ready", "{two}");
    let mut request = claude.request("hi");
    request["profile"] = json!("relative");
    let (code, details) = refused(&client, "agents.start", request.clone()).await;
    assert_eq!(code, "agents.folder_trust");
    request["trust"] = json!({"digest":details["digest"],"answer":"use"});
    let id = start(&client, request).await;
    state(&client, &id, "failed").await;
    assert_eq!(
        claude.chat.record().await["failure"],
        json!({"type":"open","why":{"type":"signIn"}})
    );
    assert_eq!(claude.arguments("--settings")[2], ["--settings"]);
}

#[tokio::test]
async fn capabilities_never_start_a_package_action() {
    let mut codex = Codex::new();
    let plain = a_profile("plain", "npx @openai/codex@latest", "codex");
    let action = a_profile("action", "npx @openai/codex@latest exec", "codex");
    codex.chat.daemon.write_config(&format!("{plain}{action}"));
    codex.chat.fake(
        "npx",
        r#"#!/bin/sh
echo started >> "$HOME/launcher"
shift
[ "$1" = exec ] && exit 1
exec "$HOME/bin/codex" "$@"
"#,
    );
    codex.chat.daemon.launch();
    let client = codex.chat.daemon.client().await;
    let log = codex.chat.daemon.home.path().join("launcher");
    let support = ask(&client, "action").await;
    assert!(!log.exists(), "a probe started the action");
    assert_eq!(support["state"], "terminal");
    let mut request = codex.chat.request("");
    request["profile"] = json!("action");
    let (code, _) = refused(&client, "agents.start", request).await;
    assert_eq!(code, "agents.chat_unsupported");
    assert!(!log.exists());
    let support = ask(&client, "plain").await;
    assert_eq!(support["state"], "terminal", "{support}");
    assert!(!log.exists());
}
