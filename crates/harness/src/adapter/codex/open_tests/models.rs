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
