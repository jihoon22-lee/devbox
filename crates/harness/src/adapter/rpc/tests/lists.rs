use crate::adapter::pi::efforts;
use crate::adapter::rpc::lists::{Listed, Model, commands, models, totals};
use crate::adapter::rpc::wire::Line;
use crate::adapter::{Event, Step, TokenCount};
use crate::model::ChatModel;
use serde_json::{Value, json};

fn model(value: Value) -> Model {
    serde_json::from_value(value).expect("a model")
}

fn listed(all: &[Model]) -> Vec<ChatModel> {
    let mut step = Step::default();
    models(&mut step, all, None, efforts);
    match step.events.pop() {
        Some(Event::Models(models)) => models,
        other => panic!("{other:?}"),
    }
}

#[test]
fn reasoning_levels_follow_the_map() {
    let levels = |value| efforts(&model(value));
    assert_eq!(levels(json!({"reasoning": false})), ["off"]);
    let map = json!({"minimal": null, "xhigh": "xhigh", "max": null});
    assert_eq!(
        levels(json!({"reasoning": true, "thinkingLevelMap": map})),
        ["off", "low", "medium", "high", "xhigh"]
    );
    assert_eq!(
        levels(json!({"reasoning": true, "thinkingLevels": ["low", "high"]})),
        ["low", "high"]
    );
    assert_eq!(
        levels(json!({"reasoning": true})),
        ["off", "minimal", "low", "medium", "high"]
    );
}

#[test]
fn two_models_with_one_name_tell_their_provider() {
    let all = [
        model(json!({"provider": "a", "id": "m", "name": "Same"})),
        model(json!({"provider": "b", "id": "m", "name": "Same"})),
        model(json!({"provider": "b", "id": "other", "name": ""})),
    ];
    let told = listed(&all);
    let labels: Vec<&str> = told.iter().map(|model| model.label.as_str()).collect();
    assert_eq!(labels, ["Same · a", "Same · b", "other"]);
    assert_eq!(told[0].value, "a/m");
}

#[test]
fn names_that_would_not_arrive_are_left_out() {
    let long = "a".repeat(257);
    let longest = "a".repeat(256);
    let names = ["a\u{7}", "a b", &long, "ok", "ok", "skill:first", &longest];
    let all = names
        .iter()
        .map(|name| Listed {
            name: (*name).to_owned(),
            ..Listed::default()
        })
        .collect();
    let mut step = Step::default();
    commands(&mut step, all);
    let [Event::Commands(told)] = step.events.as_slice() else {
        panic!("{:?}", step.events);
    };
    let kept: Vec<&str> = told.iter().map(|command| command.name.as_str()).collect();
    assert_eq!(kept, ["ok", "skill:first", &longest]);
    assert_eq!(told[0].description, "");
}

#[test]
fn a_context_that_is_not_known_has_no_number() {
    let told = |data: Value| {
        let bytes = json!({"type": "response", "data": data}).to_string();
        let mut step = Step::default();
        totals(&mut step, &Line::parse(bytes.as_bytes()).expect("a line"));
        step.events
    };
    let tokens = json!({"input": 10, "output": 2, "cacheRead": 3, "cacheWrite": 4});
    let count = Event::Tokens(TokenCount {
        input: 17,
        output: 2,
        cache_read: 3,
        cache_write: 4,
    });
    assert_eq!(
        told(json!({"tokens": tokens, "contextUsage": {"tokens": null, "contextWindow": 32000}})),
        [
            count.clone(),
            Event::Context {
                used: None,
                size: Some(32000)
            }
        ]
    );
    assert_eq!(told(json!({"tokens": tokens})), [count]);
}
