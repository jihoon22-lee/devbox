//! The models the app may offer.

use super::{Drive, open_of};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn asked_for_models() -> Drive {
    let mut drive = Drive::new(open_of("/w"));
    drive.reply("initialize", json!({"userAgent": "devbox/0.180.0 (x)"}));
    drive
}

fn listed(events: &[Event]) -> Vec<&Vec<ChatModel>> {
    let listed = events.iter().filter_map(|event| match event {
        Event::Models(models) => Some(models),
        _ => None,
    });
    listed.collect()
}

#[test]
fn the_models_that_are_not_hidden_are_told_once() {
    let effort = |name: &str| json!({"reasoningEffort": name, "description": "d"});
    let mut drive = asked_for_models();
    let step = drive.reply(
        "model/list",
        json!({"data": [
            {"model": "gpt-a", "displayName": "GPT-A", "hidden": false, "isDefault": true,
                "supportedReasoningEfforts": [effort("low"), effort("high")],
                "defaultReasoningEffort": "low"},
            {"model": "gpt-h", "displayName": "GPT-H", "hidden": true},
        ]}),
    );
    let only = ChatModel {
        value: "gpt-a".into(),
        label: "GPT-A".into(),
        efforts: vec!["low".into(), "high".into()],
        default_effort: Some("low".into()),
        is_default: true,
    };
    assert_eq!(listed(&step.events), [&vec![only]]);

    // The state is saved again and again, so it keeps no more than it reads.
    let state: Value = serde_json::from_str(&drive.adapter.save().state).expect("JSON");
    let model = state["models"][0].as_object().expect("a model");
    let kept: BTreeSet<&str> = model.keys().map(String::as_str).collect();
    let read = ["defaultReasoningEffort", "isDefault", "model"];
    assert_eq!(kept, BTreeSet::from(read));
}

#[test]
fn a_model_without_a_name_goes_by_its_id() {
    for name in [json!(""), Value::Null] {
        let mut drive = asked_for_models();
        let step = drive.reply(
            "model/list",
            json!({"data": [{"model": "gpt-a", "displayName": name}]}),
        );
        assert_eq!(listed(&step.events)[0][0].label, "gpt-a");
    }
}

#[test]
fn a_failed_list_tells_no_models() {
    let mut drive = asked_for_models();
    drive.error("model/list", "no");
    assert!(listed(&drive.events).is_empty());
}

/// Up to the request for a thread, after `data` as the list of models.
fn configured_with(data: Value) -> Drive {
    let mut drive = asked_for_models();
    drive.reply(
        "account/read",
        json!({"account": null, "requiresOpenaiAuth": false}),
    );
    drive.reply("model/list", json!({"data": data}));
    drive.reply("config/read", json!({"layers": []}));
    drive
}

#[test]
fn an_entry_with_an_unknown_shape_is_left_out_and_the_conversation_opens() {
    let good = json!({"model": "gpt-a", "isDefault": true});
    for (field, value) in [
        ("supportedReasoningEfforts", Value::Null),
        ("supportedReasoningEfforts", json!(["low"])),
        ("hidden", Value::Null),
        ("displayName", json!(1)),
    ] {
        let mut bad = json!({"model": "gpt-b"});
        bad[field] = value;
        let drive = configured_with(json!([good, bad]));
        let told: Vec<&str> = listed(&drive.events)
            .into_iter()
            .flatten()
            .map(|model| model.value.as_str())
            .collect();
        assert_eq!(told, ["gpt-a"], "{field}");
        assert_eq!(drive.failure(), None, "{field}");
        drive.asked("thread/start");
    }
}

#[test]
fn only_what_can_be_chosen_is_told() {
    let effort = |name: &str| json!({"reasoningEffort": name});
    let long = "m".repeat(5000);
    let drive = configured_with(json!([
        {"displayName": "no id"},
        {"model": "gpt\u{7}"},
        {"model": long},
        {"model": "gpt-a", "defaultReasoningEffort": "lo\u{7}",
            "supportedReasoningEfforts": [effort("lo\u{7}"), {}, effort("high")]},
    ]));
    let only = ChatModel {
        value: "gpt-a".into(),
        label: "gpt-a".into(),
        efforts: vec!["high".into()],
        default_effort: None,
        is_default: false,
    };
    assert_eq!(listed(&drive.events), [&vec![only]]);
}

#[test]
fn the_choices_are_no_more_than_the_app_can_hold() {
    let efforts: Vec<Value> = (0..33)
        .map(|n| json!({"reasoningEffort": format!("e{n}")}))
        .collect();
    let data: Vec<Value> = (0..501)
        .map(|n| json!({"model": format!("m{n}"), "supportedReasoningEfforts": efforts}))
        .collect();
    let drive = configured_with(json!(data));
    let models = listed(&drive.events)[0];
    assert_eq!((models.len(), models[499].value.as_str()), (500, "m499"));
    assert_eq!(models[0].efforts.len(), 32);
    assert_eq!(models[0].efforts[31], "e31");
}

#[test]
fn a_model_without_a_name_is_never_sent() {
    let mut open = open_of("/w");
    open.conversation = Some(Conversation {
        id: "t-9".into(),
        used: true,
    });
    let mut drive = Drive::new(open);
    drive.reply("initialize", json!({"userAgent": "devbox/0.180.0 (x)"}));
    drive.reply("account/read", json!({"requiresOpenaiAuth": false}));
    drive.reply(
        "model/list",
        json!({"data": [{"isDefault": true}, {"model": ""}, {"model": "gpt-a"}]}),
    );
    drive.reply("config/read", json!({"layers": []}));
    let params = &drive.thread_request()["params"];
    assert!(params.get("model").is_none(), "{params}");
    let state: Value = serde_json::from_str(&drive.adapter.save().state).expect("JSON");
    let kept = state["models"].as_array().expect("models");
    let names: Vec<&Value> = kept.iter().map(|model| &model["model"]).collect();
    assert_eq!(names, ["gpt-a"]);
}
