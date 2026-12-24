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
    models(all, None, efforts)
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
fn a_model_that_could_not_be_sent_back_is_not_offered() {
    let long = "x".repeat(5000);
    let odd = |provider: &str, id: &str| model(json!({"provider": provider, "id": id}));
    let mut all = vec![
        odd("a", "m\u{1b}[31m"),
        odd("a\u{7}", "m"),
        odd("a", &long),
        model(
            json!({"provider": "a", "id": "m", "name": format!("M\u{7}{long}"), "reasoning": true,
            "thinkingLevels": ["low\u{7}", "", &long, "high"]}),
        ),
    ];
    all[3]
        .thinking_levels
        .as_mut()
        .expect("levels")
        .extend((0..40).map(|n| format!("l{n}")));
    let told = listed(&all);
    let [kept] = &told[..] else {
        panic!("{} models", told.len());
    };
    assert_eq!(kept.value, "a/m");
    assert_eq!((kept.label.len(), &kept.label[..2]), (4096, "Mx"));
    assert_eq!((kept.efforts.len(), &kept.efforts[0][..]), (32, "high"));
}

#[test]
fn at_most_500_models_are_offered() {
    let mut all = vec![model(
        json!({"provider": "a", "id": "m\u{7}", "name": "Same"}),
    )];
    all.extend((0..600).map(|n| {
        // The last one that is offered shares its name only with one that is not.
        let name = if n < 499 {
            format!("M{n}")
        } else {
            "Same".into()
        };
        model(json!({"provider": "a", "id": format!("m{n}"), "name": name}))
    }));
    let told = models(&all, Some("a/m499"), efforts);
    assert_eq!(told.len(), 500);
    let last = &told[499];
    assert_eq!(
        (&last.value[..], &last.label[..], last.is_default),
        ("a/m499", "Same", true)
    );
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
