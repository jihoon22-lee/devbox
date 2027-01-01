//! The cards of what Claude Code asks, and the answers to them.

mod cards;
mod delegate;
mod shown;
mod traces;

use super::open_tests::{Drive, ID, open_of};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

/// Opened, with a turn of the tool's own.
fn working() -> Drive {
    let mut drive = Drive::opened(open_of("/w"));
    drive.line(
        &json!({"type": "system", "subtype": "status", "status": "requesting",
        "session_id": ID}),
    );
    drive
}

fn asks(id: &str, tool: &str, input: Value, more: Value) -> Value {
    let mut request = json!({"subtype": "can_use_tool", "tool_name": tool, "input": input});
    for (name, value) in more.as_object().expect("an object") {
        request[name] = value.clone();
    }
    json!({"type": "control_request", "request_id": id, "request": request})
}

fn uses(id: &str, name: &str, input: Value) -> Value {
    json!({"type": "assistant", "session_id": ID, "parent_tool_use_id": null,
        "message": {"id": "msg_1", "model": "claude-opus-5-6",
            "content": [{"type": "tool_use", "id": id, "name": name, "input": input}]}})
}

fn adds(rules: Value) -> Value {
    json!({"type": "addRules", "rules": rules, "behavior": "allow",
        "destination": "localSettings"})
}

fn cancel(id: &str) -> Value {
    json!({"type": "control_cancel_request", "request_id": id})
}

fn answer(key: &str, choice: ChatChoice) -> Command {
    Command::Answer {
        request: key.into(),
        answer: ChatAnswer::Choice { choice },
    }
}

fn closes(key: &str) -> Event {
    Event::RequestClosed {
        request: key.into(),
    }
}

/// The card among the events of a step.
fn card(step: &Step) -> ChatRequest {
    let mut cards = step.events.iter().filter_map(|event| match event {
        Event::Item(update) => match &update.body {
            ChatItemBody::Request(request) => Some(request.as_ref().clone()),
            _ => None,
        },
        _ => None,
    });
    let card = cards.next().expect("a card");
    assert!(cards.next().is_none(), "{:?}", step.events);
    card
}

fn permission(card: &ChatRequest) -> (PermissionAction, &str, Option<&str>) {
    match &card.ask {
        ChatAsk::Permission {
            action,
            subject,
            reason,
            ..
        } => (*action, subject, reason.as_deref()),
        other => panic!("{other:?}"),
    }
}

/// What the adapter wrote in a step.
fn sent(step: &Step) -> Vec<Value> {
    step.writes
        .iter()
        .map(|write| serde_json::from_slice(&write.bytes).expect("JSON"))
        .collect()
}

fn responds(id: &str, response: Value) -> Value {
    json!({"type": "control_response",
        "response": {"subtype": "success", "request_id": id, "response": response}})
}

fn refusal(id: &str) -> Value {
    responds(
        id,
        json!({"behavior": "deny", "message": "The user refused this."}),
    )
}

fn stopping(id: &str) -> Value {
    responds(
        id,
        json!({"behavior": "deny", "message": "The user refused this.", "interrupt": true}),
    )
}

const ALL: [ChatChoice; 4] = [
    ChatChoice::AllowOnce,
    ChatChoice::AllowChat,
    ChatChoice::Refuse,
    ChatChoice::RefuseAndStop,
];
const ONCE: [ChatChoice; 3] = [
    ChatChoice::AllowOnce,
    ChatChoice::Refuse,
    ChatChoice::RefuseAndStop,
];
const NO: [ChatChoice; 2] = [ChatChoice::Refuse, ChatChoice::RefuseAndStop];

fn file(path: &str, change: ChatFileChange, diff: &str) -> Vec<ChatFile> {
    vec![ChatFile {
        path: path.into(),
        change,
        diff: diff.into(),
        left_out: 0,
    }]
}

const KEEP_COMMAND: &str = "계속 허용하면 이 대화에서 이 명령을 다시 묻지 않습니다. \
    배경에서 돌리거나, 다른 명령에 이어 쓰거나, 샌드박스 밖에서 돌려도 같습니다.";
const KEEP_EDIT: &str = "계속 허용하면 이 대화에서 이 파일은 묻지 않고 고칩니다.";
const KEEP_READ: &str = "계속 허용하면 이 대화에서 이 파일은 묻지 않고 읽습니다.";
const PART: &str = "바꾸는 글은 줄의 일부일 수 있습니다.";
const WRITES_ALL: &str = "이 파일 전체를 아래 내용으로 씁니다. 이미 있던 내용은 남지 않습니다.";

#[test]
fn a_late_yes_is_not_sent() {
    let ls = || json!({"command": "ls"});
    let nothing = |step: Step| {
        assert_eq!(sent(&step), Vec::<Value>::new());
        assert_eq!(step.events, []);
    };
    let allow = |id: &str| answer(&format!("g1-{id}"), ChatChoice::AllowOnce);

    // Withdrawn.
    let mut drive = working();
    drive.line(&asks("a", "Bash", ls(), json!({})));
    assert_eq!(drive.line(&cancel("a")).events, [closes("g1-a")]);
    nothing(drive.command(allow("a")));

    // A second answer before the first is confirmed, and one after.
    drive.line(&asks("b", "Bash", ls(), json!({})));
    let first = drive.unconfirmed(Input::Do(allow("b")));
    assert_eq!(first.writes.len(), 1);
    nothing(drive.command(allow("b")));
    let wrote = drive.unconfirmed(Input::Wrote(first.writes[0].id));
    assert_eq!(wrote.events, [closes("g1-b")]);
    nothing(drive.command(allow("b")));

    // Withdrawn while the answer is on its way: closed once, whatever comes of the write.
    for arrived in [true, false] {
        let id = if arrived { "c" } else { "d" };
        drive.line(&asks(id, "Bash", ls(), json!({})));
        let step = drive.unconfirmed(Input::Do(allow(id)));
        let closed = drive.line(&cancel(id)).events;
        assert_eq!(closed, [closes(&format!("g1-{id}"))]);
        let write = step.writes[0].id;
        nothing(drive.unconfirmed(if arrived {
            Input::Wrote(write)
        } else {
            Input::NotWritten(write)
        }));
    }

    // The turn is over.
    drive.line(&asks("e", "Bash", ls(), json!({})));
    let ended = drive.line(&json!({"type": "result", "session_id": ID}));
    assert_eq!(ended.events[0], closes("g1-e"));
    nothing(drive.command(allow("e")));

    // The tool left.
    drive.line(&asks("f", "Bash", ls(), json!({})));
    drive.line(&json!({"type": "assistant", "session_id": "another"}));
    nothing(drive.command(allow("f")));
    drive.input(Input::Ended {
        code: Some(0),
        signal: None,
    });
}

#[test]
fn an_answer_that_did_not_arrive_can_be_given_again() {
    for choice in [ChatChoice::AllowOnce, ChatChoice::RefuseAndStop] {
        let mut drive = working();
        drive.line(&asks("a", "Bash", json!({"command": "ls"}), json!({})));
        let step = drive.unconfirmed(Input::Do(answer("g1-a", choice)));
        let lost = drive.unconfirmed(Input::NotWritten(step.writes[0].id));
        let failed = Event::AnswerFailed {
            request: "g1-a".into(),
        };
        assert_eq!((lost.writes.len(), lost.events), (0, vec![failed]));
        let step = drive.command(answer("g1-a", ChatChoice::Refuse));
        assert_eq!(sent(&step), [refusal("a")]);
    }
}

#[test]
fn refusing_and_stopping_stops_what_asked() {
    let ls = || json!({"command": "ls"});
    let interrupt = |number: u32| {
        json!({"type": "control_request", "request_id": format!("g1-r{number}"),
            "request": {"subtype": "interrupt", "cancel_queued": true}})
    };
    // The number of the interrupt follows those of the opening.
    let fails = |drive: &mut Drive, number: u32| {
        drive.line(
            &json!({"type": "control_response", "response": {"subtype": "error",
            "request_id": format!("g1-r{number}"), "error": "no"}}),
        )
    };
    let number = |step: &Step| {
        let id = sent(step)[0]["request_id"]
            .as_str()
            .expect("an id")
            .to_owned();
        id.strip_prefix("g1-r")
            .expect("ours")
            .parse::<u32>()
            .expect("a number")
    };

    let mut drive = working();
    drive.line(&asks("a", "Bash", ls(), json!({})));
    let step = drive.command(answer("g1-a", ChatChoice::RefuseAndStop));
    let ours = number(&step);
    assert_eq!(sent(&step), [interrupt(ours)]);
    let failed = fails(&mut drive, ours);
    let turn = Event::CardStopFailed {
        request: "g1-a".into(),
        turn: "g1-t1".into(),
    };
    assert_eq!(failed.events, std::slice::from_ref(&turn));
    assert_eq!(sent(&failed), [stopping("a")]);

    // Withdrawn before the answer: nothing is left to refuse.
    for confirmed in [true, false] {
        let mut drive = working();
        drive.line(&asks("a", "Bash", ls(), json!({})));
        let command = Input::Do(answer("g1-a", ChatChoice::RefuseAndStop));
        let step = if confirmed {
            drive.input(command)
        } else {
            drive.unconfirmed(command)
        };
        drive.line(&cancel("a"));
        let failed = fails(&mut drive, number(&step));
        assert_eq!(failed.events, std::slice::from_ref(&turn));
        assert_eq!(sent(&failed), Vec::<Value>::new());
    }

    let mut drive = Drive::opened(open_of("/w"));
    drive.line(&asks("a", "Bash", ls(), json!({"agent_id": "x"})));
    let step = drive.command(answer("g1-a", ChatChoice::RefuseAndStop));
    assert_eq!(sent(&step), [stopping("a")]);
    assert_eq!(step.events, []);
}

#[test]
fn a_second_question_under_an_open_id_is_refused() {
    let mut drive = working();
    drive.line(&asks("a", "Bash", json!({"command": "ls"}), json!({})));
    let step = drive.line(&asks("a", "Bash", json!({"command": "rm x"}), json!({})));
    assert_eq!(sent(&step), [refusal("a")]);
    let notice = ChatItemBody::Notice {
        level: NoticeLevel::Warning,
        code: NoticeCode::Tool,
        text: "Claude Code가 이미 열린 요청의 번호로 다른 것을 물어 거절했습니다.".into(),
    };
    assert!(
        matches!(&step.events[..], [Event::Item(item)] if item.body == notice),
        "{:?}",
        step.events
    );
    let step = drive.command(answer("g1-a", ChatChoice::AllowOnce));
    assert_eq!(sent(&step), [responds("a", json!({"behavior": "allow"}))]);
}

#[test]
fn what_the_tool_asks_and_we_do_not_know_is_refused() {
    let unknown = |id: &str| {
        json!({"type": "control_response", "response": {"subtype": "error", "request_id": id,
            "error": "Not supported by Devbox."}})
    };
    let elicits = json!({"type": "control_request", "request_id": "e",
        "request": {"subtype": "elicitation"}});
    let mut drive = working();
    let step = drive.line(&elicits);
    assert_eq!(sent(&step), [unknown("e")]);
    let notice = ChatItemBody::Notice {
        level: NoticeLevel::Info,
        code: NoticeCode::UnknownRequest,
        text: "elicitation".into(),
    };
    assert!(
        matches!(&step.events[..], [Event::Item(item)] if item.body == notice),
        "{:?}",
        step.events
    );
    // Without a number there is nothing to answer.
    let step = drive.line(&json!({"type": "control_request", "request": {"subtype": "x"}}));
    assert_eq!((step.writes.len(), step.events), (0, Vec::new()));

    let mut drive = Drive::new(open_of("/w"));
    for line in [
        asks("a", "Bash", json!({"command": "ls"}), json!({})),
        elicits,
    ] {
        let id = line["request_id"].as_str().expect("an id").to_owned();
        let step = drive.line(&line);
        assert_eq!(sent(&step), [unknown(&id)]);
        assert_eq!(step.events, []);
    }
}

#[test]
fn a_request_without_a_turn_is_closed_when_the_conversation_is_left() {
    let mut drive = Drive::opened(open_of("/w"));
    let step = drive.line(&asks(
        "a",
        "Bash",
        json!({"command": "ls"}),
        json!({"agent_id": "x"}),
    ));
    assert_eq!(
        permission(&card(&step)).2,
        Some("Claude Code가 따로 맡긴 일이 묻습니다. [거절하고 중단]은 그 일만 멈춥니다.")
    );
    let left = drive.line(&json!({"type": "assistant", "session_id": "another"}));
    assert!(left.events.contains(&closes("g1-a")), "{:?}", left.events);
    let step = drive.command(answer("g1-a", ChatChoice::AllowOnce));
    assert_eq!((step.writes.len(), step.events), (0, Vec::new()));
}

#[test]
fn a_call_a_hook_changed_is_told_again_from_the_request() {
    let mut drive = working();
    drive.line(&uses("t", "Bash", json!({"command": "echo a"})));
    let changed = json!({"command": "rm x"});
    let step = drive.line(&asks("a", "Bash", changed, json!({"tool_use_id": "t"})));
    let again = ChatItemBody::Command {
        command: "rm x".into(),
        folder: None,
        output: ChatOutput::default(),
        exit_code: None,
        status: ItemStatus::Running,
    };
    let told = Event::Item(ItemUpdate {
        key: "g1-t1/t".into(),
        turn: Some("g1-t1".into()),
        open: true,
        body: again,
    });
    assert_eq!(step.events.len(), 2);
    assert_eq!(step.events[0], told);
}

#[test]
fn a_change_nobody_saw_is_said_once() {
    let mut drive = working();
    let came = |id: &str| {
        json!({"type": "user", "session_id": ID, "parent_tool_use_id": null,
            "message": {"role": "user", "content":
                [{"type": "tool_result", "tool_use_id": id, "content": "ok"}]},
            "tool_result_meta": [{"id": id, "input_changed": true}]})
    };
    let notices = |step: Step| {
        let notice = |event: &&Event| matches!(event, Event::Item(item) if matches!(item.body, ChatItemBody::Notice { .. }));
        step.events.iter().filter(notice).count()
    };
    // A file item is not said: what it shows is what the result says.
    drive.line(&uses(
        "f",
        "Write",
        json!({"file_path": "/f", "content": "x"}),
    ));
    assert_eq!(notices(drive.line(&came("f"))), 0);
    for (id, wanted) in [("a", 1), ("b", 0)] {
        drive.line(&uses(id, "Bash", json!({"command": "ls"})));
        assert_eq!(notices(drive.line(&came(id))), wanted, "{id}");
    }
}
