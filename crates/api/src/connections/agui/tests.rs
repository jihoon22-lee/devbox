use super::*;

mod http;

fn initial() -> ExternalSnapshot {
    ExternalSnapshot {
        thread_id: Some("thread".into()),
        run_id: Some("current".into()),
        ..Default::default()
    }
}

fn start() -> Value {
    json!({"type":"RUN_STARTED","threadId":"thread","runId":"current","protocolVersion":"1.0"})
}

fn finish() -> Value {
    json!({"type":"RUN_FINISHED","threadId":"thread","runId":"current"})
}

fn input() -> ExternalInput {
    ExternalInput {
        message: "check".into(),
        answers: Vec::new(),
    }
}

fn parse(events: &[Value]) -> Result<ExternalSnapshot, ExternalFault> {
    let mut stream = Stream::new(initial());
    for event in events {
        stream.accept(&event.to_string())?;
    }
    stream.finish()
}

fn interrupted() -> ExternalSnapshot {
    let mut end = finish();
    end["outcome"] = json!({"type":"interrupt","interrupts":[
        {"id":"confirm","reason":"approval","message":"continue?","responseSchema":{"type":"boolean"}},
        {"id":"note","reason":"question","expiresAt":"1970-01-01T01:00:01+01:00"}
    ]});
    let mut prior = parse(&[start(), end]).expect("interrupt");
    prior.run_id = Some("prev".into());
    prior
}

fn resume() -> ExternalInput {
    ExternalInput {
        message: String::new(),
        answers: vec![
            ExternalAnswer {
                id: "note".into(),
                cancelled: true,
                payload: None,
            },
            ExternalAnswer {
                id: "confirm".into(),
                cancelled: false,
                payload: Some("false".into()),
            },
        ],
    }
}

#[test]
fn resume_requires_complete_distinct_answers_and_allows_abandoning_an_expired_prompt() {
    let prior = interrupted();
    assert_eq!(prior.state, ExternalState::InputRequired);
    assert!(prior.interrupts[0].detail.contains("continue?"));
    assert!(prior.interrupts[0].detail.contains("boolean"));
    let validate_at = |input: &ExternalInput, now| validate(input, Some(&prior), now);
    assert_eq!(validate_at(&resume(), 1000), Ok(()));
    let mut expiry = resume();
    expiry.answers[0].cancelled = false;
    expiry.answers[0].payload = Some(r#""late""#.into());
    assert_eq!(validate_at(&expiry, 999), Ok(()));
    assert_eq!(validate_at(&expiry, 1000), Err(ExternalFault::Expired));
    for change in [
        "omit",
        "duplicate",
        "unknown",
        "extra",
        "blank",
        "null",
        "malformed",
        "ambiguous",
        "cancelled",
    ] {
        let mut bad = resume();
        match change {
            "omit" => {
                bad.answers.pop();
            }
            "duplicate" => bad.answers[0].id = "confirm".into(),
            "unknown" => bad.answers[0].id = "absent".into(),
            "extra" => bad.message = "unreviewed".into(),
            "blank" => bad.answers[1].payload = None,
            "null" => bad.answers[1].payload = Some("null".into()),
            "malformed" => bad.answers[1].payload = Some("{".into()),
            "ambiguous" => bad.answers[1].payload = Some(r#"{"ok":true,"ok":false}"#.into()),
            _ => bad.answers[0].payload = Some("false".into()),
        }
        assert_eq!(
            validate_at(&bad, 999),
            Err(ExternalFault::Invalid),
            "{change}"
        );
    }
    assert!(validate(&resume(), None, 0).is_err());
    assert!(validate(&input(), Some(&prior), 0).is_err());
}

#[test]
fn reconstructs_interleaved_explicit_messages_and_chunked_calls_without_executing_them() {
    let result = parse(&[
        start(),
        json!({"type":"TEXT_MESSAGE_START","messageId":"m"}),
        json!({"type":"TEXT_MESSAGE_CONTENT","messageId":"m","delta":"first"}),
        json!({"type":"TOOL_CALL_CHUNK","toolCallId":"t","toolCallName":"fetch","delta":"{"}),
        json!({"type":"TOOL_CALL_CHUNK","delta":"}"}),
        json!({"type":"TOOL_CALL_RESULT","toolCallId":"t","messageId":"tr","role":"tool","content":[
            {"type":"text","text":"result"},{"type":"image","source":{"type":"url","value":"https://invalid.test"}}
        ]}),
        json!({"type":"TEXT_MESSAGE_CONTENT","messageId":"m","delta":" second"}),
        json!({"type":"TEXT_MESSAGE_END","messageId":"m"}),
        json!({"type":"FUTURE_EVENT","value":1}),
        json!({"type":"REASONING_START","messageId":"span"}),
        json!({"type":"REASONING_MESSAGE_CHUNK","messageId":"r","delta":"thought"}),
        json!({"type":"REASONING_END","messageId":"span"}),
        finish(),
    ]).expect("valid frames");
    assert_eq!(result.state, ExternalState::Completed);
    let by = |kind| {
        result
            .events
            .iter()
            .find(|event| event.kind == kind)
            .expect("event")
    };
    assert_eq!(by(ExternalEventKind::Answer).text, "first second");
    assert_eq!(by(ExternalEventKind::Tool).text, "{}");
    assert_eq!(by(ExternalEventKind::ToolResult).text, "result");
    assert_eq!(by(ExternalEventKind::Reasoning).text, "thought");
    assert!(
        !serde_json::to_string(&result)
            .expect("snapshot")
            .contains("invalid.test")
    );
}

#[test]
fn rejects_wrong_identity_and_malformed_or_unbalanced_events_before_completion() {
    assert_eq!(parse(&[start()]), Err(ExternalFault::Disconnected));
    let open = json!({"type":"TEXT_MESSAGE_START","messageId":"m"});
    let chunk = json!({"type":"TEXT_MESSAGE_CHUNK","messageId":"m","delta":"A"});
    for events in [
        vec![finish()],
        vec![start(), start()],
        vec![
            start(),
            json!({"type":"RUN_FINISHED","threadId":"other","runId":"current"}),
        ],
        vec![
            start(),
            json!({"type":"RUN_FINISHED","threadId":"thread","runId":"old"}),
        ],
        vec![start(), open.clone(), finish()],
        vec![start(), open.clone(), open, finish()],
        vec![
            start(),
            json!({"type":"TEXT_MESSAGE_CONTENT","messageId":"unknown","delta":"x"}),
            finish(),
        ],
        vec![
            start(),
            json!({"type":"TOOL_CALL_CHUNK","toolCallId":"t"}),
            finish(),
        ],
        vec![
            start(),
            json!({"type":"TEXT_MESSAGE_CHUNK","delta":"missing ID"}),
            finish(),
        ],
        vec![
            start(),
            chunk.clone(),
            json!({"type":"TEXT_MESSAGE_CHUNK","role":"user"}),
            finish(),
        ],
        vec![
            start(),
            chunk.clone(),
            json!({"type":"TEXT_MESSAGE_END","messageId":"m"}),
            finish(),
        ],
        vec![
            start(),
            json!({"type":"STEP_STARTED","stepName":"never closed"}),
            finish(),
        ],
        vec![
            start(),
            json!({"type":"REASONING_END","messageId":"none"}),
            finish(),
        ],
        vec![
            start(),
            json!({"type":"TOOL_CALL_RESULT","messageId":"m","toolCallId":"x","content":{}}),
            finish(),
        ],
        vec![
            start(),
            json!({"type":"STATE_DELTA","delta":[{"op":"replace","path":"invalid"}]}),
            finish(),
        ],
        vec![
            start(),
            json!({"type":"TEXT_MESSAGE_CHUNK","messageId":"m","role":null}),
            finish(),
        ],
        vec![start(), finish(), chunk],
    ] {
        assert_eq!(parse(&events), Err(ExternalFault::Protocol));
    }
    for outcome in [
        Value::Null,
        json!({"type":"interrupt","interrupts":[]}),
        json!({"type":"interrupt","interrupts":[{"id":"ask"}]}),
        json!({"type":"interrupt","interrupts":[{"id":"a","reason":"1"},{"id":"a","reason":"2"}]}),
    ] {
        let mut end = finish();
        end["outcome"] = outcome;
        assert_eq!(parse(&[start(), end]), Err(ExternalFault::Protocol));
    }
}

#[test]
fn a_future_outcome_is_stripped_with_a_warning_and_the_default_success_state() {
    // AG-UI 1.0, Runs and Steps. An unrecognised outcome becomes absent.
    let mut end = finish();
    end["outcome"] = json!({"type":"unknown_future_variant","description":"not for display"});
    let message = json!({"type":"TEXT_MESSAGE_CHUNK","messageId":"m","delta":"answer"});
    let completed = parse(&[start(), message, end]).expect("valid run");
    assert_eq!(completed.state, ExternalState::Completed);
    assert_eq!(completed.events[0].text, "answer");
    assert!(
        completed.events.iter().any(
            |event| event.kind == ExternalEventKind::System && event.text.contains("종료 사유")
        )
    );
    let visible = serde_json::to_string(&completed).expect("snapshot");
    assert!(!visible.contains("not for display") && !visible.contains("unknown_future_variant"));
}

#[test]
fn failed_and_cancelled_are_terminal_and_preserve_already_delivered_content() {
    let error = json!({"type":"RUN_ERROR","message":"failed"});
    assert_eq!(
        parse(std::slice::from_ref(&error))
            .expect("early error")
            .state,
        ExternalState::Failed
    );
    let partial = json!({"type":"TEXT_MESSAGE_CHUNK","messageId":"m","delta":"partial"});
    let failed = parse(&[start(), partial.clone(), finish(), error]).expect("late error");
    assert_eq!(failed.state, ExternalState::Failed);
    assert_eq!(failed.events[0].text, "partial");
    let mut end = finish();
    end["outcome"] = json!({"type":"cancelled"});
    let cancelled = parse(&[start(), partial, end]).expect("cancelled");
    assert_eq!(cancelled.state, ExternalState::Canceled);
    assert_eq!(cancelled.events[0].text, "partial");
}

#[test]
fn encodes_completed_local_turns_as_parseable_bounded_events() {
    use ExternalEventKind::*;
    let local = [
        (User, None, None, "question"),
        (Tool, Some("call"), Some("test"), "{}"),
        (ToolResult, Some("call"), None, "ok"),
        (Progress, None, None, "summary"),
        (Answer, None, None, "answer"),
    ]
    .map(|(kind, id, name, text)| ExternalEvent {
        kind,
        id: id.map(str::to_owned),
        name: name.map(str::to_owned),
        text: text.to_owned(),
    });
    let encoded = replay("thread", "current", &local).expect("local replay");
    let decoded: Vec<Value> = encoded
        .iter()
        .map(|s| serde_json::from_str(s).expect("event"))
        .collect();
    assert_eq!(decoded.first().expect("start")["type"], "RUN_STARTED");
    assert_eq!(decoded.last().expect("end")["type"], "RUN_FINISHED");
    let result = parse(&decoded).expect("round trip");
    for event in &local {
        assert!(
            result
                .events
                .iter()
                .any(|e| e.kind == event.kind && e.text == event.text)
        );
    }
    let mut large = local[0].clone();
    large.text = "x".repeat(MAX_SNAPSHOT);
    assert_eq!(
        replay("thread", "current", &[large]),
        Err(ExternalFault::TooLarge)
    );
}

#[test]
fn parallel_subagents_do_not_close_or_steal_each_others_chunk_streams() {
    let mut frames = vec![start()];
    for key in ["a", "b"] {
        frames.push(json!({"type":"SUBAGENT_STARTED","subagentRunId":key,"name":"worker"}));
        frames.push(json!({"type":"TEXT_MESSAGE_CHUNK","messageId":key,"subagentRunId":key,"delta":"first"}));
    }
    let mut stream = Stream::new(initial());
    for frame in &frames {
        stream.accept(&frame.to_string()).expect("parallel opener");
    }
    assert_eq!(
        stream.accept(r#"{"type":"TEXT_MESSAGE_CHUNK","delta":"ambiguous"}"#),
        Err(ExternalFault::Protocol)
    );
    for key in ["a", "b"] {
        frames.push(json!({"type":"TEXT_MESSAGE_CHUNK","messageId":key,"delta":key}));
        frames.push(json!({"type":"SUBAGENT_FINISHED","subagentRunId":key}));
    }
    frames.push(finish());
    let result = parse(&frames).expect("independent lanes");
    for key in ["a", "b"] {
        assert!(
            result
                .events
                .iter()
                .any(|e| e.kind == ExternalEventKind::Answer && e.text == format!("first{key}"))
        );
    }
}

#[test]
fn checks_data_budgets_and_does_not_copy_echoed_request_material_into_history() {
    let mut first = start();
    first["input"] = json!({"threadId":"thread","runId":"current","messages":[
        {"id":"user","role":"user","content":"private fixture"}
    ]});
    let snapshot = parse(&[first.clone(), finish()]).expect("echo");
    assert!(snapshot.events.is_empty());
    first["input"]["runId"] = json!("other");
    assert_eq!(parse(&[first, finish()]), Err(ExternalFault::Protocol));
    let oversized = json!({"type":"STATE_SNAPSHOT","snapshot":"x".repeat(MAX_SNAPSHOT)});
    assert_eq!(
        parse(&[start(), oversized, finish()]),
        Err(ExternalFault::TooLarge)
    );
    let mut events = vec![start()];
    let rows = (0..=MAX_EVENTS).map(|i| json!({"type":"CUSTOM","name":"step","value":i}));
    events.extend(rows);
    assert_eq!(parse(&events), Err(ExternalFault::TooLarge));
}

#[test]
fn json_patch_preserves_extension_members_and_validates_required_members() {
    let delta = json!([
        {"op":"replace","path":"/record","value":null,"audit":{"labels":["a","b"]}},
        {"op":"copy","from":"/record","path":"/copy","version":2},
        {"op":"remove","path":"/old","extension":null}
    ]);
    let state = json!({"type":"STATE_DELTA","delta":delta});
    let activity =
        json!({"type":"ACTIVITY_DELTA","messageId":"m","activityType":"test","patch":delta});
    let output = parse(&[start(), state, activity, finish()]).expect("extension members");
    assert_eq!(output.events.len(), 2);
    for item in output.events {
        assert_eq!(
            serde_json::from_str::<Value>(&item.text).expect("preserved patch"),
            delta
        );
    }
    for invalid in [
        json!({"op":"replace","path":"/x","extra":"not a value"}),
        json!({"op":"copy","path":"/x","from":"bad","version":2}),
    ] {
        assert_eq!(
            shape::patch(&json!([invalid])),
            Err(ExternalFault::Protocol)
        );
    }
}
