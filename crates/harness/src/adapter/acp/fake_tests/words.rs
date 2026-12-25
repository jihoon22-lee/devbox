//! With `"words": true` the fake knows the words of the screen tests. What it does for one is in
//! `tests/words.rs`; this is what the tool says of itself.

use super::*;

/// What the request says the last `patch:` does to the file.
fn change_asked(run: &Run) -> ChatFileChange {
    let asked = run.events.iter().rev().find_map(|event| match event {
        Event::Item(update) => match &update.body {
            ChatItemBody::Request(card) => match &card.ask {
                ChatAsk::Permission { files, .. } => Some(files[0].change.clone()),
                ChatAsk::Question { .. } => None,
            },
            _ => None,
        },
        _ => None,
    });
    asked.expect("the request")
}

/// Says a word and answers what is asked for it.
fn word(run: &mut Run, text: &str) -> TurnEnd {
    run.say(text);
    if text.starts_with("run") || text.starts_with("patch") {
        let card = card(run).id;
        run.choose(&card, ChatChoice::AllowOnce);
    }
    if text == "ask" {
        let card = card(run);
        let ChatAsk::Question { fields, .. } = card.ask else {
            panic!("{card:?}")
        };
        let picked = FieldAnswer {
            name: fields[0].name.clone(),
            values: vec!["파랑".into()],
        };
        run.act(Command::Answer {
            request: card.id,
            answer: ChatAnswer::Fields {
                fields: vec![picked],
            },
        });
    }
    end(run).1
}

#[test]
fn the_words_are_said_in_the_lines_of_the_recorded_tool() {
    for family in BOTH {
        let folders = Folders::new(family);
        folders.script(&json!({"words": true}));
        let say = json!({"head": "머리", "tail": ["꼬리"], "every": 1});
        std::fs::write(folders.work().join("say.json"), say.to_string()).expect("say");
        let mut run = Run::start(&folders, launch(family));
        open(&mut run);
        // The second `patch:` edits what the first one wrote.
        let words = [
            "run: echo hi",
            "patch: a.txt",
            "patch: a.txt",
            "ask",
            "slow: 0.4",
            "compact",
            "many: 2",
            "say: say.json",
            "stay: 30",
        ];
        let mut changes = Vec::new();
        for text in words {
            assert_eq!(
                word(&mut run, text),
                TurnEnd::Completed,
                "{family:?} {text}"
            );
            if text.starts_with("patch") {
                changes.push(change_asked(&run));
            }
        }
        let wanted = [ChatFileChange::Add, ChatFileChange::Edit];
        assert_eq!(changes, wanted, "{family:?}");
        let patched = folders.marker("a.txt");
        assert_eq!(patched.as_deref(), Some("patched\npatched\n"));
        let failed = word(&mut run, "fail: 망가졌습니다");
        assert!(
            matches!(&failed, TurnEnd::Failed { reason: FailReason::Other, message } if message.ends_with("망가졌습니다")),
            "{failed:?}"
        );
        assert_eq!(run.close(), Some(0));
        let kinds = Kinds::recorded(family);
        let told = run.told();
        let wrong = told
            .iter()
            .filter_map(|(about, line)| kinds.wrong(about, line));
        let wrong: BTreeSet<String> = wrong.collect();
        assert!(wrong.is_empty(), "{family:?}: {wrong:#?}");
    }
}

fn set(run: &mut Run, value: &str) -> Event {
    run.act(Command::Set {
        key: SettingKey::Model,
        value: Some(value.into()),
    });
    let end = |event: &Event| matches!(event, Event::Reported(_) | Event::SettingRefused { .. });
    run.until(end).pop().expect("an event")
}

#[test]
fn the_tool_offers_what_the_screen_tests_pick() {
    for family in BOTH {
        let opencode = family == Family::OpenCode;
        let command = |name: &str, about: &str| json!({"name": name, "description": about});
        // As in `app/e2e/chatTools.ts`: OpenCode's `review` needs a terminal and is not offered.
        let [first, second] = if opencode {
            ["report", "browser"]
        } else {
            ["plan", "schedule"]
        };
        let commands = [
            command(first, "바뀐 코드를 살펴본다"),
            command(second, "이름을 바꾼다"),
        ];
        let folders = Folders::new(family);
        folders.script(&json!({"words": true, "commands": commands}));
        let mut run = Run::start(&folders, launch(family));
        let opened = run.until(|event| matches!(event, Event::Commands(_)));
        // The tool's own are gone, and `/compact` is not for the user.
        let offered = commands.map(|command| ChatCommand {
            name: command["name"].as_str().expect("a name").into(),
            description: command["description"].as_str().expect("words").into(),
        });
        assert_eq!(opened.last(), Some(&Event::Commands(offered.to_vec())));

        let models = run.events.iter().find_map(|event| match event {
            Event::Models(models) => Some(models.clone()),
            _ => None,
        });
        let models = models.expect("the models");
        let refused = models.iter().find(|model| model.label == "refused");
        let refused = refused.expect("the model that is refused").value.clone();
        let [first, second] = [&models[0], &models[1]].map(|model| model.value.clone());
        let names = [&models[0].label, &models[1].label];
        // As `settings` of `app/e2e/chatTools.ts` names them.
        if opencode {
            assert_eq!(names, ["Mock / Mock One", "Mock / Mock Two"]);
        } else {
            assert_eq!(names, ["Gemini 4 Neon", "Gemini 4 Carbon"]);
        }
        let used = |event: Event| match event {
            Event::Reported(settings) => settings.model,
            _ => None,
        };
        assert_eq!(used(set(&mut run, &second)), Some(second), "{family:?}");
        let answer = Event::SettingRefused {
            key: SettingKey::Model,
            message: "이 모델을 쓸 수 없습니다".into(),
        };
        assert_eq!(set(&mut run, &refused), answer, "{family:?}");
        assert_eq!(used(set(&mut run, &first)), Some(first), "{family:?}");

        run.say("hello");
        let (events, ended) = end(&mut run);
        assert_eq!(ended, TurnEnd::Completed);
        assert_eq!(answers(&events), ["echo: hello"]);
        let (used, size) = (Some(120_000), Some(258_000));
        assert!(
            events.contains(&Event::Context { used, size }),
            "{family:?}: {events:?}"
        );

        // `/compact` stays what Devbox compacts with.
        run.act(Command::Compact);
        let (events, ended) = end(&mut run);
        assert_eq!(ended, TurnEnd::Completed);
        assert_eq!(of_kind(&events, "compaction").len(), 1, "{family:?}");
        assert_eq!(answers(&events), [""; 0], "{family:?}");
        assert_eq!(run.close(), Some(0));
    }
}
