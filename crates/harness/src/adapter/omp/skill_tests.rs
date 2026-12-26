//! Skills, which omp says in messages of their own, against the recorded runs.

use super::open_tests::{Drive, written};
use super::steer_tests::state_answered;
use super::turn_tests::read::{chat, command, fed, instruct_with, reads, recorded, response, told};
use crate::adapter::*;
use crate::model::ChatItemBody;
use serde_json::{Value, json};

/// The notice of a skill's text, which omp says for itself.
const SKILL: &str = "a closed notice Info Tool […SKILL_FIRST_LINE…SKILL_LAST_LINE…";

/// A skill has no `user` message: omp says its text in one of its own, and that says it has it.
#[test]
fn a_skill_is_accepted_when_omp_says_its_text() {
    let idle: &[&str] = &["accepted i8", SKILL];
    reads("skill_idle", false, &[(12, idle), (14, &[])]);
    let steer: &[&str] = &["accepted s23", SKILL];
    reads(
        "skill_steer",
        false,
        &[(32, steer), (44, &["end Completed"])],
    );
}

#[test]
fn a_skill_stopped_in_the_queue_comes_back() {
    reads("skill_own", false, &[(71, &["returned i56"])]);
}

#[test]
fn a_skill_stopped_after_the_model_got_it_is_not_sent_again() {
    let had: &[&str] = &["accepted i56", SKILL];
    let replay = reads("skill_had", false, &[(76, had), (90, &["finished i56"])]);
    let again = |event: &Event| matches!(event, Event::Returned { .. } | Event::Refused { .. });
    assert!(
        !replay
            .events
            .iter()
            .any(|(_, events)| events.iter().any(again))
    );
}

const TEXT: &str = "look at this with /skill:review please";

fn skill(args: &str) -> ChatContent {
    ChatContent::Command {
        name: "skill:review".into(),
        args: args.into(),
    }
}

fn text(text: &str) -> ChatContent {
    ChatContent::Text {
        text: text.into(),
        images: vec![],
    }
}

/// The message of a skill as recorded, of a text that was sent.
fn prompt_of(sent: &str) -> Value {
    let mut line = recorded("skill_had", 76);
    line["message"]["details"]["prompt"] = sent.into();
    line
}

/// The `prompt_result` of what `sent` wrote.
fn result(sent: &Step, status: &str) -> Value {
    let mut line = recorded("skill_had", 90);
    line["id"] = written(sent)[0]["id"].clone();
    line["status"] = status.into();
    if status == "error" {
        line["error"] = recorded("steer_fail", 22)["error"].take();
    }
    line
}

/// What is said of instructions, of the ends of turns and of warnings.
fn heard(events: &[Event]) -> Vec<String> {
    let mut keys = Default::default();
    let said = events.iter().filter_map(|e| told(e, &mut keys));
    let of = ["accepted", "returned", "refused", "finished", "end "];
    said.filter(|s| of.iter().any(|w| s.starts_with(w)) || s.contains("Warning"))
        .collect()
}

/// A run of omp's own that is going, and an instruction sent into it and answered.
fn crossing(content: ChatContent) -> (Drive, Step) {
    let mut drive = chat();
    fed(&mut drive, json!({"type": "agent_start"}));
    let sent = instruct_with(&mut drive, "x", content);
    fed(&mut drive, response(&sent));
    (drive, sent)
}

/// The end of the recorded run `skill_had`, after the skill went in: stopped, or failed.
fn ended(drive: &mut Drive, sent: &Step, status: &str) -> Vec<Event> {
    let mut answer = recorded("skill_had", 85);
    if status == "error" {
        // The message says more of the error than the `prompt_result` does.
        let said = recorded("steer_fail", 16);
        for field in ["stopReason", "errorStatus", "errorMessage"] {
            answer["message"][field] = said["message"][field].clone();
        }
    }
    let mut events = fed(drive, answer).events;
    events.extend(fed(drive, recorded("skill_had", 87)).events);
    let step = fed(drive, result(sent, status));
    events.extend(state_answered(drive, &step));
    events
}

#[test]
fn a_skill_named_inside_a_text_is_not_sent_again() {
    let (mut drive, sent) = crossing(text(TEXT));
    let had = fed(&mut drive, prompt_of(TEXT)).events;
    assert_eq!(heard(&had), ["accepted x"]);
    let got = heard(&ended(&mut drive, &sent, "aborted"));
    assert_eq!(got, ["end Interrupted", "finished x"]);
}

#[test]
fn a_text_that_names_a_skill_and_is_no_skill_is_accepted_once() {
    let mut drive = chat();
    let sent = instruct_with(&mut drive, "x", text(TEXT));
    let mut events = fed(&mut drive, response(&sent)).events;
    events.extend(fed(&mut drive, json!({"type": "agent_start"})).events);
    let said = json!({"type": "message_start", "message": {"role": "user",
        "content": [{"type": "text", "text": TEXT}]}});
    events.extend(fed(&mut drive, said).events);
    events.extend(fed(&mut drive, result(&sent, "completed")).events);
    assert_eq!(heard(&events), ["accepted x", "end Completed"]);
}

/// An extension or a masked secret changes the text before omp looks for the skill in it.
#[test]
fn a_skill_whose_text_was_changed_is_known_by_its_name() {
    let (mut drive, sent) = crossing(skill("the key"));
    let had = fed(&mut drive, prompt_of("/skill:review <masked>")).events;
    assert_eq!(heard(&had), ["accepted x"]);
    let got = heard(&ended(&mut drive, &sent, "aborted"));
    assert_eq!(got, ["end Interrupted", "finished x"]);
}

#[test]
fn a_skill_that_was_refused_does_not_take_the_place_of_the_next() {
    let mut drive = chat();
    let refused = instruct_with(&mut drive, "x", skill("a"));
    let mut answer = response(&refused);
    answer["success"] = false.into();
    answer["error"] = "boom".into();
    fed(&mut drive, answer);
    let sent = instruct_with(&mut drive, "y", skill("a"));
    fed(&mut drive, response(&sent));
    fed(&mut drive, json!({"type": "agent_start"}));
    let had = fed(&mut drive, prompt_of("/skill:review a")).events;
    assert_eq!(heard(&had), ["accepted y"]);
}

#[test]
fn the_skill_that_opened_the_turn_comes_before_an_equal_steer() {
    let mut drive = chat();
    let sent = instruct_with(&mut drive, "x", skill("a"));
    fed(&mut drive, response(&sent));
    fed(&mut drive, json!({"type": "agent_start"}));
    let steer = command(
        &mut drive,
        Command::Steer {
            id: "s".into(),
            turn: String::new(),
            content: skill("a"),
        },
    );
    let queue = json!({"type": "queue_update", "steering": ["/skill:review a"], "followUp": []});
    fed(&mut drive, queue);
    fed(&mut drive, response(&steer));
    let first = fed(&mut drive, prompt_of("/skill:review a")).events;
    assert_eq!(heard(&first), ["accepted x"]);
    let second = fed(&mut drive, prompt_of("/skill:review a")).events;
    assert_eq!(heard(&second), ["accepted s"]);
}

#[test]
fn a_run_of_its_own_that_fails_with_a_skill_in_it_says_so_once() {
    let (mut drive, sent) = crossing(skill("a"));
    fed(&mut drive, prompt_of("/skill:review a"));
    let got = heard(&ended(&mut drive, &sent, "error"));
    let failed = "end Failed Other 400 scripted 400 (type=mock_error)";
    assert_eq!(got, [failed, "finished x"]);
}

#[test]
fn a_skill_omp_says_after_lost_lines_is_accepted() {
    let mut drive = chat();
    let sent = instruct_with(&mut drive, "i1", skill(""));
    drive.step(Input::Lost);
    fed(&mut drive, json!({"type": "agent_start"}));
    let step = fed(&mut drive, prompt_of("/skill:review"));
    assert!(
        heard(&step.events).contains(&"accepted i1".to_owned()),
        "{step:?}"
    );
    // And its result says nothing more of it.
    let step = fed(&mut drive, result(&sent, "completed"));
    assert_eq!(heard(&step.events), ["end Completed"]);
}

#[test]
fn a_notice_that_is_cut_says_so() {
    const CUT: &str = "…\n(너무 길어 앞부분만 보입니다.)";
    for (length, cut) in [(4 * 1024, false), (4 * 1024 + 1, true), (90_000, true)] {
        let mut drive = chat();
        fed(&mut drive, json!({"type": "agent_start"}));
        let mut line = prompt_of("/skill:review");
        line["message"]["content"] = "s".repeat(length).into();
        let events = fed(&mut drive, line).events;
        let [Event::Item(update)] = &events[..] else {
            panic!("{events:?}");
        };
        let ChatItemBody::Notice { text, .. } = &update.body else {
            panic!("{:?}", update.body);
        };
        assert_eq!(text.ends_with(CUT), cut, "{length}");
        assert_eq!(text.len(), 4 * 1024, "{length}");
        let kept = text.strip_suffix(CUT).unwrap_or(text);
        assert!(kept.bytes().all(|byte| byte == b's'), "{length}");
    }
}
