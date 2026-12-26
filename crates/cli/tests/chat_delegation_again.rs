//! Idle tools, with real conversations bound to the same delegation line.
mod support;

use serde_json::json;
use std::{path::PathBuf, time::Duration};
use support::{chat::*, settings::*};

fn resting() -> (Chat, PathBuf) {
    let mut chat = Chat::new();
    let gate = chat.daemon.home.path().join("release");
    let mut profiles = profile("synth", &chat.script);
    for name in ["parent", "busy", "second"] {
        let script = chat.daemon.home.path().join(format!("{name}.json"));
        let rules = if name != "parent" {
            held(&gate, 1)
        } else {
            json!([])
        };
        std::fs::write(&script, rules.to_string()).expect("script");
        profiles += &profile(name, &script);
    }
    chat.daemon.write_config(&profiles);
    chat.daemon.launch();
    // Start the one-second clock with the daemon that knows the relationships.
    chat.daemon
        .extra_env
        .push(("DEVBOX_TEST_IDLE_MS".into(), "1000".into()));
    (chat, gate)
}

#[tokio::test]
async fn a_sleeping_child_opens_again_with_a_seat() {
    let (mut chat, gate) = resting();
    let client = chat.daemon.client().await;
    let target = json!({"kind":"directory","path":chat.folder,"projectId":null});
    let p = start(&client, request(target.clone(), "parent", "parent")).await;
    let a = chat.start(&client, "first").await;
    state(&client, &a, "idle").await;
    let b = start(&client, request(target.clone(), "busy", "one")).await;
    let c = start(&client, request(target, "second", "two")).await;
    for id in [&b, &c] {
        conversation_when(&client, id, |r| !r["turn"].is_null()).await;
    }
    let client = chat.delegated(&p, &[&a, &b, &c]).await;
    let off = task_when(&client, &a, |t| t["chat"]["process"] == "off").await;
    assert_eq!(off["chat"]["generation"], 1);
    let send = submission(&a, "again", text("again"), "send");
    for (method, params) in [
        ("agents.reopen", json!({"id":a, "generation":1})),
        ("agents.submit", send.clone()),
    ] {
        let (code, detail) = refused(&client, method, params).await;
        assert_eq!(code, "agents.seats_full");
        assert_eq!(detail["limit"], 2);
        assert_eq!(detail["running"].as_array().expect("running").len(), 2);
        assert_eq!(get(&client, &a).await["chat"], off["chat"]);
    }
    assert!(!chat.rows().await.iter().any(|r| r.starts_with("again:")));
    lift(&gate);
    state(&client, &b, "idle").await;
    call(&client, "agents.submit", send).await;
    accepted_as(&chat, "again").await;
    let opened = opens(&chat);
    assert_eq!(opened.len(), 2);
    assert_eq!(opened[1]["conversation"]["id"], opened[0]["fresh"]);
    assert_eq!(chat.told(), ["first", "again"]);
}

#[tokio::test]
async fn a_child_changes_its_permission_with_the_generation() {
    let (mut chat, gate) = resting();
    let client = chat.daemon.client().await;
    let target = json!({"kind":"directory","path":chat.folder,"projectId":null});
    let p = start(&client, request(target.clone(), "parent", "parent")).await;
    let a = opened_with(&chat, &client, json!({"permission":"narrow"})).await;
    let b = start(&client, request(target.clone(), "busy", "one")).await;
    let c = start(&client, request(target, "second", "two")).await;
    for id in [&b, &c] {
        conversation_when(&client, id, |r| !r["turn"].is_null()).await;
    }
    let client = chat.delegated(&p, &[&a, &b, &c]).await;
    let wide = set("permission", json!("wide"));
    let yes = json!({"widen":true});
    let (code, _) = not_configured(&client, &a, wide.clone(), yes.clone()).await;
    assert_eq!(code, "agents.seats_full");
    lift(&gate);
    state(&client, &b, "idle").await;
    let changed = configure(&client, &a, wide, yes).await;
    assert_eq!(changed["generation"], 2);
    assert_eq!(changed["chosen"]["permission"], "wide");
    on_in(&client, &a, 2).await;
    assert_eq!(opens(&chat)[1]["settings"]["permission"], "wide");
}

#[tokio::test]
async fn a_refused_reopen_does_not_stop_confirmed_background_work() {
    let (mut chat, gate) = resting();
    chat.write_script(on(
        "instruct",
        vec![
            accepted(),
            turn_started(),
            json!({"spawn":["sleep","300"]}),
            turn_ended(),
            json!({"exit":0}),
        ],
    ));
    let client = chat.daemon.client().await;
    let target = json!({"kind":"directory","path":chat.folder,"projectId":null});
    let p = start(&client, request(target.clone(), "parent", "parent")).await;
    let a = chat.start(&client, "work").await;
    task_when(&client, &a, |t| {
        t["chat"]["process"] == "off" && t["chat"]["generation"] == 1
    })
    .await;
    let server = chat.spawned()[0];
    let b = start(&client, request(target.clone(), "busy", "one")).await;
    let c = start(&client, request(target, "second", "two")).await;
    for id in [&b, &c] {
        conversation_when(&client, id, |r| !r["turn"].is_null()).await;
    }
    let client = chat.delegated(&p, &[&a, &b, &c]).await;
    let yes = ending(&client, "agents.close", &a, true).await;
    let request = json!({"id":a,"generation":1,"stopRunning":true,"confirmed":yes["confirmed"]});
    assert!(support::hosts::alive(server));
    assert_eq!(
        refused(&client, "agents.reopen", request).await.0,
        "agents.seats_full"
    );
    assert!(support::hosts::alive(server));
    assert_eq!(get(&client, &a).await["chat"]["generation"], 1);
    lift(&gate);
    call(&client, "agents.close", yes).await;
    support::hosts::gone(server).await;
}

#[tokio::test]
async fn a_waiting_parent_is_not_put_to_sleep() {
    let (mut chat, gate) = resting();
    let client = chat.daemon.client().await;
    let target = json!({"kind":"directory","path":chat.folder,"projectId":null});
    let child = start(&client, request(target, "busy", "work")).await;
    conversation_when(&client, &child, |r| !r["turn"].is_null()).await;
    let parent = chat.start(&client, "parent").await;
    state(&client, &parent, "idle").await;
    let client = chat.delegated(&parent, &[&child]).await;
    let tools = || {
        let script = chat.daemon.home.path().join("busy.json");
        (
            chat.tools(),
            chat.processes(script.to_str().expect("script")),
        )
    };
    let before = tools();
    assert_eq!((before.0.len(), before.1.len()), (1, 1));
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(tools(), before);
    lift(&gate);
    for id in [&child, &parent] {
        task_when(&client, id, |t| t["chat"]["process"] == "off").await;
    }
}
