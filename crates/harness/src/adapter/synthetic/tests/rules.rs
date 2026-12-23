use super::{adapter, content, err, instruct, open, out, written};
use crate::adapter::tests::{Contract, check_contract};
use crate::adapter::*;
use crate::model::*;
use serde_json::json;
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
    assert_eq!(tool.resume_proven(), None);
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
    let choices = tool.permissions(FolderSettings::Use);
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
    };
    assert_eq!(
        tool.trust_files(&place).expect("look"),
        TrustFiles {
            files: vec![],
            without: true
        }
    );
    let config = dir.path().join(".synthetic/config.json");
    std::fs::create_dir(dir.path().join(".synthetic")).expect("folder");
    std::fs::write(&config, "{}").expect("write");
    let found = TrustFiles {
        files: vec![config],
        without: true,
    };
    assert_eq!(tool.trust_files(&place).expect("look"), found);
}
