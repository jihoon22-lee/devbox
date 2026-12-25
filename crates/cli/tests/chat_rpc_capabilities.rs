//! `agents.capabilities` for Pi and omp, with a real daemon, `fake-pi.py` and `fake-omp.py`: what
//! they can do is asked without a conversation, which either would keep.

mod support;

use devbox_cli::client::Client;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use support::{chat::*, rpc::*, settings::*, trust::*};

async fn ask(client: &Client, profile: &str) -> Value {
    let params = json!({"profile":profile,"fresh":true});
    call(client, "agents.capabilities", params).await
}

/// What the daemon says of the tool while the scripted one is set up as `setup` says.
async fn answer(rpc: &RpcChat, client: &Client, setup: Value) -> Value {
    rpc.set_up(setup);
    ask(client, rpc.tool.profile).await
}

fn values(ready: &Value, list: &str) -> Vec<String> {
    let all = ready[list].as_array().expect("a list").iter();
    all.map(|one| one["value"].as_str().expect("a value").to_owned())
        .collect()
}

fn support_of<'a>(ready: &'a Value, item: &str) -> &'a Value {
    let support = ready["support"].as_array().expect("support");
    let found = support.iter().find(|one| one[0] == item);
    &found.expect("item")[1]
}

#[tokio::test]
async fn a_tool_is_asked_without_a_conversation() {
    let probes = [
        (
            PI,
            "1.10.0",
            json!(["--mode", "rpc", "--no-approve", "--no-session"]),
        ),
        (
            OMP,
            "19.8.0",
            json!([
                "--mode",
                "rpc-ui",
                "--cwd=.",
                "--no-lsp",
                "--no-session",
                "--only-mcp=devbox-none"
            ]),
        ),
    ];
    for (tool, version, arguments) in probes {
        let rpc = RpcChat::launched(tool, json!({}));
        let client = rpc.chat.daemon.client().await;
        let ready = ask(&client, tool.profile).await;
        assert_eq!(ready["state"], "ready", "{ready}");
        assert_eq!(
            (&ready["version"], &ready["worked"]),
            (&json!(version), &Value::Null)
        );
        assert_eq!(values(&ready, "models"), ["mock/mock-a", "mock/mock-b"]);
        let permissions = values(&ready, "permissions");
        let (offered, approves) = match tool {
            OMP => (vec!["always-ask", "write", "yolo"], "yes"),
            _ => (vec!["unasked"], "no"),
        };
        assert_eq!(permissions, offered);
        assert_eq!(support_of(&ready, "approval"), approves);
        let works = tool == OMP;
        assert_eq!(
            ready["features"],
            json!({"steer":true,"compact":true,"slashText":true,"work":works,"images":true})
        );
        assert_eq!(ready["support"].as_array().expect("support").len(), 11);
        assert_eq!(ready["ignored"], json!([]));

        // In a folder of Devbox's own, and nothing is left of it.
        let folder = rpc.chat.daemon.paths.data_dir.join("agent-probe");
        let starts = rpc.starts();
        assert_eq!(starts.len(), 1, "{tool:?}");
        assert_eq!(starts[0]["args"], arguments);
        check_probe_folder(&starts[0]["cwd"], &folder);
        if tool == OMP {
            // The `omp daemon` it starts is one of this folder, not the user's.
            let own = json!({"OMP_DAEMON_DIR":folder.join("omp-daemon"),"OMP_DAEMON_TCP":""});
            assert_eq!(starts[0]["daemon"], own);
        }
        assert_eq!(rpc.told(), Vec::<String>::new());
        assert!(rpc.conversations().is_empty(), "{tool:?}");
        assert_eq!(rpc.tools(), Vec::<i32>::new());
        // Asked once: a window that opens later is told what is known.
        let known = json!({"profile":tool.profile});
        assert_eq!(call(&client, "agents.capabilities", known).await, ready);
        assert_eq!(rpc.starts().len(), 1);
    }
}

#[tokio::test]
async fn a_tool_that_is_not_ready_says_why() {
    for (tool, needs, before, old) in [
        (PI, "1.10.0", "1.9.4", "1.9.4"),
        (OMP, "19.8.0", "omp/19.4.2", "19.4.2"),
    ] {
        let mut rpc = RpcChat::new(tool);
        // With no omitted redirect a signed-out probe is conclusive.
        rpc.chat
            .daemon
            .extra_env
            .retain(|(key, _)| key != "PI_CODING_AGENT_DIR");
        rpc.profile(&format!("{} --mode json --verbose", tool.profile));
        rpc.chat.daemon.launch();
        let client = rpc.chat.daemon.client().await;
        let too_old = json!({"state":"old","version":old,"needs":needs});
        let answered = answer(&rpc, &client, json!({"version":before})).await;
        assert_eq!(answered, too_old);
        if tool == OMP {
            // One that does not even start with what Devbox gives it is asked for its version.
            let refuses = json!({"version":before,"dies":"Error: unknown flag: --only-mcp"});
            assert_eq!(answer(&rpc, &client, refuses).await, too_old);
        }
        let signed_out = answer(&rpc, &client, json!({"signedIn":false})).await;
        assert_eq!(signed_out, json!({"state":"signIn"}), "{tool:?}");

        let said = "The settings cannot be read";
        let broken = answer(&rpc, &client, json!({"dies":said})).await;
        assert_eq!(broken, json!({"state":"failed","message":said}));
        assert!(!rpc.chat.log().contains(said));

        // The ignored options are still named, even though the probe omits profile options.
        rpc.set_up(json!({}));
        let ready = ask(&client, "other").await;
        assert_eq!(ready["state"], "ready", "{ready}");
        let dropped = json!([{"name":"--mode","rights":false}]);
        assert_eq!(ready["ignored"], dropped, "{tool:?}");
        let last = rpc.starts().pop().expect("a start");
        assert!(
            !last["args"]
                .as_array()
                .expect("args")
                .contains(&json!("--verbose")),
            "{last}"
        );

        let program = rpc.chat.daemon.home.path().join("bin").join(tool.profile);
        std::fs::remove_file(program).expect("remove the tool");
        let missing = json!({"state":"missing","command":tool.profile});
        assert_eq!(answer(&rpc, &client, json!({})).await, missing);
        assert_eq!(rpc.tools(), Vec::<i32>::new());
    }
}

#[tokio::test]
async fn a_probe_never_loads_a_settings_file_or_extension_from_the_profile() {
    for tool in BOTH {
        let mut rpc = RpcChat::new(tool);
        let file = rpc.chat.folder.join("chosen.json");
        put(&rpc.chat.folder, "chosen.json");
        rpc.profile(&format!(
            "{} --settings '{}' --extension /w/mine.ts",
            tool.profile,
            file.display()
        ));
        rpc.chat.daemon.launch();
        let client = rpc.chat.daemon.client().await;
        let ready = ask(&client, "other").await;
        assert_eq!(ready["state"], "ready", "{ready}");
        let starts = rpc.starts();
        assert_eq!(starts.len(), 1);
        let args = starts[0]["args"].to_string();
        for omitted in ["--settings", "chosen.json", "--extension", "mine.ts"] {
            assert!(!args.contains(omitted), "{tool:?} {args}");
        }
    }
}

/// omp starts in an empty folder, where such a word names something else. Pi does not.
#[tokio::test]
async fn a_command_that_leans_on_the_folder_is_refused_before_a_start() {
    let said = "이 명령은 시작한 폴더에 따라 달라져서 omp 대화에는 쓸 수 없습니다. 설정에서 전체 경로로 적어 주세요.";
    for tool in BOTH {
        let mut rpc = RpcChat::new(tool);
        rpc.profile(&format!("{} --extension ./mine.ts", tool.profile));
        rpc.chat.daemon.launch();
        let client = rpc.chat.daemon.client().await;
        let answer = ask(&client, "other").await;
        if tool == OMP {
            assert_eq!(answer, json!({"state":"terminal","message":said}));
        } else {
            assert_eq!(answer["state"], "ready", "{answer}");
        }
        assert_eq!(rpc.starts().len(), usize::from(tool != OMP));
    }
}

/// The user would be asked about one folder, and Pi would run what stands in another one.
#[tokio::test]
async fn a_command_that_starts_pi_somewhere_else_is_refused_before_a_start() {
    let said = "대화로 열려면 프로필의 명령에 설치한 도구의 실행 파일을 직접 지정하세요.";
    let mut rpc = RpcChat::new(PI);
    let elsewhere = rpc.chat.folder.join("sub");
    put(&elsewhere, PI.file);
    rpc.profile(&format!("cd {} && pi", elsewhere.display()));
    rpc.chat.daemon.launch();
    let client = rpc.chat.daemon.client().await;
    let answer = ask(&client, "other").await;
    assert_eq!(answer, json!({"state":"terminal","message":said}));
    let mut request = rpc.request("hi");
    request["profile"] = json!("other");
    let (code, _) = refused(&client, "agents.start", request).await;
    assert_eq!(code, "agents.chat_unsupported");
    assert_eq!(rpc.starts(), Vec::<Value>::new());
}

/// Neither says its version through the pipes, so it is read beside the conversation.
#[tokio::test]
async fn the_version_that_worked_is_remembered() {
    for (tool, version) in [(PI, "1.10.0"), (OMP, "19.8.0")] {
        let rpc = RpcChat::launched(tool, json!({}));
        let client = rpc.chat.daemon.client().await;
        let id = start(&client, rpc.request("hi")).await;
        state(&client, &id, "idle").await;
        let deadline = Instant::now() + PATIENCE;
        while rpc.chat.record().await["version"] != version {
            assert!(Instant::now() < deadline, "{tool:?}: a version in time");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        submit(&client, &id, "more", "send").await;
        accepted_as(&rpc.chat, "more").await;
        state(&client, &id, "idle").await;
        let ready = ask(&client, tool.profile).await;
        assert_eq!(
            (&ready["state"], &ready["worked"]),
            (&json!("ready"), &json!(version)),
            "{ready}"
        );
    }
}

#[tokio::test]
async fn a_nested_launcher_is_refused_before_probe_start_or_reopen() {
    for tool in BOTH {
        let mut rpc = RpcChat::new(tool);
        rpc.set_up(json!({}));
        rpc.profile(tool.profile);
        rpc.chat
            .fake("npx", "#!/bin/sh\ntouch \"$HOME/npx-ran\"\nexit 1\n");
        rpc.chat.daemon.launch();
        let client = rpc.chat.daemon.client().await;
        let mut request = rpc.request("hi");
        request["profile"] = json!("other");
        let id = start(&client, request).await;
        state(&client, &id, "idle").await;
        let hosts = rpc.chat.hosts();
        drop(client);
        rpc.chat.terminate(PATIENCE).await;
        rpc.profile(&format!("env A=1 nice -n 5 n'px' {}", tool.profile));
        rpc.chat.relaunch();
        let client = rpc.chat.daemon.client().await;
        on_again(&client, &id, 1).await;
        let answer = ask(&client, "other").await;
        assert_eq!(answer["state"], "terminal", "{tool:?} {answer}");
        let mut request = rpc.request("again");
        request["profile"] = json!("other");
        let reopen = json!({"id":id,"generation":1,"askAgain":true});
        for (method, params) in [("agents.start", request), ("agents.reopen", reopen)] {
            let (code, _) = refused(&client, method, params).await;
            assert_eq!(code, "agents.chat_unsupported");
        }
        assert_eq!(rpc.chat.hosts(), hosts);
        assert_eq!(conversation(&client, &id).await["generation"], 1);
        assert!(!rpc.chat.daemon.home.path().join("npx-ran").exists());
    }
}

#[tokio::test]
async fn review_the_first_short_turn_uses_the_probed_version() {
    for (tool, version) in [(PI, "1.10.0"), (OMP, "19.8.0")] {
        let mut rpc = RpcChat::new(tool);
        let program = rpc.chat.daemon.home.path().join("bin").join(tool.profile);
        let body = std::fs::read_to_string(&program).expect("fake program");
        let count = r#"if [ "$1" = --version ]; then
            echo read >> "$HOME/versions"
            [ "$(wc -l < "$HOME/versions")" = 1 ] || exit 1
        fi"#;
        rpc.chat.fake(
            tool.profile,
            &body.replace("#!/bin/sh", &format!("#!/bin/sh\n{count}")),
        );
        rpc.set_up(json!({}));
        rpc.chat.daemon.launch();
        let client = rpc.chat.daemon.client().await;
        assert_eq!(ask(&client, tool.profile).await["version"], version);
        let id = start(&client, rpc.request("hi")).await;
        state(&client, &id, "idle").await;
        assert_eq!(
            rpc.chat
                .query("SELECT version FROM agents_tool_worked")
                .await,
            [version]
        );
        assert_eq!(
            std::fs::read_to_string(rpc.chat.daemon.home.path().join("versions"))
                .expect("version calls"),
            "read\n"
        );
    }
}
