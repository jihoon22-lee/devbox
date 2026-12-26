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
                images: vec![],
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
            let steer = SubmitInstruction {
                id: "a".into(),
                request_id: "late".into(),
                generation: 1,
                content: said_text("private"),
                how: SubmitHow::Steer {
                    turn: current(&f).await.expect("the actor still shows it"),
                },
                trust: None,
                stop_running: false,
                confirmed: None,
            };
            let request = crate::chat::actor::Ask::submit_to(
                steer,
                FEATURES,
                f.svc.paths.clone(),
                Some(&*adapter),
            );
            f.write("a", move |tx, chat, task| {
                assert!(matches!(
                    (request.act)(tx, chat, task, true),
                    Err(Refusal::Domain(AgentsError::TurnOver {}))
                ));
                assert!(chats::instruction(tx, "late")?.is_none());
                Ok(())
            })
            .await;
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
    for early in [false, true] {
        for family in [Family::Pi, Family::Omp] {
            let mut adapter = open(family);
            let prompt = first(&adapter.step(Input::Do(Command::Instruct {
                id: "first".into(),
                content: said_text("first"),
                images: vec![],
                settings: Default::default(),
            })));
            let a = adapter.as_mut();
            feed(
                a,
                json!({"type":"response","id":prompt["id"],"command":"prompt","success":true,"data":{"disposition":"started"}}),
            );
            feed(a, json!({"type":"agent_start"}));
            let said = |body: &str| json!({"type":"message_start","message":{"role":"user","content":body}});
            feed(a, said("first"));
            let steer = first(&a.step(Input::Do(Command::Steer {
                id: "steer".into(),
                content: said_text("A"),
                turn: "g1-t1".into(),
            })));
            let queued =
                |texts: &[&str]| json!({"type":"queue_update","steering":texts,"followUp":[]});
            feed(a, queued(&["E"]));
            let early_message = if early {
                feed(a, queued(&[]));
                let message = feed(a, said("E"));
                feed(a, queued(&["A rewritten"]));
                Some(message)
            } else {
                feed(a, queued(&["E", "A rewritten"]));
                None
            };
            feed(
                a,
                json!({"type":"response","id":steer["id"],"command":steer["type"],"success":true,"data":{"disposition":"queued"}}),
            );
            feed(a, queued(&["A rewritten"]));
            let message = early_message.unwrap_or_else(|| feed(a, said("E")));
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
}
async fn apply_step(f: &Fixture, step: Step) {
    f.apply("a", step.events.into_iter().map(event).collect())
        .await;
}
async fn confirm(f: &Fixture, adapter: &mut dyn Adapter, query: &Value) {
    let reply = json!({"type":"response","id":query["id"],"command":query["type"],"success":true,"data":{"sessionId":ID}});
    apply_step(f, feed(adapter, reply)).await;
}
async fn current(f: &Fixture) -> Option<String> {
    f.write("a", |_, chat, _| {
        Ok(chat.record.turn.as_ref().map(|t| t.id.clone()))
    })
    .await
}

#[tokio::test]
async fn look_a_compaction_without_a_start_leaves_no_open_turn() {
    for family in [Family::Pi, Family::Omp] {
        let mut adapter = open(family);
        let f = Fixture::new();
        f.running("a").await;
        f.write("a", |_, chat, _| {
            chat.record.compacting = Some(1);
            Ok(())
        })
        .await;
        let compact = first(&adapter.step(Input::Do(Command::Compact)));
        let step = feed(
            &mut *adapter,
            json!({"type":"response","id":compact["id"],"command":"compact","success":true,"data":{}}),
        );
        let query = first(&step);
        apply_step(&f, step).await;
        confirm(&f, &mut *adapter, &query).await;
        assert_eq!(current(&f).await, None);
        assert!(
            f.write("a", |_, chat, _| Ok(chat.record.compacting.is_none()))
                .await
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

#[tokio::test]
async fn look_two_quick_turns_stay_ordered_through_the_actor() {
    for family in [Family::Pi, Family::Omp] {
        for backwards in [false, true] {
            let mut adapter = open(family);
            let f = Fixture::new();
            f.running("a").await;
            let mut checks = vec![];
            for i in 0..2 {
                apply_step(&f, feed(&mut *adapter, json!({"type":"agent_start"}))).await;
                if i == 0 {
                    asked(&f, "a", "next", SubmitHow::Queue).await;
                }
                let line = if family == Family::Pi {
                    json!({"type":"agent_settled","aborted":false})
                } else {
                    json!({"type":"agent_end","yielded":true})
                };
                let step = feed(&mut *adapter, line);
                checks.push(first(&step));
                apply_step(&f, step).await;
            }
            if backwards {
                checks.reverse();
            }
            confirm(&f, &mut *adapter, &checks[0]).await;
            let expected = if backwards { "g1-t1" } else { "g1-t2" };
            assert_eq!(current(&f).await.as_deref(), Some(expected));
            assert_eq!(send_next(&f, "a").await, None);
            confirm(&f, &mut *adapter, &checks[1]).await;
            assert_eq!(current(&f).await, None);
            assert_eq!(send_next(&f, "a").await.as_deref(), Some("next"));
        }
    }
}

#[tokio::test]
async fn look_a_sensitive_number_and_its_answer_do_not_reach_storage() {
    use devbox_harness::model::{ChatAnswer, FieldAnswer};
    let mut adapter = open(Family::Omp);
    let f = Fixture::new();
    f.running("a").await;
    let line = json!({"type":"extension_ui_request","id":"pin","method":"form","secret":true,
        "html":"<input name=pin type=number value=123456>"});
    apply_step(&f, feed(&mut *adapter, line)).await;
    let answer = ChatAnswer::Fields {
        fields: vec![FieldAnswer {
            name: "pin".into(),
            values: vec!["876543".into()],
        }],
    };
    let result = super::super::requests_tests::answer(&f, "a", "g1-pin", answer).await;
    assert!(matches!(result, Ok(Some(Command::Answer { .. }))));
    let rows = f.dump("a").await;
    assert!(
        rows.iter()
            .all(|row| !row.contains("123456") && !row.contains("876543"))
    );
}
