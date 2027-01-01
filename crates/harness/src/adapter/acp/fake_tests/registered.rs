//! A tool the user registered, as the plainest fake: it answers an error to whatever it did not
//! say it has.

use super::*;

const TOOL: Family = Family::Registered;

fn folders(script: Value) -> Folders {
    let folders = Folders::new(TOOL);
    folders.script(&script);
    folders
}

fn methods(run: &Run) -> Vec<&str> {
    let methods = run.wrote.iter().map(|line| line["method"].as_str());
    methods.flatten().collect()
}

/// The errors the fake answered: it was sent what it did not announce.
fn errors(run: &Run) -> Vec<&Value> {
    let errors = run.out.iter().map(|line| &line["error"]);
    errors.filter(|error| !error.is_null()).collect()
}

/// Opening always negotiates features. An ordinary registered tool
/// must not acquire steering, work tracking or compaction on a later event.
fn plain_features(events: &[Event]) {
    let features: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            Event::Features(features) => Some(*features),
            _ => None,
        })
        .collect();
    assert_eq!(
        features,
        [ChatFeatures {
            steer: false,
            compact: false,
            slash_text: true,
            work: false,
            stops_subagents: false,
            images: false,
        }]
    );
}

fn pick(run: &mut Run, card: &ChatRequest, value: &str) {
    let fields = vec![FieldAnswer {
        name: OPTION.into(),
        values: vec![value.into()],
    }];
    let answer = ChatAnswer::Fields { fields };
    assert_eq!(check_answer(card, &answer), Ok(()));
    let request = card.id.clone();
    run.act(Command::Answer { request, answer });
}

#[test]
fn a_conversation_needs_nothing_but_the_protocol() {
    let folders = folders(json!({}));
    assert_eq!(tool(TOOL).arguments(&Open::default()), [""; 0]);
    let mut run = Run::start(&folders, Launch::default());
    let events = open(&mut run);
    let version = |event: &Event| match event {
        Event::Opened { version, .. } => version.clone(),
        _ => None,
    };
    assert_eq!(events.last().and_then(version).as_deref(), Some("1.2.0"));
    assert_eq!(methods(&run), ["initialize", "session/new"]);
    assert_eq!(
        run.wrote[0]["params"]["clientCapabilities"],
        json!({
            "elicitation": {"form": {}},
            "subagents": {},
            "fs": {"readTextFile": false, "writeTextFile": false},
            "terminal": false,
        })
    );
    echoes(&mut run, "hi");

    let labels = |card: &ChatRequest| {
        let own = card.options.iter();
        own.map(|own| (own.label.clone(), own.refuses))
            .collect::<Vec<_>>()
    };
    for (value, status, said) in [("0", "done", "ran"), ("1", "refused", "not allowed")] {
        let from = run.events.len();
        run.say("run: echo x >> marker");
        let card = card(&mut run);
        assert_eq!(folders.marker("marker").is_some(), value == "1");
        assert!(card.complete);
        assert_eq!(card.answers, [ChatChoice::Refuse]);
        assert_eq!(
            labels(&card),
            [("Allow".to_owned(), false), ("Deny".to_owned(), true)]
        );
        pick(&mut run, &card, value);
        let (_, ended) = end(&mut run);
        assert_eq!(ended, TurnEnd::Completed);
        let events = &run.events[from..];
        assert_eq!(of_kind(events, "command")[0]["status"], status);
        assert_eq!(answers(events), [said]);
        assert_eq!(folders.marker("marker").as_deref(), Some("x\n"));
    }

    run.say("slow: 30");
    let (turn, _) = begun(&mut run);
    run.until(|event| matches!(event, Event::Append { .. } | Event::Item(_)));
    run.act(Command::Interrupt { turn });
    assert_eq!(end(&mut run).1, TurnEnd::Interrupted);
    assert_eq!(methods(&run).last(), Some(&"session/cancel"));
    assert_eq!(run.close(), Some(0));

    assert_eq!(errors(&run), [&Value::Null; 0]);
    plain_features(&run.events);
    // What it did not tell of is not there.
    let told = |event: &Event| {
        matches!(
            event,
            Event::Models(_) | Event::Commands(_) | Event::Work(_)
        )
    };
    assert!(!run.events.iter().any(told), "{:?}", run.events);
}

#[test]
fn what_the_tool_tells_of_is_there() {
    let model = |value: &str| json!({"value": value, "name": value});
    let folders = folders(json!({
        "commands": ["compact", "plan"],
        "settings": [{
            "id": "m", "category": "model", "name": "Model", "type": "select",
            "currentValue": "small", "options": [model("small"), model("large")],
        }],
    }));
    let mut run = Run::start(&folders, Launch::default());
    open(&mut run);
    let named = |event: &Event| match event {
        Event::Commands(commands) => {
            let names = commands.iter().map(|command| command.name.clone());
            Some(names.collect::<Vec<_>>())
        }
        _ => None,
    };
    let events = run.until(|event| named(event).is_some());
    // Nobody knows that this one compacts.
    assert_eq!(
        events.last().and_then(named).expect("commands"),
        ["compact", "plan"]
    );
    assert_eq!(reported(&run.events).model.as_deref(), Some("small"));
    let models = run.events.iter().find_map(|event| match event {
        Event::Models(models) => Some(models.len()),
        _ => None,
    });
    assert_eq!(models, Some(2));

    run.act(Command::Set {
        key: SettingKey::Model,
        value: Some("large".into()),
    });
    run.until(|event| matches!(event, Event::Reported(_)));
    assert_eq!(reported(&run.events).model.as_deref(), Some("large"));
    plain_features(&run.events);
    assert_eq!(errors(&run), [&Value::Null; 0]);
}

/// Another process opens the conversation of an earlier one.
fn again(folders: &Folders, used: bool) -> (Conversation, Run) {
    let mut run = Run::start(folders, Launch::default());
    open(&mut run);
    if used {
        echoes(&mut run, "one");
    }
    assert_eq!(run.close(), Some(0));
    let conversation = Conversation {
        used,
        ..conversation(&run)
    };
    let launch = Launch {
        conversation: Some(conversation.clone()),
        ..Launch::default()
    };
    (conversation, Run::start(folders, launch))
}

#[test]
fn a_conversation_is_opened_again_the_way_the_tool_says_it_can() {
    let resume = json!({"resume": {}});
    let rows = [
        (json!({"sessionCapabilities": resume}), "session/resume"),
        (json!({"loadSession": true}), "session/load"),
        (
            json!({"loadSession": true, "sessionCapabilities": resume}),
            "session/resume",
        ),
    ];
    for (abilities, method) in rows {
        let folders = folders(json!({"abilities": abilities}));
        let (before, mut run) = again(&folders, true);
        let events = open(&mut run);
        assert_eq!(methods(&run), ["initialize", method]);
        // What it says again is not new: nothing of it is an item or a turn.
        let opened = Event::Opened {
            conversation: before.id,
            version: Some("1.2.0".into()),
            replaced: false,
        };
        assert_eq!(events, [opened], "{method}");
        echoes(&mut run, "two");
        assert_eq!(folders.texts(), ["one", "two"]);
        assert_eq!(errors(&run), [&Value::Null; 0]);
        assert_eq!(run.close(), Some(0));
    }
}

#[test]
fn without_a_word_of_it_no_conversation_is_opened_again() {
    let folders = folders(json!({"abilities": {"loadSession": false}}));
    let (_, mut run) = again(&folders, true);
    let events = run.until(|event| matches!(event, Event::OpenFailed(_)));
    assert_eq!(events, [Event::OpenFailed(OpenFailure::NotReopened)]);
    assert_eq!(methods(&run), ["initialize"]);
    run.close();
    assert_eq!(folders.texts(), ["one"]);

    // One that holds nothing is made anew.
    let (before, mut run) = again(&folders, false);
    let events = open(&mut run);
    assert_eq!(methods(&run), ["initialize", "session/new"]);
    let Some(Event::Opened {
        conversation,
        replaced,
        ..
    }) = events.last()
    else {
        unreachable!()
    };
    assert!(*replaced && *conversation != before.id);
}

#[test]
fn what_does_not_open_says_why() {
    let sign_in = json!({"session/new": {"code": -32000, "message": "auth_required"}});
    let other = "Devbox가 아는 ACP 판이 아닙니다.";
    let rows = [
        (json!({"errors": sign_in}), OpenFailure::SignIn),
        (
            json!({"protocol": 2}),
            OpenFailure::Tool {
                message: other.into(),
            },
        ),
    ];
    for (script, why) in rows {
        let folders = folders(script);
        let mut run = Run::start(&folders, Launch::default());
        let events = run.until(|event| matches!(event, Event::OpenFailed(_)));
        assert_eq!(events, [Event::OpenFailed(why)]);
    }
}
