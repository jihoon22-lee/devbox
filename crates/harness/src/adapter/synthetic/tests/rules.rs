use super::{adapter, content, err, instruct, open, out, written};
use crate::adapter::tests::{Contract, check_contract};
use crate::adapter::*;
use crate::model::*;
use serde_json::json;
use std::io;
use std::path::PathBuf;
use tempfile::TempDir;

#[test]
fn a_tool_that_ends_before_opening_says_why() {
    let mut adapter = adapter();
    let mut trace = vec![(Input::Started, adapter.step(Input::Started))];
    for line in [
        &b"early"[..],
        &[b'x'; 5000][..],
        b"\x1b[31mno such file\x1b[0m",
    ] {
        trace.push((err(line), adapter.step(err(line))));
    }
    // What the tool said survives a restart of the daemon.
    let mut adapter = tool(Family::Synthetic).load(&adapter.save()).expect("load");
    let end = Input::Ended {
        code: Some(1),
        signal: None,
    };
    let step = adapter.step(end.clone());
    let [Event::OpenFailed(OpenFailure::Tool { message })] = &step.events[..] else {
        panic!("{step:?}");
    };
    assert!(
        message.len() <= 4096 && message.len() > 4000,
        "{}",
        message.len()
    );
    assert!(message.ends_with("x\nno such file"), "{message}");
    trace.push((end, step));
    assert_eq!(check_contract(&trace), Ok(()));
}

/// Steps the adapter and keeps what it did for the contract.
fn give(adapter: &mut Box<dyn Adapter>, contract: &mut Contract, input: Input<'_>) -> Step {
    let step = adapter.step(input.clone());
    contract.see(&input, &step).expect("contract");
    step
}

const OPENED: &[u8] =
    br#"{"event":{"type":"opened","value":{"conversation":"f-1","replaced":false}}}"#;

#[test]
fn after_close_no_instruction_is_written() {
    let mut adapter = adapter();
    let mut contract = Contract::default();
    let c = &mut contract;
    give(&mut adapter, c, Input::Started);
    give(&mut adapter, c, out(OPENED));
    let close = give(&mut adapter, c, Input::Close);
    assert_eq!(written(&close), vec![json!({"close": true})]);
    let steer = Command::Steer {
        id: "s".into(),
        turn: "t".into(),
        content: content(),
    };
    for (command, id) in [(instruct("i"), "i"), (steer, "s")] {
        let step = give(&mut adapter, c, Input::Do(command));
        assert_eq!(step.writes, vec![]);
        assert_eq!(
            step.events,
            vec![Event::Returned {
                instruction: id.into()
            }]
        );
    }
    assert_eq!(contract.finish(), Ok(()));
}

#[test]
fn a_loaded_adapter_answers_the_same_and_keeps_no_text() {
    let mut adapter = adapter();
    let mut contract = Contract::default();
    let c = &mut contract;
    give(&mut adapter, c, Input::Started);
    give(&mut adapter, c, out(br#"{"wakeMs":700}"#));
    give(&mut adapter, c, out(OPENED));
    give(&mut adapter, c, Input::Do(instruct("i1")));
    let fields = vec![FieldAnswer {
        name: "n".into(),
        values: vec!["secret value".into()],
    }];
    let answer = ChatAnswer::Fields { fields };
    let answer = Command::Answer {
        request: "r1".into(),
        answer,
    };
    give(&mut adapter, c, Input::Do(answer));
    for line in [
        br#"{"event":{"type":"item","value":{"key":"k","open":true,"body":{"kind":"answer","text":""}}}}"#.as_slice(),
        br#"{"event":{"type":"append","value":{"key":"k","text":"secret stream"}}}"#,
    ] {
        give(&mut adapter, c, out(line));
    }
    let saved = adapter.save();
    assert!(!saved.state.contains("secret"), "{}", saved.state);
    let mut loaded = tool(Family::Synthetic).load(&saved).expect("load");
    assert_eq!(loaded.wake(), adapter.wake());
    assert_eq!(loaded.save(), saved);
    for input in [
        Input::NotWritten(2),
        Input::NotWritten(3),
        Input::Do(Command::Compact),
        Input::NotWritten(4),
    ] {
        let step = give(&mut adapter, c, input.clone());
        assert_eq!(loaded.step(input), step);
    }
    assert_eq!(contract.finish(), Ok(()));
    let other = Saved {
        version: saved.version + 1,
        ..saved.clone()
    };
    assert!(tool(Family::Synthetic).load(&other).is_none());
    let broken = Saved {
        state: "{".into(),
        ..saved
    };
    assert!(tool(Family::Synthetic).load(&broken).is_none());
}

#[test]
fn the_tool_says_how_it_is_run_and_set() {
    let tool = tool(Family::Synthetic);
    assert_eq!(
        serde_json::to_value(Family::Synthetic).expect("write"),
        json!("synthetic")
    );
    let features = tool.features();
    assert!(features.steer && features.compact && features.slash_text && features.work);
    assert_eq!(tool.resume_proven(), Some("1.0.0"));
    assert_eq!(
        tool.applies(SettingKey::Model, None),
        Applies::WithInstruction
    );
    assert_eq!(
        tool.applies(SettingKey::Effort, Some("x")),
        Applies::ByItself
    );
    assert_eq!(
        tool.applies(SettingKey::Permission, Some("wide")),
        Applies::Reopen
    );
    let choices = tool.permissions(FolderSettings::Use, &[], "tool");
    let named: Vec<_> = choices
        .iter()
        .map(|c| (c.value.as_str(), c.label.as_str()))
        .collect();
    assert_eq!(named, [("narrow", "읽기만"), ("wide", "모두 허용")]);

    let dir = TempDir::new().expect("folder");
    let mut asked = open(dir.path());
    assert_eq!(tool.arguments(&asked), ["--session-id", "f-1"]);
    asked.conversation = Some(Conversation {
        id: "c-9".into(),
        used: true,
    });
    assert_eq!(tool.arguments(&asked), ["--resume", "c-9"]);

    let var = |_: &str| None;
    let place = Place {
        folder: dir.path(),
        home: dir.path(),
        var: &var,
        command: "tool",
    };
    assert_eq!(
        tool.trust_files(&place).expect("look"),
        TrustFiles {
            ask_each_time: false,
            unresolved: Vec::new(),
            files: vec![],
            asks: false,
            without: true,
            note: None
        }
    );
    let config = dir.path().join(".synthetic/config.json");
    std::fs::create_dir(dir.path().join(".synthetic")).expect("folder");
    std::fs::write(&config, "{}").expect("write");
    let mut found = TrustFiles {
        ask_each_time: false,
        unresolved: Vec::new(),
        files: vec![config],
        asks: false,
        without: true,
        note: None,
    };
    assert_eq!(tool.trust_files(&place).expect("look"), found);
    std::fs::write(dir.path().join(".synthetic/note.txt"), "한 문장").expect("write");
    found.note = Some("한 문장".into());
    assert_eq!(tool.trust_files(&place).expect("look"), found);
}

#[test]
fn the_tool_says_what_it_needs_to_be_opened() {
    let tool = tool(Family::Synthetic);
    let dir = TempDir::new().expect("folder");
    let kept = dir.path().join(".synthetic");
    let var = |_: &str| None;
    let place = |command| Place {
        folder: dir.path(),
        home: dir.path(),
        var: &var,
        command,
    };
    let plain = place("tool");
    let asked = || Open {
        unsettled: vec!["i1".into()],
        ..open(dir.path())
    };

    // Nothing is there.
    let mut now = asked();
    tool.recall(&mut now, &plain).expect("recall");
    assert_eq!(now, asked());
    assert_eq!(tool.environment(&plain, &now).expect("look"), []);

    std::fs::create_dir(&kept).expect("folder");
    let recall = |text: &str, mut open: Open| {
        std::fs::write(kept.join("recall.json"), text).expect("write");
        let done = tool.recall(&mut open, &plain).map_err(|error| error.kind());
        (done, open)
    };
    let used = Conversation {
        id: "c-9".into(),
        used: true,
    };
    let text = r#"{"conversation":{"id":"c-9","used":true},"unsettled":["i2"]}"#;
    let (done, now) = recall(text, asked());
    let corrected = Open {
        conversation: Some(used),
        unsettled: vec!["i2".into()],
        ..asked()
    };
    assert_eq!((done, &now), (Ok(()), &corrected));
    assert_eq!(tool.arguments(&now), ["--resume", "c-9"]);
    let (done, now) = recall(r#"{"unsettled":[]}"#, corrected.clone());
    let emptied = Open {
        unsettled: vec![],
        ..corrected.clone()
    };
    assert_eq!((done, now), (Ok(()), emptied));
    let chosen = |permission: &str| Open {
        settings: ChosenSettings {
            model: Some("m".into()),
            permission: Some(permission.into()),
            ..ChosenSettings::default()
        },
        ..asked()
    };
    let text = r#"{"settings":{"permission":"wide"}}"#;
    let (done, now) = recall(text, chosen("narrow"));
    assert_eq!((done, now), (Ok(()), chosen("wide")));
    let (done, now) = recall("{", corrected.clone());
    assert_eq!((done, now), (Err(io::ErrorKind::InvalidData), corrected));

    let environment = kept.join("environment");
    std::fs::write(&environment, "only for the tool").expect("write");
    assert_eq!(
        tool.environment(&plain, &asked()).expect("look"),
        [("SYNTHETIC_SETTINGS", "only for the tool".to_owned())]
    );
    std::fs::remove_file(&environment).expect("remove");
    std::fs::create_dir(&environment).expect("folder");
    let failed = tool.environment(&plain, &asked()).expect_err("a folder");
    assert_eq!(failed.kind(), io::ErrorKind::IsADirectory);

    let files = [kept.join("config.json"), kept.join("rights.json")];
    for file in &files {
        std::fs::write(file, "{}").expect("write");
    }
    for (command, without) in [("tool", true), ("tool --fixed", false)] {
        let found = tool.trust_files(&place(command)).expect("look");
        assert_eq!((&found.files[..], found.without), (&files[..], without));
    }
    use FolderSettings::{NotAsked, Use, Without};
    let named = |trust, shown: &[PathBuf], command| -> Vec<String> {
        let choices = tool.permissions(trust, shown, command).into_iter();
        choices.map(|choice| choice.value).collect()
    };
    assert_eq!(named(Use, &files, "tool"), ["wide"]);
    for (trust, shown, command) in [
        (Without, &files[..], "tool"),
        (Use, &files[..1], "tool"),
        (NotAsked, &[], "tool --fixed-x"),
    ] {
        assert_eq!(named(trust, shown, command), ["narrow", "wide"]);
    }
    assert_eq!(named(NotAsked, &[], "tool --fixed"), [""; 0]);
    let apart = [Use, Without, NotAsked].map(|trust| tool.start_apart(trust));
    assert_eq!(apart, [false, true, false]);
}
