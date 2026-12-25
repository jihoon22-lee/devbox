//! The state and the settings of a conversation, with a real daemon and the scripted tool, which
//! takes the model with an instruction, the effort by itself and the permission by opening again.
//! What opens it again is in `chat_settings_reopen.rs`.

mod support;

use serde_json::{Value, json};
use std::time::Duration;
use support::{chat::*, settings::*};

fn models_told() -> Value {
    let model = |value: &str| {
        json!({"value":value,"label":value,"efforts":["low"],
        "isDefault":value == "small"})
    };
    json!([model("small"), model("large")])
}

/// An approval of the open turn.
fn approval(key: &str) -> Value {
    let ask = json!({"type":"permission","action":"command","subject":"rm x"});
    let body = json!({"kind":"request","id":key,"ask":ask,"answers":["allowOnce","refuse"],
        "complete":true,"state":{"type":"open"}});
    event(
        "item",
        json!({"key":key,"turn":"$turn","open":true,"body":body}),
    )
}

#[tokio::test]
async fn a_model_goes_with_the_next_instruction() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let mut turn = held_turn(&gate);
    turn.push(turn_ended());
    chat.write_script(json!([rule("instruct", turn)]));
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    submit(&client, &id, "one", "send").await;
    turn_open(&chat).await;
    let changed = configure(&client, &id, set("model", json!("m2")), json!({})).await;
    assert!(settled(&changed), "{changed}");
    assert_eq!(changed["chosen"]["model"], "m2");
    assert_eq!(changed["carried"], json!({}));
    assert_eq!(changed["applies"]["model"], "withInstruction");
    lift(&gate);
    state(&client, &id, "idle").await;
    let read = conversation(&client, &id).await;
    assert_eq!(read["reported"]["model"], "synthetic");
    submit(&client, &id, "two", "send").await;
    accepted_as(&chat, "two").await;
    assert_eq!(models(&chat), [Value::Null, json!("m2")]);
    let read = conversation(&client, &id).await;
    assert_eq!(read["carried"]["model"], "m2");
    assert_eq!(given(&chat), ["instruct", "instruct"]);
}

#[tokio::test]
async fn an_effort_is_confirmed_before_the_instruction() {
    let chat = Chat::launched();
    let answers = vec![json!({"sleep":500}), reported(json!({"effort":"high"}))];
    chat.write_script(json!([rule("set", answers)]));
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    let changed = configure(&client, &id, set("effort", json!("high")), json!({})).await;
    assert_eq!(pending(&changed), ("asked".into(), json!("high")));
    assert_eq!(changed["reported"]["effort"], Value::Null);
    let row = submit(&client, &id, "A", "queue").await;
    assert_eq!(row["state"], "queued");
    accepted_as(&chat, "A").await;
    let read = conversation(&client, &id).await;
    assert!(settled(&read), "{read}");
    assert_eq!(read["reported"]["effort"], "high");
    assert_eq!(given(&chat), ["set", "instruct"]);
    // It is not sent a second time.
    let received = chat.received();
    let instruct = received
        .iter()
        .find(|line| line["command"]["type"] == "instruct");
    let settings = &instruct.expect("instruct")["command"]["settings"];
    assert_eq!(settings["effort"], Value::Null);
}

#[tokio::test]
async fn quick_changes_end_with_the_last() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let first = vec![json!({"waitFor":gate}), reported(json!({"effort":"low"}))];
    let last = vec![json!({"sleep":500}), reported(json!({"effort":"high"}))];
    chat.write_script(json!([rule("set", first), rule("set", last)]));
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    for (value, state) in [("low", "asked"), ("medium", "waiting"), ("high", "waiting")] {
        let changed = configure(&client, &id, set("effort", json!(value)), json!({})).await;
        assert_eq!(pending(&changed), (state.into(), json!(value)));
    }
    submit(&client, &id, "S", "send").await;
    lift(&gate);
    accepted_as(&chat, "S").await;
    let read = conversation(&client, &id).await;
    assert!(settled(&read), "{read}");
    assert_eq!(read["reported"]["effort"], "high");
    assert_eq!(read["chosen"]["effort"], "high");
    assert_eq!(sets(&chat), ["low", "high"]);
    assert_eq!(given(&chat), ["set", "set", "instruct"]);
}

#[tokio::test]
async fn another_reported_value_is_not_a_refusal() {
    let chat = Chat::launched();
    let gate = chat.daemon.home.path().join("gate");
    let answers = vec![
        reported(json!({"effort":"high-2026"})),
        reported(json!({"model":"m2"})),
        json!({"waitFor":gate}),
        reported(json!({"effort":"high"})),
    ];
    chat.write_script(json!([rule("set", answers)]));
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    configure(&client, &id, set("effort", json!("high")), json!({})).await;
    submit(&client, &id, "A", "queue").await;
    let read = conversation_when(&client, &id, |read| read["reported"]["model"] == "m2").await;
    assert_eq!(read["reported"]["effort"], "high-2026");
    assert_eq!(pending(&read), ("asked".into(), json!("high")));
    assert_eq!(chat.rows().await, ["A:queued"]);
    lift(&gate);
    accepted_as(&chat, "A").await;
    assert!(settled(&conversation(&client, &id).await));
    assert_eq!(given(&chat), ["set", "instruct"]);
}

#[tokio::test]
async fn a_refused_value_holds_everything() {
    let chat = Chat::launched();
    let no = event(
        "settingRefused",
        json!({"key":"effort","message":"not with this model"}),
    );
    chat.write_script(json!([rule("set", vec![no])]));
    let client = chat.daemon.client().await;
    let id = opened_with(&chat, &client, json!({"effort":"low"})).await;
    configure(&client, &id, set("effort", json!("max")), json!({})).await;
    let read = conversation_when(&client, &id, |read| read["settingsVersion"] == 2).await;
    assert_eq!(pending(&read), ("refused".into(), json!("max")));
    assert_eq!(read["pending"][0]["message"], "not with this model");
    assert_eq!(read["chosen"]["effort"], "low");
    assert_eq!(read["queue"]["paused"], "setting");
    submit(&client, &id, "A", "queue").await;
    let typed = submit(&client, &id, "B", "send").await;
    assert_eq!(typed["state"], "queued");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(chat.rows().await, ["A:queued", "B:queued"]);
    assert_eq!(given(&chat), ["set"]);
    let read = configure(&client, &id, cancel("effort"), json!({})).await;
    assert!(settled(&read), "{read}");
    assert_eq!(read["chosen"]["effort"], "low");
    for instruction in ["A", "B"] {
        accepted_as(&chat, instruction).await;
    }
    assert_eq!(chat.told(), ["B", "A"]);
    assert_eq!(given(&chat), ["set", "instruct", "instruct"]);
    let read = conversation(&client, &id).await;
    assert_eq!(read["reported"]["effort"], "low");
    assert_eq!(read["queue"]["paused"], Value::Null);
}

#[tokio::test]
async fn two_windows_change_at_once() {
    let chat = Chat::launched();
    let (client, other) = (chat.daemon.client().await, chat.daemon.client().await);
    let id = chat.opened(&client).await;
    let first = configuration(&client, &id, set("model", json!("one")), json!({})).await;
    let second = configuration(&other, &id, set("model", json!("two")), json!({})).await;
    let (first, second) = tokio::join!(
        client.raw_call("agents.configure", first, None),
        other.raw_call("agents.configure", second, None),
    );
    let read = conversation(&client, &id).await;
    let (won, lost) = match (first, second) {
        (Ok(_), Err(lost)) => ("one", lost),
        (Err(lost), Ok(_)) => ("two", lost),
        other => panic!("{other:?}"),
    };
    assert!(
        format!("{lost:?}").contains("agents.settings_changed"),
        "{lost:?}"
    );
    assert_eq!(read["chosen"]["model"], won);
    assert_eq!(read["settingsVersion"], 1);
}

#[tokio::test]
async fn what_the_tool_tells_while_it_opens_counts() {
    let mut chat = Chat::launched();
    let features =
        json!({"steer":false,"compact":false,"slashText":true,"work":true,"images":true});
    let said = json!({"conversation":"$id","version":"1.0.0","replaced":false});
    chat.write_script(json!([
        rule(
            "open",
            vec![
                event("features", features.clone()),
                event("models", models_told()),
                event("opened", said)
            ]
        ),
        rule("instruct", vec![accepted(), turn_started()]),
    ]));
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    submit(&client, &id, "go", "send").await;
    turn_open(&chat).await;
    // Nothing else hinders a compaction of this one.
    let idle = chat.opened(&client).await;
    drop(client);
    for again in [false, true] {
        if again {
            chat.terminate(PATIENCE).await;
            chat.relaunch();
        }
        let client = chat.daemon.client().await;
        let read = on_in(&client, &id, 1).await;
        assert_eq!(read["features"], features);
        assert_eq!(read["models"], models_told());
        let turn = read["turn"]["id"].as_str().expect("turn").to_owned();
        let params = submission(&id, "S", text("S"), &format!("steer:{turn}"));
        let (code, _) = refused(&client, "agents.submit", params).await;
        assert_eq!(code, "agents.steer_unavailable");
        on_in(&client, &idle, 1).await;
        let params = json!({"id":idle,"generation":1});
        let (code, _) = refused(&client, "agents.compact", params).await;
        assert_eq!(code, "agents.compact_unavailable");
    }
}

#[tokio::test]
async fn the_size_stays_when_the_number_is_gone() {
    let chat = Chat::launched();
    let gates = ["one", "two"].map(|name| chat.daemon.home.path().join(name));
    let turn = vec![
        accepted(),
        turn_started(),
        event("context", json!({"used":170000,"size":200000})),
        json!({"waitFor":gates[0]}),
        event("context", json!({})),
        json!({"waitFor":gates[1]}),
        event("context", json!({"used":9000})),
        turn_ended(),
    ];
    chat.write_script(json!([rule("instruct", turn)]));
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    assert_eq!(conversation(&client, &id).await["context"], Value::Null);
    submit(&client, &id, "go", "send").await;
    for (used, gate) in [
        (json!(170000), Some(&gates[0])),
        (Value::Null, Some(&gates[1])),
        (json!(9000), None),
    ] {
        let expected = json!({"used":used,"size":200000});
        conversation_when(&client, &id, |read| read["context"] == expected).await;
        if let Some(gate) = gate {
            lift(gate);
        }
    }
}

#[tokio::test]
async fn open_requests_are_named_by_their_place() {
    let chat = Chat::launched();
    let turn = vec![accepted(), turn_started(), approval("r1"), approval("r2")];
    chat.write_script(json!([rule("instruct", turn)]));
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    submit(&client, &id, "go", "send").await;
    let two = |read: &Value| read["requests"].as_array().map(Vec::len) == Some(2);
    let read = conversation_when(&client, &id, two).await;
    let cards: Vec<_> = items(&client, &id)
        .await
        .into_iter()
        .filter(|item| item["body"]["kind"] == "request")
        .collect();
    assert_eq!(
        read["requests"],
        json!([cards[0]["position"], cards[1]["position"]])
    );
    let params = json!({"id":id,"generation":1,"request":"r1","shown":cards[0]["shown"],
        "answer":{"type":"choice","choice":"allowOnce"}});
    call(&client, "agents.respond", params).await;
    let read = conversation(&client, &id).await;
    assert_eq!(read["requests"], json!([cards[1]["position"]]));
}

#[tokio::test]
async fn a_set_without_an_answer_can_be_opened_again() {
    let chat = Chat::launched();
    chat.write_script(json!([rule("set", vec![])]));
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    configure(&client, &id, set("effort", json!("high")), json!({})).await;
    until("the tool has it", || given(&chat) == ["set"]).await;
    let params = json!({"id":id,"generation":1});
    let (code, _) = refused(&client, "agents.reopen", params.clone()).await;
    assert_eq!(code, "agents.chat_open");
    // As if thirty seconds had passed.
    chat.execute("UPDATE agents_chats SET body=json_set(body,'$.asked.atMs',0)")
        .await;
    call(&client, "agents.reopen", params).await;
    let read = on_in(&client, &id, 2).await;
    assert!(settled(&read), "{read}");
    assert_eq!(opens(&chat)[1]["settings"]["effort"], "high");
    assert_eq!(given(&chat), ["set"]);
}

#[tokio::test]
async fn a_conversation_that_cannot_be_read_says_only_that() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let id = opened_with(&chat, &client, json!({"effort":"low"})).await;
    let params = configuration(&client, &id, set("model", json!("m")), json!({})).await;
    chat.execute("UPDATE agents_chats SET body='{'").await;
    let read = conversation(&client, &id).await;
    assert_eq!(
        (&read["process"], &read["generation"]),
        (&json!("unknown"), &json!(1))
    );
    assert_eq!(
        (&read["chosen"], &read["permissions"]),
        (&json!({}), &json!([]))
    );
    assert_eq!(read["queue"]["items"], json!([]));
    let (code, _) = refused(&client, "agents.configure", params).await;
    assert_eq!(code, "agents.chat_unreadable");
}

async fn stops_at_set_stored() {
    let mut chat = Chat::faulted("set.stored");
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    let params = configuration(&client, &id, set("effort", json!("high")), json!({})).await;
    // The daemon ends right after its answer, which may be lost with it.
    let _ = client.raw_call("agents.configure", params, None).await;
    drop(client);
    chat.dies().await;
    assert_eq!(chat.record().await["asked"]["value"], "high");
    assert_eq!(sets(&chat), Vec::<Value>::new());
    chat.relaunch();
    let client = chat.daemon.client().await;
    let read = conversation_when(&client, &id, settled).await;
    assert_eq!(read["reported"]["effort"], "high");
    assert_eq!(read["chosen"]["effort"], "high");
    assert_eq!(sets(&chat), ["high"]);
}

async fn stops_at_compact_stored() {
    let mut chat = Chat::faulted("compact.stored");
    let client = chat.daemon.client().await;
    let id = chat.opened(&client).await;
    let params = json!({"id":id,"generation":1});
    let _ = client
        .raw_call("agents.compact", params.clone(), None)
        .await;
    drop(client);
    chat.dies().await;
    assert!(chat.record().await["compacting"].is_i64());
    chat.relaunch();
    let client = chat.daemon.client().await;
    let over = |read: &Value| read["process"] == "on" && read["compacting"].is_null();
    conversation_when(&client, &id, over).await;
    let items = items(&client, &id).await;
    assert_eq!(notices(&items, "compactFailed").len(), 1, "{items:?}");
    assert_eq!(given(&chat), Vec::<String>::new());
    call(&client, "agents.compact", params).await;
    conversation_when(&client, &id, over).await;
    assert_eq!(given(&chat), ["compact"]);
}

#[tokio::test]
async fn every_stop_point_of_a_setting_ends_well() {
    stops_at_set_stored().await;
    stops_at_compact_stored().await;
}
