//! Lines of the tool that nobody can read, such as those of a wrapper or of a program it runs.

use super::*;
use crate::model::{ChatAnswer, ChatChoice};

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
    let mut whole = Recorded::new("stop_approval");
    whole.play(3..=53);
    // The turn runs, the card is open, the stop is written, and the stop has closed the card.
    for at in [17, 19, 20, 23] {
        let mut run = Recorded::new("stop_approval");
        run.play(3..=at);
        let before = events(&run).len();
        let asked = noise(&mut run.drive);
        assert_eq!(types(&asked), ["get_state"], "{at}");
        let (step, _) = run.answer(&asked, now(true, false));
        assert!(step.writes.is_empty(), "{at}: {step:?}");
        assert_eq!(events(&run).len(), before, "{at}");
        for next in at + 1..=53 {
            run.play(next..=next);
            let (_, step) = run.drive.trace.last().expect("a step").clone();
            // Asked once more at the end of the stopped run, which omp has not settled yet.
            if types(&step) == ["get_state"] {
                run.answer(&step, now(false, false));
            }
        }
        assert_eq!(events(&run), events(&whole), "{at}");
    }

    let mut run = Recorded::new("stop_approval");
    run.play(3..=19);
    let asked = noise(&mut run.drive);
    run.answer(&asked, now(true, false));
    let choice = ChatChoice::AllowOnce;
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
    run.play(3..=64);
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
    run.play(3..=64);
    noise(&mut run.drive);
    let second = noise(&mut run.drive);
    let (asked, _) = run.answer(&second, rests());
    assert_eq!(types(&asked), ["get_last_assistant_text"]);
    assert_eq!(types(&noise(&mut run.drive)), ["get_state"]);
    let (_, said) = run.answer(&asked, json!({"text": "All done."}));
    assert_said(&said, &["end Quiet"]);
}

/// A program wrote without a line end, so the answers of the tool stuck to its text.
#[test]
fn a_broken_answer_lets_one_more_question_go() {
    let mut run = Recorded::new("turn");
    run.play(3..=64);
    let first = noise(&mut run.drive);
    let second = noise(&mut run.drive);
    assert_eq!(noise(&mut run.drive), Step::default());
    for asked in [first, second] {
        let id = written(&asked)[0]["id"].clone();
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
        let ready = json!({"type": "ready", "supportedProtocolVersions": [1, 2]});
        fed(&mut drive, ready);
        drive.told(state(FRESH));
        let sent = instruct(&mut drive, "i1", "go");
        fed(&mut drive, response(&sent));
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
        // An extension of omp changed the text.
        fed(&mut drive, queued(&["CHANGED plain"]));
        fed(&mut drive, response(&steered));
        fed(&mut drive, queued(&[]));
        let step = fed(&mut drive, said("CHANGED plain"));
        let instruction = "s1".into();
        assert_eq!(step.events, [Event::Accepted { instruction }], "{lost}");
    }
}
