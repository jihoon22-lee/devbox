//! Real adapter output applied to a chat with a waiting instruction.
use super::*;
use devbox_harness::adapter::{Adapter, Command, Family, Input, Step, Stream, tool};
use serde_json::{Value, json};

const ID: &str = "a1111111-2222-4333-8444-555555555555";

fn feed(adapter: &mut dyn Adapter, line: Value) -> Step {
    adapter.step(Input::Line {
        stream: Stream::Out,
        bytes: line.to_string().as_bytes(),
    })
}

fn open(family: Family) -> Box<dyn Adapter> {
    let mut adapter = tool(family).open(Open {
        generation: 1,
        folder: "/work".into(),
        fresh: ID.into(),
        ..Open::default()
    });
    adapter.step(Input::Started);
    let state = if family == Family::Omp {
        feed(
            &mut *adapter,
            json!({"type":"ready","supportedProtocolVersions":[1,2]}),
        );
        "d2"
    } else {
        "d1"
    };
    let step = feed(
        &mut *adapter,
        json!({"type":"response","id":state,"command":"get_state","success":true,
        "data":{"sessionId":ID,"sessionFile":"/sessions/test.jsonl","messageCount":0,
            "model":{"provider":"mock","id":"mock-a"},"thinkingLevel":"medium"}}),
    );
    assert!(
        matches!(step.events.first(), Some(Event::Opened { .. })),
        "{step:?}"
    );
    adapter
}

fn first(step: &Step) -> Value {
    serde_json::from_slice(&step.writes[0].bytes).expect("command")
}

#[tokio::test]
async fn review_the_next_instruction_waits_for_a_matching_session() {
    for family in [Family::Pi, Family::Omp] {
        for same in [false, true] {
            let mut adapter = open(family);
            let f = Fixture::new();
            f.running("a").await;
            let prompt = first(&adapter.step(Input::Do(Command::Instruct {
                id: "first".into(),
                content: said_text("first"),
                settings: Default::default(),
            })));
            let sent = feed(
                &mut *adapter,
                json!({"type":"response","id":prompt["id"],"command":"prompt","success":true,"data":{"disposition":"started"}}),
            );
            f.apply("a", sent.events.into_iter().map(event).collect())
                .await;
            if family == Family::Omp {
                let started = feed(&mut *adapter, json!({"type":"agent_start"}));
                f.apply("a", started.events.into_iter().map(event).collect())
                    .await;
            }
            asked(&f, "a", "next", SubmitHow::Queue).await;
            let ended = if family == Family::Pi {
                feed(
                    &mut *adapter,
                    json!({"type":"agent_settled","aborted":false}),
                )
            } else {
                feed(&mut *adapter, json!({"type":"agent_end","yielded":true}));
                feed(
                    &mut *adapter,
                    json!({"type":"prompt_result","id":prompt["id"],"status":"completed"}),
                )
            };
            let query = first(&ended);
            f.apply("a", ended.events.into_iter().map(event).collect())
                .await;
            assert_eq!(send_next(&f, "a").await, None);
            let id = if same { ID } else { "changed" };
            let result = feed(
                &mut *adapter,
                json!({"type":"response","id":query["id"],"command":query["type"],"success":true,"data":{"sessionId":id}}),
            );
            f.apply("a", result.events.into_iter().map(event).collect())
                .await;
            assert_eq!(
                queue(&f, "a").await.paused,
                (!same).then_some(PauseReason::Failed)
            );
            assert_eq!(send_next(&f, "a").await, same.then(|| "next".to_owned()));
        }
    }
}

#[tokio::test]
async fn review_secret_presets_never_reach_the_timeline() {
    for family in [Family::Pi, Family::Omp] {
        let mut adapter = open(family);
        let f = Fixture::new();
        f.running("a").await;
        let mut line = json!({"type":"extension_ui_request","id":"secret","method":"editor","prefill":"private-preset","secret":true});
        if family == Family::Omp {
            line["method"] = "form".into();
            line["html"]="<input type=password name=p value=private-preset><input name=t value=private-preset>".into();
        }
        let step = feed(&mut *adapter, line);
        f.apply("a", step.events.into_iter().map(event).collect())
            .await;
        let (_, request) = super::super::requests_tests::request(&f, "a", "g1-secret").await;
        let devbox_harness::model::ChatAsk::Question { fields, .. } = request.ask else {
            panic!()
        };
        assert!(
            !fields.is_empty()
                && fields
                    .iter()
                    .all(|field| field.secret && field.preset.is_empty())
        );
        assert!(
            f.dump("a")
                .await
                .iter()
                .all(|row| !row.contains("private-preset"))
        );
    }
}

#[test]
fn review_returning_a_rewrite_after_an_extension_message_is_not_delivery() {
    for family in [Family::Pi, Family::Omp] {
        let mut adapter = open(family);
        let prompt = first(&adapter.step(Input::Do(Command::Instruct {
            id: "first".into(),
            content: said_text("first"),
            settings: Default::default(),
        })));
        let a = adapter.as_mut();
        feed(
            a,
            json!({"type":"response","id":prompt["id"],"command":"prompt","success":true,"data":{"disposition":"started"}}),
        );
        feed(a, json!({"type":"agent_start"}));
        let said =
            |body: &str| json!({"type":"message_start","message":{"role":"user","content":body}});
        feed(a, said("first"));
        let steer = first(&a.step(Input::Do(Command::Steer {
            id: "steer".into(),
            content: said_text("A"),
            turn: "g1-t1".into(),
        })));
        let queued = |texts: &[&str]| json!({"type":"queue_update","steering":texts,"followUp":[]});
        feed(a, queued(&["E"]));
        feed(a, queued(&["E", "A rewritten"]));
        feed(
            a,
            json!({"type":"response","id":steer["id"],"command":steer["type"],"success":true,"data":{"disposition":"queued"}}),
        );
        feed(a, queued(&["A rewritten"]));
        let message = feed(a, said("E"));
        assert!(
            !message
                .events
                .iter()
                .any(|event| matches!(event, Event::Accepted { .. }))
        );
        let stop = first(&a.step(Input::Do(Command::Interrupt {
            turn: "g1-t1".into(),
        })));
        let result = feed(
            a,
            json!({"type":"response","id":stop["id"],"command":stop["type"],"success":true,
            "data":{"steering":["A rewritten"],"followUp":[]}}),
        );
        assert_eq!(
            result.events,
            [Event::Unconfirmed {
                instruction: "steer".into()
            }],
            "{family:?}"
        );
    }
}

#[tokio::test]
async fn review_an_ambiguous_steer_stays_unconfirmed_after_the_turn() {
    let f = Fixture::new();
    answering(&f, "a", false).await;
    asked(&f, "a", "s", SubmitHow::Steer { turn: "t1".into() }).await;
    let waiting = event(Event::Waiting {
        instruction: "s".into(),
    });
    let uncertain = event(Event::Unconfirmed {
        instruction: "s".into(),
    });
    f.apply("a", vec![waiting, uncertain, completed("t1")])
        .await;
    assert_eq!(f.instruction("s").await.state, InstructionState::Unknown);
}
