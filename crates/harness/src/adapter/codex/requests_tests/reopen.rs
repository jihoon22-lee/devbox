//! What is shown again, and what stays closed.

use super::*;

fn allow_unwritten(drive: &mut Drive) -> u64 {
    let step = drive.unconfirmed(Input::Do(Command::Answer {
        request: "g1-0".into(),
        answer: ChatAnswer::Choice {
            choice: ChatChoice::AllowOnce,
        },
    }));
    step.writes[0].id
}

fn patch(drive: &mut Drive, changes: Value) -> Step {
    drive.line(
        &json!({"method": "item/fileChange/patchUpdated", "params": {
            "threadId": "t-1", "turnId": "u", "itemId": "c", "changes": changes,
        }}),
    )
}

fn failed() -> Event {
    Event::AnswerFailed {
        request: "g1-0".into(),
    }
}

/// While the answer is on its way the card stays; once it failed it shows what holds now.
#[test]
fn changes_that_came_while_an_answer_was_on_its_way_are_shown_when_it_fails() {
    let mut drive = drive();
    file_item(&mut drive, added("x\n"));
    let first = card(&ask(&mut drive, 0, FILES, json!({})));
    let write = allow_unwritten(&mut drive);
    let step = patch(&mut drive, added("rm -rf\n"));
    assert_eq!(step.events.len(), 1, "{:?}", step.events);
    let step = drive.input(Input::NotWritten(write));
    assert_eq!(step.events.first(), Some(&failed()));
    let again = card(&step);
    assert_ne!(again.shown(), first.shown());
    let ChatAsk::Permission { files, .. } = &again.ask else {
        panic!("{again:?}");
    };
    assert_eq!(files[0].diff, "@@ -0,0 +1,1 @@\n+rm -rf\n");
}

#[test]
fn a_request_codex_closed_is_not_opened_by_its_unwritten_answer() {
    let mut drive = drive();
    ask(
        &mut drive,
        0,
        COMMAND,
        json!({"command": "ls", "cwd": "/w"}),
    );
    let write = allow_unwritten(&mut drive);
    drive.line(&json!({"method": "serverRequest/resolved",
        "params": {"threadId": "t-1", "requestId": 0}}));
    let step = drive.input(Input::NotWritten(write));
    assert_eq!(step, Step::default());
}

#[test]
fn an_item_that_comes_again_unreadable_leaves_only_refusals() {
    let mut drive = drive();
    file_item(&mut drive, added("x\n"));
    assert!(card(&ask(&mut drive, 0, FILES, json!({}))).complete);
    let step = drive.line(&json!({"method": "item/started", "params": {
        "threadId": "t-1", "turnId": "u",
        "item": {"type": "fileChange", "id": "c", "status": "inProgress", "changes": 5},
    }}));
    let again = card(&step);
    assert!(!again.complete, "{again:?}");
    assert_eq!(
        again.answers,
        [ChatChoice::Refuse, ChatChoice::RefuseAndStop]
    );
}

#[test]
fn a_request_of_a_subagent_says_so() {
    let mut drive = drive();
    let line = |id: u64, method: &str, mut params: Value| {
        params["threadId"] = json!("sub");
        json!({"id": id, "method": method, "params": params})
    };
    let mark = "하위 에이전트의 요청입니다.";
    let step = drive.line(&line(0, COMMAND, json!({"command": "ls", "cwd": "/w"})));
    let ChatAsk::Permission { reason, .. } = card(&step).ask else {
        panic!("{step:?}");
    };
    let covers = "계속 허용하면 똑같은 명령을 다시 묻지 않습니다.";
    assert_eq!(reason, Some(format!("{mark}\n{covers}")));
    let step = drive.line(&line(1, FILES, json!({"reason": "why", "itemId": "c"})));
    let ChatAsk::Permission { reason, .. } = card(&step).ask else {
        panic!("{step:?}");
    };
    assert_eq!(reason, Some(format!("{mark}\nwhy")));
    let step = drive.line(&line(2, INPUT, input()));
    let ChatAsk::Question { text, .. } = card(&step).ask else {
        panic!("{step:?}");
    };
    assert_eq!(text, mark);
}
