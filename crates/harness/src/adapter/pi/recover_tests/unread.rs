//! Lines of the tool that nobody can read, such as those of a wrapper or of a program it runs.

use super::*;

/// One line that says nothing to us.
fn noise(drive: &mut Drive) -> Step {
    drive.line(Stream::Out, "Now using node v24.18.0")
}

fn events(run: &Recorded) -> Vec<Event> {
    let steps = run.drive.trace.iter();
    steps.flat_map(|(_, step)| step.events.clone()).collect()
}

#[test]
fn a_line_nobody_reads_changes_nothing_of_a_turn_a_card_or_a_stop() {
    let mut whole = Recorded::new("abort_question");
    whole.play(4..=53);
    // The turn runs, the question is open, the stop is written, and the call has ended.
    for at in [17, 19, 20, 24] {
        let mut run = Recorded::new("abort_question");
        run.play(4..=at);
        let before = events(&run).len();
        let asked = noise(&mut run.drive);
        assert_eq!(types(&asked), ["get_state"], "{at}");
        let step = run.answer(&asked, now(true));
        assert!(step.writes.is_empty(), "{at}: {step:?}");
        assert_eq!(events(&run).len(), before, "{at}");
        run.play(at + 1..=53);
        assert_eq!(events(&run), events(&whole), "{at}");
    }

    let mut run = Recorded::new("abort_question");
    run.play(4..=19);
    let asked = noise(&mut run.drive);
    run.answer(&asked, now(true));
    let choice = ChatChoice::Accept;
    let answer = Command::Answer {
        request: format!("g1-{}", run.lines[18]["msg"]["id"].as_str().expect("an id")),
        answer: ChatAnswer::Choice { choice },
    };
    let step = command(&mut run.drive, answer);
    assert_eq!(types(&step), ["extension_ui_response"]);
}

#[test]
fn many_such_lines_ask_twice_at_most_until_an_answer_comes() {
    let mut run = Recorded::new("turn");
    run.play(4..=20);
    let first = noise(&mut run.drive);
    let second = noise(&mut run.drive);
    assert_eq!(
        [types(&first), types(&second)],
        [["get_state"], ["get_state"]]
    );
    for _ in 0..20 {
        assert_eq!(noise(&mut run.drive), Step::default());
    }
    // The answers may be among lines that the daemon lost, and those are not many.
    assert_eq!(types(&run.drive.step(Input::Lost)), ["get_state"]);

    // The first of the answers was one of those lines.
    let mut run = Recorded::new("turn");
    run.play(4..=20);
    noise(&mut run.drive);
    let second = noise(&mut run.drive);
    let asked = run.answer(&second, now(false));
    assert_eq!(types(&asked), ["get_last_assistant_text"]);
    assert_eq!(types(&noise(&mut run.drive)), ["get_state"]);
    let step = run.answer(&asked, json!({"text": "All done."}));
    assert_eq!(ended(&step), &TurnEnd::Quiet);
}

/// A program wrote without a line end, so the answers of the tool stuck to its text.
#[test]
fn a_broken_answer_lets_one_more_question_go() {
    let mut run = Recorded::new("turn");
    run.play(4..=20);
    let first = noise(&mut run.drive);
    let second = noise(&mut run.drive);
    assert_eq!(noise(&mut run.drive), Step::default());
    for asked in [first, second] {
        let id = sent(&asked)[0]["id"].clone();
        let answer = json!({"id": id, "type": "response", "command": "get_state"});
        let step = run.drive.line(Stream::Out, format!("50%{answer}"));
        assert_eq!(types(&step), ["get_state"], "{id}");
        assert_eq!(noise(&mut run.drive), Step::default(), "{id}");
    }
}

#[test]
fn what_a_wrapper_says_first_leaves_a_changed_steer_ours() {
    for first in [
        None,
        Some(Input::Lost),
        Some(Input::TooLong {
            stream: Stream::Out,
        }),
    ] {
        let mut drive = Drive::new(open());
        let lost = first.is_some();
        noise(&mut drive);
        first.map(|first| drive.step(first));
        drive.told(state(FRESH, "/sessions/s.jsonl", 0));
        begun(&mut drive, "i1", "go");
        fed(&mut drive, json!({"type": "agent_start"}));
        let said = |text: &str| json!({"type": "message_start", "message": {"role": "user", "content": text}});
        fed(&mut drive, said("go"));
        let content = ChatContent::Text {
            text: "plain".into(),
            images: vec![],
        };
        let (id, turn) = ("s1".into(), String::new());
        let steered = command(&mut drive, Command::Steer { id, turn, content });
        let queued =
            |texts: &[&str]| json!({"type": "queue_update", "steering": texts, "followUp": []});
        // An extension of Pi changed the text.
        fed(&mut drive, queued(&["CHANGED plain"]));
        fed(
            &mut drive,
            response(&steered, json!({"disposition": "queued"})),
        );
        fed(&mut drive, queued(&[]));
        let step = fed(&mut drive, said("CHANGED plain"));
        assert_eq!(step.events, [accepted("s1")], "{lost}");
    }
}
