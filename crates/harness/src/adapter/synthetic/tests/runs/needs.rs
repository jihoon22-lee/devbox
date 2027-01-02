//! Runs of a tool that kept something, needs a variable or tells what later tools tell.

use super::*;

#[test]
fn what_the_tool_kept_is_used_to_open_it() {
    let dir = TempDir::new().expect("folder");
    let script = Run::script(dir.path(), &json!([]));
    talk(&script, open(dir.path()));
    let kept = dir.path().join(".synthetic");
    std::fs::create_dir(&kept).expect("folder");
    let recall = r#"{"conversation":{"id":"f-1","used":true},"unsettled":["i1"]}"#;
    std::fs::write(kept.join("recall.json"), recall).expect("write");
    std::fs::write(kept.join("environment"), "only for the tool").expect("write");
    // The daemon knew of no conversation.
    let mut run = Run::start(script.clone(), open(dir.path()));
    let events = run.until(|e| matches!(e, Event::Accepted { .. }));
    assert_eq!(
        events,
        vec![opened("f-1", false), reported("synthetic"), accepted("i1")]
    );
    let received = run.received();
    let starts: Vec<_> = received.iter().filter(|r| r["argv"].is_array()).collect();
    let here = std::env::current_dir().expect("folder");
    let started = |flag: &str, settings: Value| json!({"argv": [script, flag, "f-1"], "asked": null, "folder": here, "settings": settings});
    assert_eq!(
        starts,
        [
            &started("--session-id", Value::Null),
            &started("--resume", json!("only for the tool"))
        ]
    );
}

#[test]
fn a_run_started_apart_gets_the_folder() {
    let dir = TempDir::new().expect("folder");
    let script = Run::script(dir.path(), &json!([]));
    let apart = Open {
        trust: FolderSettings::Without,
        ..open(dir.path())
    };
    let mut run = Run::start(script.clone(), apart);
    run.until(is_opened);
    run.give(Input::Close);
    run.end();
    let first = run.received().swap_remove(0);
    assert_eq!(first["asked"], json!(dir.path()));
    let argv = json!([script, "--session-id", "f-1", "--folder", dir.path()]);
    assert_eq!(first["argv"], argv);
}

#[test]
fn an_answer_can_change_a_setting() {
    let dir = TempDir::new().expect("folder");
    let event = |kind: &str, value: Value| json!({"event": {"type": kind, "value": value}});
    let request = json!({"key": "r", "turn": "$turn", "open": true,
        "body": {"kind": "request", "id": "r", "complete": true, "state": {"type": "open"},
            "ask": {"type": "question", "text": "q"}, "answers": ["refuse"]}});
    let script = Run::script(
        dir.path(),
        &json!([
            turn_with(json!([event("item", request)])),
            {"on": "answer", "do": [
                event("requestClosed", json!({"request": "$request"})),
                event("chose", json!({"key": "permission", "value": "wide"})),
                event("context", json!({"size": 200_000})),
                event("work", json!([
                    {"id": "w1", "command": "sleep 300", "process": true},
                    {"id": "w2", "command": "a timer"}
                ])),
                event("turnEnded", json!({"turn": "g1-t1", "end": {"type": "completed"}}))
            ]}
        ]),
    );
    let mut run = Run::start(script, open(dir.path()));
    run.until(is_opened);
    run.give(Input::Do(instruct("i1")));
    run.until(|e| matches!(e, Event::Item(_)));
    run.give(Input::Do(Command::Answer {
        request: "r".into(),
        answer: ChatAnswer::Choice {
            choice: ChatChoice::Refuse,
        },
    }));
    let work = |id: &str, command: &str, process| ChatWork {
        can_cancel: None,
        subagent: false,
        id: id.into(),
        command: command.into(),
        turn: None,
        process,
    };
    assert_eq!(
        run.until(turn_ended),
        vec![
            Event::RequestClosed {
                request: "r".into()
            },
            Event::Chose {
                key: SettingKey::Permission,
                value: Some("wide".into())
            },
            Event::Context {
                used: None,
                size: Some(200_000)
            },
            Event::Work(Some(vec![
                work("w1", "sleep 300", true),
                work("w2", "a timer", false)
            ])),
            Event::TurnEnded {
                turn: "g1-t1".into(),
                end: TurnEnd::Completed
            },
        ]
    );
}
