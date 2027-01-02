//! What runs beside the turn, on recorded traces and on lines made by hand.

mod lost;
mod same_id;
mod traces;

use super::open_tests::{Drive, ID, open_of};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

/// Opened, with a turn of the tool's own.
fn working() -> Drive {
    let mut drive = Drive::opened(open_of("/w"));
    drive.line(&system("status", json!({"status": "requesting"})));
    drive
}

fn system(subtype: &str, mut more: Value) -> Value {
    more["type"] = json!("system");
    more["subtype"] = json!(subtype);
    more["session_id"] = json!(ID);
    more
}

/// A call of the main conversation, or with `parent` of the subagent that call started.
fn uses(parent: Option<&str>, id: &str, name: &str, input: Value) -> Value {
    json!({"type": "assistant", "session_id": ID, "parent_tool_use_id": parent,
        "message": {"id": "msg_1", "model": "claude-opus-5-6",
            "content": [{"type": "tool_use", "id": id, "name": name, "input": input}]}})
}

fn agent(parent: Option<&str>, id: &str) -> Value {
    uses(
        parent,
        id,
        "Agent",
        json!({"description": "d", "prompt": "p"}),
    )
}

fn bash(parent: Option<&str>, id: &str) -> Value {
    uses(parent, id, "Bash", json!({"command": format!("run {id}")}))
}

/// The list of all that runs in the background.
fn listed(tasks: &[&str]) -> Value {
    let tasks: Vec<Value> = tasks
        .iter()
        .map(|id| json!({"task_id": id, "description": format!("task {id}")}))
        .collect();
    system("background_tasks_changed", json!({"tasks": tasks}))
}

fn linked(task: &str, call: &str) -> Value {
    system(
        "task_started",
        json!({"task_id": task, "tool_use_id": call, "description": format!("task {task}")}),
    )
}

fn over(task: &str, call: &str, status: &str, summary: &str) -> Value {
    system(
        "task_notification",
        json!({"task_id": task, "tool_use_id": call, "status": status, "summary": summary}),
    )
}

fn returns(call: &str, more: Value) -> Value {
    let mut line = json!({"type": "user", "session_id": ID, "parent_tool_use_id": null,
        "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": call,
            "content": "said to the model"}]}});
    if !more.is_null() {
        line["tool_use_result"] = more;
    }
    line
}

/// A subagent's request about its call.
fn asks(id: &str, call: &str) -> Value {
    json!({"type": "control_request", "request_id": id, "request": {"subtype": "can_use_tool",
        "tool_name": "Bash", "input": {"command": format!("run {call}")},
        "tool_use_id": call, "agent_id": "a1"}})
}

fn result() -> Value {
    json!({"type": "result", "subtype": "success", "is_error": false, "result": "ok",
        "session_id": ID})
}

fn work(id: &str, command: &str, turn: Option<&str>, process: bool) -> ChatWork {
    ChatWork {
        can_cancel: None,
        subagent: false,
        id: id.into(),
        command: command.into(),
        turn: turn.map(str::to_owned),
        process,
    }
}

fn works(events: &[Event]) -> Vec<Option<Vec<ChatWork>>> {
    let work = events.iter().filter_map(|event| match event {
        Event::Work(work) => Some(work.clone()),
        _ => None,
    });
    work.collect()
}

fn end(work: &str) -> Command {
    Command::EndWork { work: work.into() }
}

fn answer(key: &str, choice: ChatChoice) -> Command {
    Command::Answer {
        request: key.into(),
        answer: ChatAnswer::Choice { choice },
    }
}

fn closed(key: &str, status: ItemStatus) -> Event {
    Event::Closed {
        key: key.into(),
        status,
    }
}

fn append(key: &str, text: &str) -> Event {
    Event::Append {
        key: key.into(),
        text: text.into(),
    }
}

/// The key and turn of every item of a step, in order.
fn items(step: &Step) -> Vec<(String, Option<String>)> {
    let items = step.events.iter().filter_map(|event| match event {
        Event::Item(update) => Some((update.key.clone(), update.turn.clone())),
        _ => None,
    });
    items.collect()
}

fn no_turn(keys: &[&str]) -> Vec<(String, Option<String>)> {
    keys.iter().map(|key| ((*key).to_owned(), None)).collect()
}

fn sent(step: &Step) -> Vec<Value> {
    step.writes
        .iter()
        .map(|write| serde_json::from_slice(&write.bytes).expect("JSON"))
        .collect()
}

fn state(drive: &Drive) -> Value {
    serde_json::from_str(&drive.adapter.save().state).expect("JSON")
}

#[test]
fn a_task_is_found_in_either_order() {
    let lines = [listed(&["t1"]), linked("t1", "c1")];
    let mut seen = Vec::new();
    for order in [[0, 1], [1, 0]] {
        let mut drive = working();
        drive.line(&bash(None, "c1"));
        let before = drive.events.len();
        for at in order {
            drive.line(&lines[at]);
        }
        let events = &drive.events[before..];
        let item = events.iter().rev().find(|e| matches!(e, Event::Item(_)));
        seen.push((works(events).pop(), item.cloned()));
    }
    assert_eq!(seen[0], seen[1]);
    let wanted = work("t1", "run c1", Some("g1-t1"), true);
    assert_eq!(seen[0].0, Some(Some(vec![wanted])));
    assert!(matches!(&seen[0].1, Some(Event::Item(update)) if update.turn.is_none()));

    let mut drive = working();
    let step = drive.line(&listed(&["t9"]));
    let wanted = work("t9", "task t9", None, false);
    assert_eq!(works(&step.events), [Some(vec![wanted])]);
    assert!(drive.line(&listed(&["t9"])).events.is_empty());
    // A list that cannot be read is not an empty one.
    let step = drive.line(&system("background_tasks_changed", json!({"tasks": 3})));
    assert!(step.events.is_empty());
}

#[test]
fn what_goes_on_keeps_what_is_below_it() {
    let below = || {
        let mut drive = working();
        drive.line(&agent(None, "a"));
        drive.line(&agent(Some("a"), "b"));
        drive.line(&bash(Some("b"), "c"));
        drive.line(&asks("r1", "c"));
        drive.line(&listed(&["ta"]));
        drive
    };
    let mut drive = below();
    let step = drive.line(&linked("ta", "a"));
    let wanted = no_turn(&["g1-t1/a", "g1-t1/b", "g1-t1/c", "g1-r1"]);
    assert_eq!(items(&step), wanted);
    let Some(Event::Item(card)) = step.events.get(3) else {
        panic!("{:?}", step.events);
    };
    let ChatItemBody::Request(card) = &card.body else {
        panic!("{:?}", step.events);
    };
    let ChatAsk::Permission { reason, .. } = &card.ask else {
        panic!("{card:?}");
    };
    let first = reason.as_deref().and_then(|reason| reason.lines().next());
    let only = "Claude Code가 따로 맡긴 일이 묻습니다. [거절하고 중단]은 그 일만 멈춥니다.";
    assert_eq!(first, Some(only));
    assert!(card.complete);
    let ended = drive.line(&result());
    let closes = |event: &Event| {
        matches!(
            event,
            Event::Closed { .. } | Event::RequestClosed { .. } | Event::Item(_)
        )
    };
    assert!(!ended.events.iter().any(closes), "{:?}", ended.events);
    let step = drive.command(answer("g1-r1", ChatChoice::RefuseAndStop));
    let wrote = sent(&step);
    assert_eq!(wrote.len(), 1, "{wrote:?}");
    let said = &wrote[0]["response"];
    assert_eq!(said["request_id"], "r1");
    assert_eq!(said["response"]["behavior"], "deny");
    assert_eq!(said["response"]["interrupt"], true);

    // An answer still on its way must not leave the card on the turn.
    let mut drive = below();
    drive.unconfirmed(Input::Do(answer("g1-r1", ChatChoice::Refuse)));
    let step = drive.line(&linked("ta", "a"));
    assert_eq!(items(&step), wanted);
}

#[test]
fn an_allow_after_the_turn_reaches_exactly_that_call() {
    let mut drive = working();
    drive.line(&agent(None, "a"));
    drive.line(&bash(Some("a"), "c"));
    drive.line(&asks("r1", "c"));
    drive.line(&listed(&["ta"]));
    drive.line(&linked("ta", "a"));
    drive.line(&result());
    let step = drive.command(answer("g1-r1", ChatChoice::AllowOnce));
    let wrote = sent(&step);
    assert_eq!(wrote.len(), 1, "{wrote:?}");
    assert_eq!(wrote[0]["response"]["request_id"], "r1");
    assert_eq!(
        wrote[0]["response"]["response"],
        json!({"behavior": "allow"})
    );
}

#[test]
fn one_end_does_not_end_another() {
    let mut drive = working();
    drive.line(&agent(None, "a"));
    drive.line(&listed(&["ta"]));
    drive.line(&linked("ta", "a"));
    drive.line(&agent(Some("a"), "b"));
    drive.line(&listed(&["ta", "tb"]));
    drive.line(&linked("tb", "b"));
    drive.line(&bash(Some("b"), "c"));
    drive.line(&bash(Some("a"), "d"));
    let step = drive.line(&over("ta", "a", "completed", "report a"));
    assert_eq!(
        step.events,
        [
            closed("g1-t1/d", ItemStatus::Stopped),
            append("g1-t1/a", "report a"),
            closed("g1-t1/a", ItemStatus::Done),
        ]
    );
    drive.line(&listed(&["tb"]));
    let step = drive.line(&over("tb", "b", "failed", "why"));
    assert_eq!(
        step.events,
        [
            closed("g1-t1/c", ItemStatus::Stopped),
            append("g1-t1/b", "why"),
            closed("g1-t1/b", ItemStatus::Failed),
        ]
    );
}

#[test]
fn a_lost_end_is_a_stop() {
    let mut drive = working();
    drive.line(&agent(None, "a"));
    drive.line(&listed(&["ta"]));
    drive.line(&linked("ta", "a"));
    drive.line(&bash(Some("a"), "c"));
    let step = drive.line(&listed(&[]));
    assert_eq!(
        step.events,
        [
            closed("g1-t1/c", ItemStatus::Stopped),
            closed("g1-t1/a", ItemStatus::Stopped),
            Event::Work(Some(Vec::new())),
        ]
    );
}

#[test]
fn words_for_the_model_are_not_an_output() {
    let calls = [
        ("Bash", json!({"command": "x"})),
        ("Agent", json!({"prompt": "p"})),
        ("mcp__s__t", json!({})),
        ("Workflow", json!({"script": "s"})),
    ];
    for (name, input) in calls {
        let mut drive = working();
        drive.line(&uses(None, "c1", name, input.clone()));
        drive.line(&listed(&["t1"]));
        drive.line(&linked("t1", "c1"));
        let step = drive.line(&returns("c1", Value::Null));
        assert!(step.events.is_empty(), "{name}: {:?}", step.events);
        let step = drive.line(&returns("c1", json!({"stdout": "half"})));
        assert_eq!(step.events, [append("g1-t1/c1", "half")], "{name}");
        // Still open: its end is the task's.
        let step = drive.line(&over("t1", "c1", "stopped", "s"));
        assert_eq!(step.events, [closed("g1-t1/c1", ItemStatus::Stopped)]);
    }

    for done in [
        json!({"backgroundTaskId": "t1", "stdout": ""}),
        json!({"status": "async_launched"}),
    ] {
        let mut drive = working();
        drive.line(&uses(None, "c1", "Bash", json!({"command": "x"})));
        let step = drive.line(&returns("c1", done));
        assert_eq!(items(&step), no_turn(&["g1-t1/c1"]), "{:?}", step.events);
        assert_eq!(step.events.len(), 1, "{:?}", step.events);
    }
}

#[test]
fn housekeeping_is_not_work() {
    let mut drive = Drive::opened(open_of("/w"));
    let tasks = json!({"tasks": [{"task_id": "h", "description": "d", "ambient": true}]});
    let step = drive.line(&system("background_tasks_changed", tasks));
    assert!(step.events.is_empty(), "{:?}", step.events);
    let step = drive.input(Input::Close);
    assert_eq!(step.process, Some(ProcessStep::Terminate));
    assert!(step.writes.is_empty());

    let mut drive = Drive::opened(open_of("/w"));
    let step = drive.input(Input::Close);
    assert_eq!(step.process, Some(ProcessStep::CloseInput));
}

/// The requests among the writes of a step.
fn asked_for(step: &Step) -> Vec<String> {
    let wrote = sent(step).into_iter();
    wrote
        .filter_map(|line| line["request"]["subtype"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn schedules_are_asked_for_after_every_turn() {
    let mut drive = working();
    let step = drive.line(&result());
    assert_eq!(asked_for(&step), ["get_context_usage", "initialize"]);
    // Not again while it waits.
    drive.line(&system("status", json!({"status": "requesting"})));
    let step = drive.line(&result());
    assert!(asked_for(&step).is_empty(), "{:?}", step.writes);
    let step = drive.reply("initialize", json!({"session_state": "idle"}));
    assert_eq!(step.events, [Event::Work(None)]);

    drive.line(&system("status", json!({"status": "requesting"})));
    let step = drive.line(&result());
    assert_eq!(asked_for(&step), ["initialize"]);
    let cron = json!({"id": "c1", "schedule": "30 5 * * *", "prompt": "see", "recurring": false});
    let listed = json!({"work_in_flight": {"session_cron_list": [cron]}});
    let step = drive.reply("initialize", listed.clone());
    let wanted = work("cron:c1", "한 번 · 30 5 * * * · see", None, false);
    assert_eq!(step.events, [Event::Work(Some(vec![wanted.clone()]))]);

    drive.line(&system("status", json!({"status": "requesting"})));
    drive.line(&result());
    let mut other = listed;
    other["current_permission_mode"] = json!("plan");
    other["session_state"] = json!("idle");
    assert!(drive.reply("initialize", other).events.is_empty());
    // A schedule is no process: closing its input is enough.
    let step = drive.input(Input::Close);
    assert_eq!(step.process, Some(ProcessStep::CloseInput));
}

#[test]
fn a_schedule_question_that_fails_or_is_lost_is_asked_again() {
    let mut drive = working();
    drive.line(&result());
    drive.reply("get_context_usage", json!({}));
    assert!(drive.error("initialize", "no").events.is_empty());
    drive.line(&system("status", json!({"status": "requesting"})));
    let line = result().to_string();
    let step = drive.unconfirmed(Input::Line {
        stream: Stream::Out,
        bytes: line.as_bytes(),
    });
    for write in &step.writes {
        drive.unconfirmed(Input::NotWritten(write.id));
    }
    drive.line(&system("status", json!({"status": "requesting"})));
    let step = drive.line(&result());
    assert_eq!(asked_for(&step), ["get_context_usage", "initialize"]);

    // After a gap its answer may be gone, and the one to the gap tells the schedules.
    let step = drive.input(Input::Lost);
    assert_eq!(asked_for(&step), ["initialize"]);
    let pending = state(&drive)["pending"].to_string();
    assert!(!pending.contains("\"work\""), "{pending}");
}

#[test]
fn a_task_that_cannot_be_ended_says_so() {
    let long = "t".repeat(2000);
    let mut drive = working();
    let step = drive.line(&listed(&[&long]));
    let short = works(&step.events).pop().flatten().expect("work")[0]
        .id
        .clone();
    assert_ne!(short, long);
    let step = drive.command(end(&short));
    let wrote = sent(&step);
    let request = json!({"subtype": "stop_task", "task_id": long});
    assert_eq!(wrote[0]["request"], request);
    assert!(step.events.is_empty());
    let step = drive.error("stop_task", "no");
    let body = ChatItemBody::Notice {
        level: NoticeLevel::Warning,
        code: NoticeCode::Tool,
        text: "no".into(),
    };
    assert!(
        matches!(&step.events[..], [Event::Item(update)] if update.body == body),
        "{:?}",
        step.events
    );
    drive.command(end(&short));
    assert!(drive.reply("stop_task", json!({})).events.is_empty());
    for unknown in ["nothing", "cron:nothing"] {
        let step = drive.command(end(unknown));
        assert!(step.writes.is_empty() && step.events.is_empty());
    }
}

/// A background subagent with a command below it that asks, beside a command of our turn.
#[test]
fn work_is_closed_when_the_conversation_is_left() {
    let mut drive = working();
    drive.line(&agent(None, "a"));
    drive.line(&listed(&["ta"]));
    drive.line(&linked("ta", "a"));
    drive.line(&bash(Some("a"), "c"));
    drive.line(&asks("r1", "c"));
    drive.line(&bash(None, "ours"));
    // Before the switch all three have left the turn.
    for key in ["g1-t1/a", "g1-t1/c", "g1-r1"] {
        let told = drive.events.iter().rev().find_map(|event| match event {
            Event::Item(update) if update.key == key => Some(update.turn.clone()),
            _ => None,
        });
        assert_eq!(told, Some(None), "{key}");
    }
    let step = drive.line(&json!({"type": "system", "subtype": "status", "session_id": "other"}));
    let failed = TurnEnd::Failed {
        reason: FailReason::Other,
        message: "도구가 다른 대화로 넘어가서 멈췄습니다.".into(),
    };
    assert_eq!(
        step.events,
        [
            Event::RequestClosed {
                request: "g1-r1".into()
            },
            closed("g1-t1/a", ItemStatus::Stopped),
            closed("g1-t1/c", ItemStatus::Stopped),
            closed("g1-t1/ours", ItemStatus::Stopped),
            Event::TurnEnded {
                turn: "g1-t1".into(),
                end: failed
            },
        ]
    );
    assert_eq!(step.process, Some(ProcessStep::Terminate));
    let saved = state(&drive);
    assert_eq!((&saved["items"], &saved["asked"]), (&json!([]), &json!([])));
}

#[test]
fn a_card_is_kept_only_while_it_may_leave() {
    let kept = |drive: &Drive| {
        let asked = state(drive)["asked"].clone();
        let cards: Vec<bool> = (asked.as_array().expect("a list").iter())
            .map(|asked| !asked["card"].is_null())
            .collect();
        cards
    };
    let mut drive = working();
    drive.line(&bash(None, "c1"));
    let ours = json!({"type": "control_request", "request_id": "r0", "request": {
        "subtype": "can_use_tool", "tool_name": "Bash", "input": {"command": "run c1"},
        "tool_use_id": "c1"}});
    drive.line(&ours);
    assert_eq!(kept(&drive), [false]);

    let mut drive = working();
    drive.line(&agent(None, "a"));
    let write = json!({"file_path": "/w/f", "content": "kept line"});
    drive.line(&uses(Some("a"), "f", "Write", write));
    assert!(state(&drive)["items"].to_string().contains("kept line"));
    drive.line(&bash(Some("a"), "c"));
    drive.line(&asks("r1", "c"));
    assert_eq!(kept(&drive), [true]);
    drive.line(&listed(&["ta"]));
    let step = drive.line(&linked("ta", "a"));
    let again = step.events.iter().find_map(|event| match event {
        Event::Item(update) => match &update.body {
            ChatItemBody::Files { files, .. } => Some(files[0].diff.clone()),
            _ => None,
        },
        _ => None,
    });
    assert!(again.expect("the file").contains("kept line"));
    assert_eq!(kept(&drive), [false]);
    assert!(!state(&drive)["items"].to_string().contains("kept line"));
    drive.command(answer("g1-r1", ChatChoice::Refuse));
    assert!(kept(&drive).is_empty());

    let mut drive = working();
    for number in 0..1000 {
        let (task, call) = (format!("t{number}"), format!("c{number}"));
        drive.line(&bash(None, &call));
        drive.line(&linked(&task, &call));
        if number % 2 == 0 {
            drive.line(&listed(&[&task]));
            drive.line(&over(&task, &call, "completed", "s"));
            drive.line(&listed(&[]));
        } else {
            // One that stayed in front ends with its result line.
            drive.line(&returns(&call, Value::Null));
        }
    }
    assert_eq!(state(&drive)["tasks"], json!([]));
}
