//! With `"words": true` the fake knows the words of the screen tests. What it does as the other
//! fakes do is in `tests/words.rs`; this is where Claude Code differs.

use super::*;

fn script(mut more: serde_json::Value) -> Folders {
    more["words"] = json!(true);
    Folders::new(more)
}

fn set(run: &mut Run, value: Option<&str>) -> Event {
    run.give(Input::Do(Command::Set {
        key: SettingKey::Model,
        value: value.map(str::to_owned),
    }));
    let end = |event: &Event| matches!(event, Event::Reported(_) | Event::SettingRefused { .. });
    run.until(end).pop().expect("an event")
}

#[test]
fn a_model_is_refused_when_it_is_set() {
    let folders = script(json!({
        "models": ["small", "large", "refused"],
        "commands": [{"name": "review", "description": "바뀐 코드를 살펴본다"}],
    }));
    let mut run = Run::start(&folders, Launch::default());
    let opened = run.until(|event| matches!(event, Event::Reported(_)));
    let models = opened.iter().find_map(|event| match event {
        Event::Models(models) => Some(models.iter().map(|m| m.value.as_str()).collect::<Vec<_>>()),
        _ => None,
    });
    assert_eq!(models, Some(vec!["small", "large", "refused"]));
    let review = ChatCommand {
        name: "review".into(),
        description: "바뀐 코드를 살펴본다".into(),
    };
    assert!(opened.contains(&Event::Commands(vec![review])));

    let told = |event: Event| match event {
        Event::Reported(told) => told.model,
        _ => None,
    };
    assert_eq!(told(set(&mut run, Some("large"))).as_deref(), Some("large"));
    let refused = Event::SettingRefused {
        key: SettingKey::Model,
        message: "이 모델을 쓸 수 없습니다".into(),
    };
    assert_eq!(set(&mut run, Some("refused")), refused);
    // The tool's own, whatever was set since.
    assert_eq!(told(set(&mut run, None)).as_deref(), Some("small"));

    run.say("hello");
    let (used, size) = (Some(120_000), Some(258_000));
    run.until(|event| *event == Event::Context { used, size });
}

#[test]
fn what_comes_into_an_answer_gets_a_turn_of_its_own() {
    let folders = script(json!({}));
    let mut run = Run::start(&folders, Launch::default());
    run.opened();
    run.say("slow: 0.6");
    run.until(|event| matches!(event, Event::Append { .. }));
    run.steer("g1-t1", "더");
    assert_eq!(run.answer_text(), "느림 느림 느림 ");
    assert_eq!(run.answer_text(), "echo: slow: 0.6");
    assert_eq!(run.ended(), ("g1-t1".into(), TurnEnd::Completed));
    assert_eq!(run.answer_text(), "echo: 더");
    assert_eq!(run.ended(), ("g1-t2".into(), TurnEnd::Completed));

    // Each conversation is found in the record by its folder.
    let work = folders.work.path().canonicalize().expect("work");
    let received = folders.received();
    assert!(received.iter().all(|line| line["folder"] == json!(work)));
}

/// It takes the call that runs for the place to add something, before it answers.
#[test]
fn what_comes_into_a_command_is_answered_right_after_it() {
    let folders = script(json!({}));
    let mut run = Run::start(&folders, Launch::default());
    run.opened();
    let word = format!("run: {UNTIL_GO}");
    run.say(&word);
    let (card, _, _) = run.request();
    run.choose(&card, ChatChoice::AllowOnce);
    let steered = run.steer("g1-t1", "더");
    run.line(|line| line["command_uuid"] == steered.as_str() && line["state"] == "queued");
    go(&folders);
    assert_eq!(run.answer_text(), "echo: 더");
    assert_eq!(run.answer_text(), format!("echo: {word}"));
    assert_eq!(run.ended(), ("g1-t1".into(), TurnEnd::Completed));
}
