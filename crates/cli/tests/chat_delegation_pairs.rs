//! Each built-in conversation delegates to each other one and to its own kind.
//! Real daemon, hosts and delegation servers. Only the six tools are scripted.
mod support;

use devbox_cli::client::{Client, ClientError};
use devbox_protocol::{
    message::ClientKind,
    secrets::{Bootstrap, Unlock},
};
use devbox_secrets::crypto::Key;
use serde_json::{Value, json};
use std::{fs, path::Path};
use support::{chat::*, settings::conversation_when};

const CHILDREN: [(&str, &str, &str); 6] = [
    ("codex", "read-only", "reads"),
    ("claude", "default", "reads"),
    ("opencode", "ask", "reads"),
    ("antigravity", "default", "reads"),
    ("pi", "unasked", "all"),
    ("omp", "always-ask", "reads"),
];

#[derive(Clone, Copy)]
enum Outcome {
    Answer,
    Wider,
}

// In CHILDREN order. Each row gives the least permission for ordinary children
// and the permission to try for Pi, including the two parents that cannot grant it.
use Outcome::{Answer, Wider};
#[rustfmt::skip]
const PARENTS: [(&str, &str, &str, [Outcome; 6]); 6] = [
    ("codex",       "read-only",  "full",              [Answer, Answer, Answer, Answer, Answer, Answer]),
    ("claude",      "default",    "bypassPermissions", [Answer, Answer, Answer, Answer, Answer, Answer]),
    ("opencode",    "ask",        "ask",               [Answer, Answer, Answer, Answer, Wider,  Answer]),
    ("antigravity", "default",    "accept-edits",      [Answer, Answer, Answer, Answer, Wider,  Answer]),
    ("pi",          "unasked",    "unasked",           [Answer, Answer, Answer, Answer, Answer, Answer]),
    ("omp",         "always-ask", "yolo",              [Answer, Answer, Answer, Answer, Answer, Answer]),
];

fn fixture() -> Chat {
    let mut chat = Chat::new();
    chat.without_installed_tools();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../harness/fixtures");
    let quote = |p: &Path| devbox_core::sh_quote(p.to_str().expect("fixture path"));
    let ready = quote(&chat.daemon.home.path().join("ready"));
    for (profile, ..) in CHILDREN {
        let dir = chat.daemon.home.path().join(profile);
        fs::create_dir(&dir).expect("tool folder");
        // The default ACP fixture predates delegation in Antigravity.
        let setup = if profile == "antigravity" {
            json!({"words":true, "version":"1.6.4"})
        } else {
            json!({"words":true})
        };
        fs::write(dir.join("fake.json"), setup.to_string()).expect("script");
        let home = quote(&dir);
        let program = if profile == "antigravity" {
            "agy"
        } else {
            profile
        };
        let (env, command) = match profile {
            "antigravity" | "opencode" => (
                String::new(),
                format!(
                    "{} --as {profile} --dir {home}",
                    quote(&fixtures.join("acp/fake-acp.py"))
                ),
            ),
            _ => {
                let key = match profile {
                    "codex" => "CODEX_HOME",
                    "claude" => "CLAUDE_CONFIG_DIR",
                    _ => "PI_CODING_AGENT_DIR",
                };
                let script = quote(&fixtures.join(format!("{profile}/fake-{profile}.py")));
                (format!("export {key}={home}\n"), script)
            }
        };
        chat.fake(
            program,
            &format!("#!/bin/sh\nexport DEVBOX_FAKE_TURN_READY={ready}\n{env}exec python3 -B {command} \"$@\"\n"),
        );
    }
    chat.daemon.launch();
    chat
}

// Without an unlocked fixture store child_status must withhold the answer.
async fn unlock(chat: &Chat) {
    let app = Client::connect(&chat.daemon.socket, ClientKind::App, &chat.daemon.instance)
        .await
        .expect("fixture app");
    let key = [7; 32];
    app.raw_call(
        "secrets.bootstrap",
        Bootstrap {
            key_id: Key::from_bytes(key).id(),
            blob: b"fixture".to_vec(),
        },
        None,
    )
    .await
    .expect("bootstrap");
    app.raw_call("secrets.unlock", Unlock { key: key.to_vec() }, None)
        .await
        .expect("unlock");
}

async fn answer(client: &Client, id: &str) -> String {
    state(client, id, "idle").await;
    let rows = items(client, id).await;
    of_kind(&rows, "answer").last().expect("answer")["text"]
        .as_str()
        .expect("text")
        .to_owned()
}

// Calls and turn notifications travel over different pipes. Let the fake model
// make its one call only once the daemon has seen the start of this turn.
async fn result(client: &Client, id: &str, ready: &Path, approval: Option<&str>) -> String {
    conversation_when(client, id, |read| read["turn"].is_object()).await;
    fs::write(ready, "").expect("release call");
    // In always-ask mode omp shows a card when the title includes arguments.
    if let Some(name) = approval {
        use support::shown::{card, response};
        let shown = card(client, id).await;
        assert!(shown["body"]["ask"].to_string().contains(name), "{shown}");
        call(client, "agents.respond", response(id, &shown, "allowOnce")).await;
    }
    let text = answer(client, id).await;
    fs::remove_file(ready).expect("reset for next turn");
    text
}

async fn ask(
    ready: &Path,
    client: &Client,
    id: &str,
    mode: &str,
    name: &str,
    args: Value,
) -> String {
    let prompt = format!("call: {name} {args}");
    let args = submission(
        id,
        &uuid::Uuid::new_v4().simple().to_string(),
        text(&prompt),
        "send",
    );
    call(client, "agents.submit", args).await;
    let tool = format!("devbox_{name}");
    result(
        client,
        id,
        ready,
        (mode == "always-ask").then_some(tool.as_str()),
    )
    .await
}

// A tool with a session worker can still have its delegation server listed
// as running work. Confirm the exact set reported by this fixture daemon.
async fn close_parent(client: &Client, id: &str) {
    let request = json!({"id":id,"stopRunning":false});
    match client.raw_call("agents.close", request, None).await {
        Ok(_) => (),
        Err(ClientError::Rpc { code, detail, .. }) if code == "agents.work_running" => {
            let detail = json!(detail);
            assert_eq!(detail["turn"], false);
            let yes = json!({"id":id,"stopRunning":true,"confirmed":detail["state"]});
            call(client, "agents.close", yes).await;
        }
        other => panic!("close parent: {other:?}"),
    }
}

#[tokio::test]
async fn every_parent_and_child() {
    let chat = fixture();
    unlock(&chat).await;
    let ready = chat.daemon.home.path().join("ready");
    let client = chat.daemon.client().await;
    for (profile, ..) in CHILDREN {
        call(
            &client,
            "agents.capabilities",
            json!({"profile":profile,"fresh":true}),
        )
        .await;
    }
    for (parent, ordinary, pi, outcomes) in PARENTS {
        for ((child, permission, step), outcome) in CHILDREN.into_iter().zip(outcomes) {
            let pair = format!("{parent} to {child}");
            eprintln!("{pair}");
            let mode = if child == "pi" { pi } else { ordinary };
            let target = json!({"kind":"directory","path":chat.folder,"projectId":null});
            let mut req = request(target, parent, "call: list_targets {}");
            req["settings"] = json!({"permission":mode});
            req["delegation"] = json!([{
                "name":"worker","profile":child,"settings":{"permission":permission},
                "place":{"kind":"folder","path":chat.folder},"shared":true,"confirm":true,"step":step
            }]);
            if matches!(outcome, Wider) {
                let (code, detail) = refused(&client, "agents.start", req).await;
                assert_eq!(code, "agents.pair_invalid");
                assert_eq!(detail["why"], "wider", "{detail}");
                continue;
            }
            let id = start(&client, req).await;
            let list = result(&client, &id, &ready, None).await;
            let list: Value = serde_json::from_str(list.strip_prefix("결과: ").expect("result"))
                .expect("targets");
            let first = &list["targets"][0];
            assert_eq!(first["available"], true, "{list}");
            let args =
                json!({"target":first["target"].as_str().expect("target"),"instruction":pair});
            let started = ask(&ready, &client, &id, mode, "start_child", args).await;
            assert!(started.contains("Started child-1"), "{started}");
            let children = call(&client, "agents.children", json!({"id":id})).await;
            let worker = children["children"][0]["task"].as_str().expect("child");
            assert_eq!(get(&client, worker).await["profile"], child);
            let reply = answer(&client, worker).await;
            assert!(
                reply.starts_with("echo: ") && reply.ends_with(&pair),
                "{reply}"
            );
            let status = ask(
                &ready,
                &client,
                &id,
                mode,
                "child_status",
                json!({"child":"child-1"}),
            )
            .await;
            assert!(
                status.contains(": finished")
                    && status.contains(&format!("\n{reply}\n</child_answer_")),
                "{status}"
            );
            ends(&client, "agents.close", worker, false).await;
            close_parent(&client, &id).await;
        }
    }
}
