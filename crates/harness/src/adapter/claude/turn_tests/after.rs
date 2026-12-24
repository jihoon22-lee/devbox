//! What follows a result: output, counts, the question and forgetting.

use super::*;

#[test]
fn a_command_without_a_turn_leaves_its_output() {
    let output = |is_error: bool, status| {
        let body = ChatItemBody::Tool {
            name: "/cost".into(),
            server: None,
            input: String::new(),
            output: ChatOutput {
                text: "spent".into(),
                left_out: 0,
            },
            status,
        };
        (is_error, "spent", vec![item("one/output", None, body)])
    };
    for (is_error, said, mut wanted) in [
        output(false, ItemStatus::Done),
        output(true, ItemStatus::Failed),
        (false, "", vec![]),
    ] {
        let mut drive = given("one", slash("cost", "secret-argument"));
        drive.line(&life("one", "started"));
        assert!(!drive.adapter.save().state.contains("secret-argument"));
        let step = drive.line(&result(json!({"is_error": is_error, "result": said})));
        wanted.push(finished("one"));
        assert_eq!(step.events, wanted, "{is_error} {said}");
    }
}

#[test]
fn the_count_goes_on_from_the_former_process() {
    let lines = trace("e32_tokens");
    let id = "00000004-0000-4000-8000-000000000004";
    let mut open = open_of("/w");
    open.tokens = Some(TokenCount {
        input: 10,
        output: 2,
        cache_read: 1,
        cache_write: 1,
    });
    let mut drive = Drive::opened(open);
    drive.command(instruct(id, text("x")));
    let step = drive.line(&lines[84]["msg"]);
    assert!(step.events.contains(&tokens(13, 5, 1, 1)), "{step:?}");

    drive.command(instruct("two", text("x")));
    drive.line(&life("two", "started"));
    let step = drive.line(&result(json!({"model_usage_since_last_result": {}})));
    assert_eq!(step.events, [completed("g1-t2")]);
}

#[test]
fn a_question_waits_for_its_answer() {
    let asked = |drive: &Drive| {
        let requests = drive.requests();
        let asks = |r: &&Value| r["subtype"] == "get_context_usage";
        requests.iter().filter(asks).count()
    };
    let turn = |drive: &mut Drive| {
        drive.line(&requesting(&[]));
        drive.line(&result(json!({})));
    };
    let mut drive = opened();
    turn(&mut drive);
    turn(&mut drive);
    assert_eq!(asked(&drive), 1);
    assert_eq!(
        drive.sent.last().expect("a line")["request"],
        json!({"subtype": "get_context_usage", "detail": "summary"})
    );
    let step = drive.reply(
        "get_context_usage",
        json!({"totalTokens": 7, "maxTokens": 9}),
    );
    let context = Event::Context {
        used: Some(7),
        size: Some(9),
    };
    assert_eq!(step.events, [context]);
    turn(&mut drive);
    assert_eq!(asked(&drive), 2);
    assert_eq!(drive.error("get_context_usage", "no"), Step::default());
    drive.input(Input::Close);
    turn(&mut drive);
    assert_eq!(asked(&drive), 2);
}

#[test]
fn what_is_over_is_forgotten() {
    let mut drive = opened();
    let turn = |drive: &mut Drive, n: u32| {
        let id = format!("instruction-{n:04}");
        drive.command(instruct(&id, text("hi")));
        drive.line(&life(&id, "queued"));
        drive.line(&life(&id, "started"));
        drive.line(&said(json!({"user_message_uuids": [id]})));
        drive.line(
            &json!({"type": "assistant", "session_id": ID, "message": {"id": "msg_2",
            "content": [{"type": "tool_use", "id": "toolu_1", "name": "Bash",
                "input": {"command": "echo forgotten"}}]}}),
        );
        drive.line(
            &json!({"type": "user", "session_id": ID, "message": {"content":
            [{"type": "tool_result", "tool_use_id": "toolu_1", "content": "forgotten"}]}}),
        );
        drive.line(&result(json!({"user_message_uuids": [id],
            "model_usage_since_last_result": {"m": {"inputTokens": 1}}})));
        drive.line(&life(&id, "completed"));
        drive.reply(
            "get_context_usage",
            json!({"totalTokens": 7, "maxTokens": 9}),
        );
    };
    turn(&mut drive, 0);
    let first = drive.adapter.save().state.len();
    for n in 1..1000 {
        turn(&mut drive, n);
    }
    let saved = drive.adapter.save().state;
    assert!(saved.len() <= first + 64, "{first} {saved}");
    assert!(!saved.contains("instruction-"), "{saved}");
    assert!(!saved.contains("echo forgotten"), "{saved}");
}

#[test]
fn a_question_that_did_not_arrive_is_asked_again() {
    let mut drive = opened();
    drive.line(&requesting(&[]));
    let step = drive.unconfirmed(Input::Do(Command::Compact));
    assert_eq!(step.writes, []);
    let step = drive.unconfirmed(crate::adapter::claude::replay::out(
        result(json!({})).to_string().as_bytes(),
    ));
    let asked = step.writes[0].id;
    drive.input(Input::NotWritten(asked));
    drive.line(&requesting(&[]));
    let step = drive.line(&result(json!({})));
    assert_eq!(step.writes.len(), 1, "{step:?}");
}
