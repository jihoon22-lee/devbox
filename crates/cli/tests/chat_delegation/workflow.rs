//! Real daemon, agent hosts and a delegation call. The two scripted tools
//! have separate logs, so a receipt cannot stand in for a delivered prompt.
use crate::support::{
    chat::*,
    settings::{conversation_when, lift},
};
use devbox_cli::client::Client;
use devbox_protocol::message::ClientKind;
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::time::{sleep, timeout};
use uuid::Uuid;

const INITIAL: &str = r#"call: start_child {"target":"t1","instruction":"inspect the fixture"}"#;
const FIXED: &str = "Review the pending change";
const PRIVATE: &str = "Worker result stays in this window";

struct Pair {
    chat: Chat,
    app: Client,
    parent: String,
    child: String,
    gate: PathBuf,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_millis()
        .try_into()
        .expect("milliseconds")
}

impl Pair {
    async fn open() -> Self {
        let mut chat = Chat::new();
        chat.without_installed_tools();
        chat.write_script(json!([{"on":"words","child":true,"sync":true,"items":true}]));
        let gate = chat.daemon.home.path().join("release");
        let script = chat.daemon.home.path().join("worker.json");
        let mut actions = held_turn(&gate);
        actions.push(event(
            "item",
            json!({"key":"$turn-answer","turn":"$turn","open":false,
            "body":{"kind":"answer","text":PRIVATE,"questions":[]}}),
        ));
        // The host may repeat a terminal notification. It still has one result.
        actions.extend([turn_ended(), turn_ended()]);
        // A delegated host must report the agreed permission before Opened.
        // The two lines can be committed separately, even on a local socket.
        let worker = json!([
            {"on":"words","child":true,"sync":true},
            {"on":"instruct","do":actions}
        ]);
        fs::write(&script, worker.to_string()).expect("worker");
        let profiles = profile("synth", &chat.script) + &profile("worker", &script);
        chat.daemon.write_config(&profiles);
        chat.daemon.launch();
        let app = chat.daemon.client().await;
        let project_id = project(&chat, &app, &[]).await;
        let target = json!({"kind":"project","projectId":project_id});
        let mut params = request(target, "synth", INITIAL);
        // As in chat_delegation_tools, both profiles run the local Python fixture.
        params["settings"] = json!({"permission":"wide"});
        params["delegation"] = json!([{
            "name":"worker","profile":"worker","settings":{"permission":"narrow"},
            "place":{"kind":"folder","path":chat.folder},"shared":true,"confirm":true,"step":"all"
        }]);
        let parent = start(&app, params).await;
        let rows = items_when(&app, &parent, |rows| !of_kind(rows, "answer").is_empty()).await;
        assert!(
            of_kind(&rows, "answer")[0]["text"]
                .as_str()
                .expect("reply")
                .contains("Started child-1"),
            "{rows:?}"
        );
        state(&app, &parent, "idle").await;
        let children = call(&app, "agents.children", json!({"id":parent})).await;
        let child = children["children"][0]["task"]
            .as_str()
            .expect("child")
            .to_owned();
        conversation_when(&app, &child, |c| c["turn"].is_object()).await;
        assert_eq!(chat.told(), [INITIAL]);
        Self {
            chat,
            app,
            parent,
            child,
            gate,
        }
    }

    fn proposal(&self) -> Value {
        json!({"id":Uuid::new_v4().to_string(),"maxCalls":1,"allowTransfer":false,
            "expiresMs":now_ms()+120_000,"notBeforeMs":null,
            "scope":{"type":"task","task":self.parent,"instruction":FIXED,
                "trigger":{"type":"delegation","child":self.child}}})
    }

    async fn review(&self) -> Value {
        let request = self.proposal();
        let preview = call(&self.app, "workflows.automation_preview", request.clone()).await;
        assert_eq!(preview["observation"]["point"], 0);
        assert_eq!(preview["request"], request);
        json!({"request":request,"expect":preview["expect"]})
    }

    async fn grant(&self, approval: &Value) -> Value {
        call(&self.app, "workflows.grant", approval.clone()).await
    }

    async fn grants(&self) -> Value {
        call(&self.app, "workflows.grants", json!({"task":self.parent})).await["items"].clone()
    }

    async fn until_settled(&self, approval: &Value) -> Value {
        timeout(PATIENCE, async {
            loop {
                let grants = self.grants().await;
                let [current] = grants.as_array().expect("grants").as_slice() else {
                    panic!("expected exactly one grant: {grants}");
                };
                assert_eq!(current["id"], approval["request"]["id"]);
                if current["phase"] != "armed" && current["deliveries"][0]["state"] != "running" {
                    return current.clone();
                }
                sleep(Duration::from_millis(80)).await;
            }
        })
        .await
        .expect("grant receipt deadline")
    }

    async fn result(&self) -> i64 {
        let rows = items_when(&self.app, &self.child, |rows| {
            !of_kind(rows, "answer").is_empty()
        })
        .await;
        assert_eq!(of_kind(&rows, "answer")[0]["text"], PRIVATE);
        state(&self.app, &self.child, "idle").await;
        let children = call(&self.app, "agents.children", json!({"id":self.parent})).await;
        let [news] = children["news"].as_array().expect("child news").as_slice() else {
            panic!("expected a single receipt: {children}");
        };
        assert_eq!(news["task"], self.child);
        assert_eq!(news["what"], "finished");
        news["id"].as_i64().expect("news id")
    }
}

#[tokio::test]
async fn a_real_delegated_result_releases_only_one_reviewed_parent_instruction() {
    let pair = Pair::open().await;
    let approval = pair.review().await;
    for kind in [ClientKind::Cli, ClientKind::Mcp] {
        let daemon = &pair.chat.daemon;
        let client = Client::connect(&daemon.socket, kind, &daemon.instance)
            .await
            .expect("non-app");
        for (method, params) in [
            ("workflows.automation_preview", approval["request"].clone()),
            ("workflows.grant", approval.clone()),
        ] {
            assert_eq!(refused(&client, method, params).await.0, "method_not_found");
        }
    }
    let mut changed = approval.clone();
    changed["request"]["scope"]["instruction"] = json!("different instruction");
    assert_eq!(
        refused(&pair.app, "workflows.grant", changed).await.0,
        "workflows.changed"
    );
    let mut expired = approval.clone();
    expired["request"]["expiresMs"] = json!(now_ms() - 1);
    assert_eq!(
        refused(&pair.app, "workflows.grant", expired).await.0,
        "workflows.invalid_input"
    );
    assert_eq!(pair.grants().await, json!([]));
    let armed = pair.grant(&approval).await;
    assert_eq!(armed["phase"], "armed");
    assert_eq!(pair.grant(&approval).await, armed);
    let bypass = json!({"id":armed["runId"],"expect":1,"step":"follow","approve":true});
    assert_eq!(
        refused(&pair.app, "workflows.confirm", bypass).await.0,
        "workflows.not_ready"
    );
    assert_eq!(pair.chat.told(), [INITIAL]);
    lift(&pair.gate);
    let news = pair.result().await;
    let receipt = pair.until_settled(&approval).await;
    assert_eq!(receipt["phase"], "consumed", "{receipt}");
    assert_eq!(receipt["used"], 1);
    let [delivery] = receipt["deliveries"]
        .as_array()
        .expect("deliveries")
        .as_slice()
    else {
        panic!("expected a single dispatch: {receipt}");
    };
    assert_eq!(delivery["state"], "success");
    assert_eq!(
        delivery["cause"],
        devbox_agents::workflow::news_cause(&pair.parent, &pair.child, news)
    );
    let run = call(&pair.app, "workflows.run", json!({"id":armed["runId"]})).await;
    assert_eq!(run["state"], "completed");
    assert_eq!(run["steps"][0]["task"], pair.parent);
    assert_eq!(run["steps"][0]["requestId"], delivery["requestId"]);
    let received = pair.chat.received();
    let last = received
        .iter()
        .rev()
        .map(|r| &r["command"])
        .find(|c| c["type"] == "instruct")
        .expect("actual tool instruction");
    assert_eq!(last["id"], delivery["requestId"]);
    assert_eq!(pair.grant(&approval).await, receipt);
    assert_eq!(pair.chat.told(), [INITIAL, FIXED]);
}

#[tokio::test]
async fn a_user_instruction_invalidates_the_old_target_before_the_child_finishes() {
    let pair = Pair::open().await;
    let approval = pair.review().await;
    let stale = pair.review().await;
    let armed = pair.grant(&approval).await;
    assert_eq!(armed["phase"], "armed");
    submit(&pair.app, &pair.parent, "manual", "send").await;
    items_when(&pair.app, &pair.parent, |rows| {
        of_kind(rows, "answer").len() == 2
    })
    .await;
    state(&pair.app, &pair.parent, "idle").await;
    lift(&pair.gate);
    pair.result().await;
    let held = pair.until_settled(&approval).await;
    assert_eq!(held["phase"], "held", "{held}");
    assert_eq!(held["reason"], "targetChanged");
    assert_eq!(held["used"], 0);
    assert_eq!(held["deliveries"], json!([]));
    assert_eq!(
        refused(&pair.app, "workflows.grant", stale).await.0,
        "workflows.changed"
    );
    assert_eq!(pair.grant(&approval).await, held);
    assert_eq!(pair.chat.told(), [INITIAL, "manual"]);
}

#[tokio::test]
async fn an_armed_grant_stays_held_when_the_owned_host_finishes_across_restart() {
    let mut pair = Pair::open().await;
    let approval = pair.review().await;
    let armed = pair.grant(&approval).await;
    assert_eq!(armed["phase"], "armed");
    drop(pair.app);
    pair.chat.terminate(PATIENCE).await;
    lift(&pair.gate);
    pair.chat.relaunch();
    pair.app = pair.chat.daemon.client().await;
    pair.result().await;
    let held = pair.until_settled(&approval).await;
    assert_eq!(held["phase"], "held", "{held}");
    assert_eq!(held["reason"], "restarted");
    assert_eq!(held["used"], 0);
    assert_eq!(held["deliveries"], json!([]));
    assert_eq!(pair.grant(&approval).await, held);
    assert_eq!(pair.chat.told(), [INITIAL]);
}
