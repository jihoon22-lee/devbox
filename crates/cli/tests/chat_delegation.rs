//! Only an app connection can inspect or change a conversation's delegation.
#[path = "chat_delegation/again.rs"]
mod again;
#[path = "mcp_cases/support.rs"]
mod mcp_support;
#[path = "chat_delegation/pairs.rs"]
mod pairs;
mod support;
#[path = "chat_delegation/workflow.rs"]
mod workflow;

use devbox_cli::client::Client;
use devbox_protocol::message::ClientKind;
use serde_json::json;
use support::chat::*;

#[tokio::test]
async fn a_shell_can_neither_switch_it_on_nor_reach_a_child() {
    let mut chat = Chat::new();
    chat.daemon.write_config(&format!(
        "[mcp]\nwrite=true\n{}",
        profile("synth", &chat.script)
    ));
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    let parent = chat.start(&client, "parent").await;
    state(&client, &parent, "idle").await;
    let child = chat.start(&client, "child").await;
    state(&client, &child, "idle").await;
    drop(client);
    let app = chat.delegated(&parent, &[&child]).await;
    let query = json!({"id":parent});
    let delegation = call(&app, "agents.delegation", query.clone()).await;
    assert_eq!(delegation["used"], 1);
    let conversation = call(&app, "agents.conversation", json!({"id":child})).await;
    assert_eq!(conversation["delegatedBy"]["id"], parent);
    assert_eq!(
        call(&app, "agents.conversation", query.clone()).await["delegates"],
        true
    );
    let mut start = chat.request("denied");
    start["delegation"] = json!([]);
    let before = chat.received();
    for kind in [ClientKind::Cli, ClientKind::Mcp] {
        let client = Client::connect(&chat.daemon.socket, kind, &chat.daemon.instance)
            .await
            .expect("client");
        for (method, args) in [
            ("agents.start", start.clone()),
            ("agents.delegation", query.clone()),
            (
                "agents.set_delegation",
                json!({"id":parent,"generation":1,"version":1,"enabled":false,"pairs":[]}),
            ),
            ("agents.folder_workers", json!({"path":chat.folder})),
        ] {
            assert_eq!(refused(&client, method, args).await.0, "method_not_found");
        }
        let create = json!({
            "title":"child","profile":"synth","projectId":"p","baseBranch":null,
            "worktree":false,"prompt":"test","delegation":[]
        });
        assert_eq!(
            refused(&client, "agents.create", create).await.0,
            "invalid_params"
        );
        for (method, args) in [
            ("agents.send", json!({"id":child,"text":"denied"})),
            ("agents.resume", json!({"id":child})),
        ] {
            assert_eq!(refused(&client, method, args).await.0, "agents.chat_task");
        }
    }
    let mut mcp = mcp_support::Mcp::start(&chat.daemon);
    let reply = mcp.tool("devbox_agent_send", json!({"id":child,"text":"denied"}));
    assert_eq!(reply["result"]["isError"], true);
    assert!(
        reply["result"]["content"][0]["text"]
            .as_str()
            .expect("error")
            .contains("대화로 실행하는 작업이라 보내지 않았습니다")
    );
    mcp.finish();
    assert_eq!(chat.received(), before);
}

use serde_json::Value;
use std::{fs, path::PathBuf};
use support::settings::{conversation, conversation_when};

struct Family {
    chat: Chat,
    app: Client,
    parent: String,
    child: String,
    script: PathBuf,
    waiting: Option<String>,
}

fn open_turn(approval: bool, deaf: bool) -> Value {
    let mut actions = vec![accepted(), turn_started()];
    if approval {
        let body = json!({"kind":"request","id":"r","ask":{"type":"permission","action":"command","subject":"build"},
            "answers":["allowOnce","refuse","refuseAndStop"],"complete":true,"state":{"type":"open"}});
        actions.push(event(
            "item",
            json!({"key":"r","turn":"$turn","open":true,"body":body}),
        ));
    }
    let mut script = vec![json!({"on":"instruct","do":actions})];
    if deaf {
        script.push(json!({"on":"interrupt","do":[]}));
    }
    Value::Array(script)
}

fn interrupted(script: &std::path::Path) -> usize {
    received(script)
        .iter()
        .filter(|line| line["command"]["type"] == "interrupt")
        .count()
}

async fn family(second: bool, deaf: bool) -> Family {
    let mut chat = Chat::new();
    let script = chat.folder.join("worker.json");
    let waiting = chat.folder.join("waiting.json");
    fs::write(&script, open_turn(false, deaf).to_string()).expect("worker");
    fs::write(&waiting, open_turn(true, false).to_string()).expect("permission");
    chat.write_script(open_turn(false, false));
    let profiles = profile("synth", &chat.script)
        + &profile("worker", &script)
        + &profile("waiting", &waiting);
    chat.daemon.write_config(&profiles);
    chat.daemon.launch();
    let app = chat.daemon.client().await;
    let parent = chat.start(&app, "parent").await;
    let target = json!({"kind":"directory","path":chat.folder,"projectId":null});
    let child = start(&app, request(target.clone(), "worker", "child")).await;
    let waiting = if second {
        let id = start(&app, request(target, "waiting", "approval")).await;
        state(&app, &id, "waiting").await;
        Some(id)
    } else {
        None
    };
    for id in [&parent, &child] {
        conversation_when(&app, id, |c| !c["turn"].is_null()).await;
    }
    drop(app);
    let mut ids = vec![child.as_str()];
    ids.extend(waiting.as_deref());
    let app = chat.delegated(&parent, &ids).await;
    Family {
        chat,
        app,
        parent,
        child,
        script,
        waiting,
    }
}

fn stop(id: &str) -> Value {
    json!({"id":id,"generation":1,"what":{"type":"everything"}})
}

async fn stopped(client: &Client, id: &str) {
    state(client, id, "idle").await;
    let rows = items(client, id).await;
    assert!(rows.iter().any(|row| row["body"]["code"] == "turnStopped"));
    assert!(
        rows.iter()
            .all(|row| row["body"]["state"]["type"] != "open")
    );
}

#[tokio::test]
async fn stopping_a_parent_reaches_every_child() {
    let f = family(true, false).await;
    let turn = conversation(&f.app, &f.parent).await["turn"]["id"].clone();
    let ask = json!({"id":f.parent,"generation":1,"what":{"type":"turn","turn":turn}});
    call(&f.app, "agents.interrupt", ask).await;
    let other = f.waiting.as_deref().expect("waiting");
    for id in [&f.parent, &f.child, other] {
        stopped(&f.app, id).await;
    }
    assert_eq!(interrupted(&f.script), 1);
    let waiting = f.chat.folder.join("waiting.json");
    assert_eq!(interrupted(&waiting), 1);
    assert!(
        received(&waiting)
            .iter()
            .all(|row| row["command"]["type"] != "answer")
    );
    assert!(
        f.chat
            .query("SELECT task FROM agents_children WHERE halt_ms IS NOT NULL")
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn a_stop_survives_the_daemon() {
    crash_after_stop(false).await;
}

#[tokio::test]
async fn a_direct_child_stop_survives_the_daemon() {
    crash_after_stop(true).await;
}

async fn crash_after_stop(direct: bool) {
    let mut f = family(direct, false).await;
    let target = if direct { &f.child } else { &f.parent };
    drop(f.app);
    f.chat.terminate(PATIENCE).await;
    f.chat
        .daemon
        .extra_env
        .push(("DEVBOX_TEST_FAULT".into(), "stop.stored".into()));
    f.chat.daemon.launch();
    let app = f.chat.daemon.client().await;
    let _ = app.raw_call("agents.interrupt", stop(target), None).await;
    drop(app);
    f.chat.dies().await;
    assert_eq!(interrupted(&f.script), 0);
    assert_eq!(interrupted(&f.chat.script), 0);
    f.chat.relaunch();
    let app = f.chat.daemon.client().await;
    if direct {
        state(&app, &f.parent, "running").await;
        state(&app, f.waiting.as_deref().expect("sibling"), "waiting").await;
        assert_eq!(interrupted(&f.chat.script), 0);
        assert_eq!(interrupted(&f.chat.folder.join("waiting.json")), 0);
    } else {
        stopped(&app, &f.parent).await;
        assert_eq!(interrupted(&f.chat.script), 1);
    }
    stopped(&app, &f.child).await;
    assert_eq!(interrupted(&f.script), 1);
}

#[tokio::test]
async fn a_stop_waits_for_a_process_out_of_reach() {
    let mut f = family(false, false).await;
    drop(f.app);
    f.chat.terminate(PATIENCE).await;
    // This daemon recognizes the original tool even without its current profile.
    // A newer version of the saved adapter really is out of reach.
    let row = format!("WHERE id='{}'", f.child);
    let version: u32 = f
        .chat
        .query(&format!(
            "SELECT CAST(json_extract(adapter,'$.version') AS TEXT) FROM agents_chats {row}"
        ))
        .await[0]
        .parse()
        .expect("saved version");
    let set_version =
        |v: u32| format!("UPDATE agents_chats SET adapter=json_set(adapter,'$.version',{v}) {row}");
    f.chat.execute(&set_version(version + 1)).await;
    f.chat.relaunch();
    let app = f.chat.daemon.client().await;
    conversation_when(&app, &f.child, |c| c["process"] == "unknown").await;
    call(&app, "agents.interrupt", stop(&f.parent)).await;
    conversation_when(&app, &f.child, |c| !c["stopping"].is_null()).await;
    assert_eq!(
        f.chat
            .query("SELECT task FROM agents_children WHERE halt_ms IS NOT NULL")
            .await,
        std::slice::from_ref(&f.child)
    );
    assert_eq!(interrupted(&f.script), 0);
    drop(app);
    f.chat.terminate(PATIENCE).await;
    f.chat.execute(&set_version(version)).await;
    f.chat.relaunch();
    let app = f.chat.daemon.client().await;
    stopped(&app, &f.child).await;
    assert_eq!(interrupted(&f.script), 1);
}

#[tokio::test]
async fn a_missing_profile_does_not_prevent_a_stop_on_the_original_tool() {
    let mut f = family(false, false).await;
    drop(f.app);
    f.chat.terminate(PATIENCE).await;
    f.chat
        .daemon
        .write_config(&profile("synth", &f.chat.script));
    f.chat.relaunch();
    let app = f.chat.daemon.client().await;
    call(&app, "agents.interrupt", stop(&f.parent)).await;
    stopped(&app, &f.child).await;
    assert_eq!(interrupted(&f.script), 1);
}

#[tokio::test]
async fn a_deaf_child_stays_stopping() {
    let f = family(false, true).await;
    call(&f.app, "agents.interrupt", stop(&f.parent)).await;
    until("interrupt arrived", || interrupted(&f.script) > 0).await;
    let c = conversation(&f.app, &f.child).await;
    assert!(!c["stopping"].is_null() && c["interrupting"] == true);
    assert_eq!(
        f.chat
            .query("SELECT task FROM agents_children WHERE halt_ms IS NOT NULL")
            .await,
        std::slice::from_ref(&f.child)
    );
    let sql = format!(
        "SELECT CAST(json_extract(body,'$.sentWrite') AS TEXT) FROM agents_chats WHERE id='{}'",
        f.child
    );
    let before = f.chat.query(&sql).await;
    call(&f.app, "agents.interrupt", stop(&f.parent)).await;
    // A no-op on the same actor waits behind Halt. Check even writes still in transit.
    let fence = json!({"id":f.child,"generation":1,"what":{"type":"work","work":"absent"}});
    call(&f.app, "agents.interrupt", fence).await;
    assert_eq!(f.chat.query(&sql).await, before);
    assert_eq!(interrupted(&f.script), 1);
}

#[tokio::test]
async fn closing_a_tab_and_switching_off_stop_nothing() {
    let f = family(false, false).await;
    let pid = || f.chat.processes(f.script.to_str().expect("path"));
    let pids = pid();
    assert!(!pids.is_empty());
    let before = conversation(&f.app, &f.child).await;
    drop(f.app);
    let client = f.chat.daemon.client().await;
    call(
        &client,
        "agents.set_delegation",
        json!({"id":f.parent,"generation":1,"version":1,"enabled":false,"pairs":[]}),
    )
    .await;
    assert_eq!(pid(), pids);
    assert_eq!(
        conversation(&client, &f.child).await["turn"],
        before["turn"]
    );
    assert_eq!(interrupted(&f.script), 0);
}

#[tokio::test]
async fn steering_the_parent_stops_nothing() {
    let f = family(false, false).await;
    let before = conversation(&f.app, &f.child).await;
    let turn = conversation(&f.app, &f.parent).await["turn"]["id"]
        .as_str()
        .expect("turn")
        .to_owned();
    submit(&f.app, &f.parent, "steer", &format!("steer:{turn}")).await;
    until("steered", || {
        f.chat
            .received()
            .iter()
            .any(|line| line["command"]["type"] == "steer")
    })
    .await;
    assert_eq!(interrupted(&f.script), 0);
    assert_eq!(conversation(&f.app, &f.child).await["turn"], before["turn"]);
}

#[tokio::test]
async fn children_and_result_are_for_the_app() {
    let family = family(false, false).await;
    let daemon = &family.chat.daemon;
    let calls = [
        ("agents.children", json!({"id":family.parent})),
        (
            "agents.child_result",
            json!({"id":family.parent,"number":1}),
        ),
        ("agents.news_taken", json!({"id":family.parent,"news":[1]})),
    ];
    for kind in [ClientKind::Cli, ClientKind::Mcp] {
        let client = Client::connect(&daemon.socket, kind, &daemon.instance)
            .await
            .expect("client");
        for (method, params) in &calls {
            assert_eq!(
                refused(&client, method, params.clone()).await.0,
                "method_not_found"
            );
        }
    }
    let list = call(&family.app, calls[0].0, calls[0].1.clone()).await;
    assert_eq!(list["children"][0]["task"], family.child);
    let result = call(&family.app, calls[1].0, calls[1].1.clone()).await;
    assert!(result["text"].is_null());
    call(&family.app, calls[2].0, calls[2].1.clone()).await;
}

#[tokio::test]
async fn the_stop_deadline_survives_a_crash_before_a_turnless_refusal() {
    let mut chat = Chat::new();
    let script = chat.folder.join("worker.json");
    let body = json!({"kind":"request","id":"r","ask":{"type":"permission","action":"command","subject":"build"},
        "answers":["allowOnce","refuse"],"complete":true,"state":{"type":"open"}});
    let question = event(
        "item",
        json!({"key":"r","turn":null,"open":true,"body":body}),
    );
    let finished = event("finished", json!({"instruction":"$id"}));
    let worker = json!([{"on":"instruct","do":[finished,question]}, {"on":"answer","do":[]}]);
    fs::write(&script, worker.to_string()).expect("worker");
    chat.daemon
        .write_config(&(profile("synth", &chat.script) + &profile("worker", &script)));
    chat.daemon.launch();
    let app = chat.daemon.client().await;
    let parent = chat.start(&app, "parent").await;
    state(&app, &parent, "idle").await;
    let target = json!({"kind":"directory","path":chat.folder,"projectId":null});
    let child = start(&app, request(target, "worker", "child")).await;
    state(&app, &child, "waiting").await;
    drop(app);
    drop(chat.delegated(&parent, &[&child]).await);
    chat.terminate(PATIENCE).await;
    chat.daemon
        .extra_env
        .push(("DEVBOX_TEST_FAULT".into(), "stop.stored".into()));
    chat.daemon.launch();
    let app = chat.daemon.client().await;
    let _ = app.raw_call("agents.interrupt", stop(&child), None).await;
    drop(app);
    chat.dies().await;
    assert!(
        received(&script)
            .iter()
            .all(|line| line["command"]["type"] != "answer")
    );
    // The daemon was away longer than the grace period.
    assert_eq!(
        chat.query("SELECT task FROM agents_children WHERE halt_ms IS NOT NULL")
            .await,
        std::slice::from_ref(&child)
    );
    chat.execute("UPDATE agents_children SET halt_ms=halt_ms-31000")
        .await;
    chat.relaunch();
    let app = chat.daemon.client().await;
    conversation_when(&app, &child, |c| c["process"] == "off").await;
    state(&app, &child, "idle").await;
    assert!(received(&script).iter().any(|line| line["close"] == true));
    assert!(
        received(&script)
            .iter()
            .all(|line| line["command"]["type"] != "answer"
                || line["command"]["answer"]["choice"] == "refuse")
    );
    assert!(
        items(&app, &child)
            .await
            .iter()
            .any(|row| row["body"]["state"]["type"] == "gone")
    );
    assert!(
        chat.query("SELECT task FROM agents_children WHERE halt_ms IS NOT NULL")
            .await
            .is_empty()
    );
    fs::write(&script, "[]").expect("ordinary next instruction");
    submit(&app, &child, "new", "send").await;
    until("new tool received the instruction", || {
        instructs(&received(&script)) == 2
    })
    .await;
    let after = conversation(&app, &child).await;
    assert_eq!(after["generation"], 2);
    assert_eq!(after["process"], "on");
}
