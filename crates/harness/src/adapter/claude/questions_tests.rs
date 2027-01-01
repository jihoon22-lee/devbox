//! The questions and plans of Claude Code.

use super::open_tests::{Drive, ID, initialized, open_of, settings};
use super::replay::{Play, replay, trace};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};

/// Opened, with a turn of the tool's own.
fn turn(mut drive: Drive) -> Drive {
    drive.line(
        &json!({"type": "system", "subtype": "status", "status": "requesting",
        "session_id": ID}),
    );
    drive
}

fn working() -> Drive {
    turn(Drive::opened(open_of("/w")))
}

fn asks(id: &str, tool: &str, input: Value) -> Value {
    json!({"type": "control_request", "request_id": id, "request": {
        "subtype": "can_use_tool", "tool_name": tool, "tool_use_id": "t", "input": input}})
}

fn says(mode: &str) -> Value {
    json!({"type": "system", "subtype": "status", "status": null, "permissionMode": mode,
        "session_id": ID})
}

fn result() -> Value {
    json!({"type": "result", "session_id": ID})
}

fn card(step: &Step) -> ChatRequest {
    let card = step.events.iter().find_map(|event| match event {
        Event::Item(update) => match &update.body {
            ChatItemBody::Request(request) => Some(request.as_ref().clone()),
            _ => None,
        },
        _ => None,
    });
    card.expect("a card")
}

fn choose(key: &str, choice: ChatChoice) -> Command {
    Command::Answer {
        request: key.into(),
        answer: ChatAnswer::Choice { choice },
    }
}

fn fill(fields: &[(&str, &[&str])]) -> Command {
    let fields = fields.iter().map(|(name, values)| FieldAnswer {
        name: (*name).into(),
        values: values.iter().map(|value| (*value).into()).collect(),
    });
    Command::Answer {
        request: "g1-q".into(),
        answer: ChatAnswer::Fields {
            fields: fields.collect(),
        },
    }
}

fn sent(step: &Step) -> Vec<Value> {
    step.writes
        .iter()
        .map(|write| serde_json::from_slice(&write.bytes).expect("JSON"))
        .collect()
}

fn option(label: &str) -> Value {
    json!({"label": label, "description": "d"})
}

fn question(text: &str, many: bool) -> Value {
    json!({"question": text, "header": "H", "multiSelect": many,
        "options": [option("Auth"), option("Metrics")]})
}

fn chosen(step: &Step) -> Vec<Event> {
    let chose = |event: &&Event| matches!(event, Event::Chose { .. });
    step.events.iter().filter(chose).cloned().collect()
}

#[test]
fn an_answer_goes_back_under_its_question() {
    let mut questions = json!([question("Which?", true), question("Why?", false)]);
    questions[0]["x"] = json!(1);
    let mut drive = working();
    let step = drive.line(&asks(
        "q",
        "AskUserQuestion",
        json!({"questions": questions}),
    ));
    let card = card(&step);
    assert_eq!(card.about, None);
    assert_eq!(
        card.answers,
        [ChatChoice::Refuse, ChatChoice::RefuseAndStop]
    );
    assert!(card.complete);
    let ChatAsk::Question {
        asker,
        text,
        fields,
    } = &card.ask
    else {
        panic!("{card:?}");
    };
    assert_eq!(*asker, None);
    assert_eq!(text, "");
    let options = ["Auth", "Metrics"].map(|label| FieldOption {
        value: label.into(),
        label: label.into(),
        description: Some("d".into()),
    });
    let first = ChatField {
        name: "q1".into(),
        label: "Which?".into(),
        kind: FieldKind::Many,
        options: options.to_vec(),
        preset: Vec::new(),
        required: true,
        other: true,
        secret: false,
        multiline: false,
    };
    assert_eq!(fields[0], first);
    assert_eq!(
        (fields[1].name.as_str(), fields[1].kind),
        ("q2", FieldKind::One)
    );

    // A choice is not what was asked.
    let step = drive.command(choose("g1-q", ChatChoice::AllowOnce));
    assert_eq!(step.writes.len(), 0);
    let step = drive.command(fill(&[("q1", &["Auth", "Metrics"]), ("q2", &["my own"])]));
    let answers = json!({"Which?": "Auth, Metrics", "Why?": "my own"});
    let said = json!({"behavior": "allow",
        "updatedInput": {"questions": questions, "answers": answers}});
    assert_eq!(sent(&step)[0]["response"]["response"], said);
}

#[test]
fn questions_that_cannot_be_told_apart_are_not_answered() {
    let same = json!({"questions": [question("Which?", false), question("Which?", true)]});
    let mut empty = question("", false);
    let mut bare = question("Which?", false);
    bare["options"] = json!([]);
    empty["question"] = json!("");
    let long = "a".repeat(64 * 1024);
    let table = [
        same,
        json!({"questions":[{"question":"Which?", "options":[
            {"label":"Auth","description":"one"}, {"label":"Auth","description":"two"}
        ]}]}),
        json!({}),
        json!({"questions": "x"}),
        json!({"questions": []}),
        json!({"questions": [empty]}),
        json!({"questions": [{"question": 1, "options": [option("a")]}]}),
        json!({"questions": [bare]}),
        json!({"questions": [question(&long, false)]}),
    ];
    for input in table {
        let mut drive = working();
        let step = drive.line(&asks("q", "AskUserQuestion", input.clone()));
        let card = card(&step);
        assert!(!card.complete, "{input}");
        assert_eq!(
            card.answers,
            [ChatChoice::Refuse, ChatChoice::RefuseAndStop]
        );
        let step = drive.command(fill(&[("q1", &["Auth"])]));
        assert_eq!(step.writes.len(), 0);
    }

    let mut drive = working();
    let asked = json!({"questions": [question("a\rb\u{202e}", false)]});
    let step = drive.line(&asks("q", "AskUserQuestion", asked));
    let ChatAsk::Question { fields, .. } = card(&step).ask else {
        panic!("a question");
    };
    assert_eq!(fields[0].label, "a\\u{d}b\\u{202e}");
    let step = drive.command(fill(&[("q1", &["x"])]));
    let answers = &sent(&step)[0]["response"]["response"]["updatedInput"]["answers"];
    assert_eq!(*answers, json!({"a\rb\u{202e}": "x"}));
}

#[test]
fn a_preview_is_shown() {
    let mut asked = question("Which?", false);
    asked["options"][0]["preview"] = json!("one\u{202e}");
    asked["options"][1]["preview"] = json!("two\nlines");
    let mut drive = working();
    let step = drive.line(&asks("q", "AskUserQuestion", json!({"questions": [asked]})));
    let ChatAsk::Question { text, .. } = card(&step).ask else {
        panic!("a question");
    };
    assert_eq!(text, "Auth\none\\u{202e}\n\nMetrics\ntwo\nlines");
}

#[test]
fn no_answer_is_kept() {
    let mut drive = working();
    let questions = json!({"questions": [question("SecretQuestion", false)]});
    drive.line(&asks("q", "AskUserQuestion", questions));
    let step = drive.unconfirmed(Input::Do(fill(&[("q1", &["MyOwnWords"])])));
    assert!(!drive.adapter.save().state.contains("MyOwnWords"));
    drive.unconfirmed(Input::Wrote(step.writes[0].id));
    let saved = drive.adapter.save().state;
    assert!(!saved.contains("MyOwnWords"), "{saved}");
    assert!(!saved.contains("SecretQuestion"), "{saved}");
}

fn plan() -> Value {
    json!({"plan": "# Plan\n1. do it", "planFilePath": "/c/p.md"})
}

/// Asks to leave plan mode and gives the answer.
fn answered(drive: &mut Drive, choice: ChatChoice) {
    drive.line(&asks("p", "ExitPlanMode", plan()));
    drive.command(choose("g1-p", choice));
}

#[test]
fn approving_a_plan_changes_the_chosen_permission() {
    let planning = || {
        let mut drive = working();
        drive.line(&says("plan"));
        drive
    };
    let chose = |value: Option<&str>| Event::Chose {
        key: SettingKey::Permission,
        value: value.map(Into::into),
    };

    let mut drive = planning();
    answered(&mut drive, ChatChoice::AllowOnce);
    assert_eq!(chosen(&drive.line(&says("plan"))), []);
    let step = drive.line(&says("acceptEdits"));
    assert_eq!(chosen(&step), [chose(Some("acceptEdits"))]);
    assert!(matches!(step.events[0], Event::Reported(_)));
    assert_eq!(chosen(&drive.line(&says("default"))), []);

    let mut drive = planning();
    answered(&mut drive, ChatChoice::AllowOnce);
    assert_eq!(chosen(&drive.line(&says("auto"))), [chose(None)]);

    let mut drive = planning();
    answered(&mut drive, ChatChoice::Refuse);
    assert_eq!(chosen(&drive.line(&says("default"))), []);

    let mut drive = planning();
    answered(&mut drive, ChatChoice::AllowOnce);
    drive.line(&result());
    assert_eq!(chosen(&drive.line(&says("default"))), []);

    // The answer did not arrive: the plan was not approved.
    let mut drive = planning();
    drive.line(&asks("p", "ExitPlanMode", plan()));
    let step = drive.unconfirmed(Input::Do(choose("g1-p", ChatChoice::AllowOnce)));
    drive.unconfirmed(Input::NotWritten(step.writes[0].id));
    assert_eq!(chosen(&drive.line(&says("default"))), []);
}

#[test]
fn only_an_approved_plan_chooses_and_never_over_a_newer_choice() {
    let set = |drive: &mut Drive, mode: &str| {
        drive.command(Command::Set {
            key: SettingKey::Permission,
            value: Some(mode.into()),
        })
    };
    let chose = |value: &str| Event::Chose {
        key: SettingKey::Permission,
        value: Some(value.into()),
    };

    // The user picked a permission after the approval: what the tool does later is not a choice.
    let mut drive = working();
    drive.line(&says("plan"));
    answered(&mut drive, ChatChoice::AllowOnce);
    set(&mut drive, "acceptEdits");
    let step = drive.reply("set_permission_mode", json!({"mode": "acceptEdits"}));
    assert_eq!(chosen(&step), []);
    assert_eq!(chosen(&drive.line(&says("default"))), []);

    // The pick was refused: what the approval led to still counts.
    let mut drive = working();
    drive.line(&says("plan"));
    answered(&mut drive, ChatChoice::AllowOnce);
    set(&mut drive, "default");
    assert_eq!(chosen(&drive.line(&says("acceptEdits"))), []);
    let step = drive.error("set_permission_mode", "no");
    assert_eq!(chosen(&step), [chose("acceptEdits")]);

    // A plan the tool entered while a pick waited is nothing the approval led to.
    let mut drive = working();
    set(&mut drive, "acceptEdits");
    drive.line(&says("plan"));
    answered(&mut drive, ChatChoice::AllowOnce);
    let step = drive.error("set_permission_mode", "no");
    assert_eq!(chosen(&step), []);
    assert_eq!(chosen(&drive.line(&says("default"))), [chose("default")]);
}

/// What the card of a plan says comes after it.
fn after(drive: &mut Drive) -> String {
    let step = drive.line(&asks("p", "ExitPlanMode", plan()));
    let ChatAsk::Permission { reason, .. } = card(&step).ask else {
        panic!("a permission");
    };
    let reason = reason.expect("a reason");
    let line = reason.lines().next().expect("a line").to_owned();
    drive.command(choose("g1-p", ChatChoice::Refuse));
    line
}

fn comes(name: &str) -> String {
    format!("승인하면 계획 세우기를 끝내고 바로 시작합니다. 그 뒤의 권한은 \"{name}\"입니다.")
}

/// The rest of an opening into plan mode, which is entered from "default".
fn entered(drive: &mut Drive) {
    drive.reply("apply_flag_settings", json!({}));
    drive.reply("set_permission_mode", json!({"mode": "default"}));
    drive.reply("set_permission_mode", json!({"mode": "plan"}));
    assert!(drive.is_open());
}

fn first_says(mode: &str) -> Value {
    let mut first = initialized();
    first["current_permission_mode"] = json!(mode);
    first
}

#[test]
fn the_card_says_what_comes_after_the_plan() {
    let open = |chosen: Option<&str>| {
        let mut open = open_of("/w");
        open.settings.permission = chosen.map(Into::into);
        open
    };
    // Chosen "plan": whatever the profile's command makes the tool say first.
    // A command with `--allow-dangerously-skip-permissions` opens like a plain one: the tool says
    // "plan" first either way (R:r_planbypass:175,359), and the command is not seen here.
    for first in ["bypassPermissions", "plan"] {
        let mut drive = Drive::new(open(Some("plan")));
        drive.questions(first_says(first), settings());
        entered(&mut drive);
        assert_eq!(after(&mut turn(drive)), comes("실행 전에 묻기"), "{first}");
    }

    let mut drive = Drive::new(open(None));
    drive.questions(first_says("plan"), settings());
    entered(&mut drive);
    assert_eq!(after(&mut turn(drive)), comes("실행 전에 묻기"));

    let drive = Drive::opened_with(open(None), first_says("bypassPermissions"), settings());
    let mut drive = turn(drive);
    drive.line(&says("plan"));
    assert_eq!(after(&mut drive), comes("모두 허용"));

    let first = first_says("acceptEdits");
    let mut drive = Drive::opened_with(open(Some("acceptEdits")), first, settings());
    drive.command(Command::Set {
        key: SettingKey::Permission,
        value: Some("plan".into()),
    });
    drive.reply("set_permission_mode", json!({"mode": "plan"}));
    assert_eq!(after(&mut turn(drive)), comes("파일 수정 허용"));
}

#[test]
fn a_plan_that_is_not_shown_is_not_approved() {
    for input in [json!({}), json!({"plan": ""}), json!({"plan": 1})] {
        let mut drive = working();
        let step = drive.line(&json!({"type": "assistant", "session_id": ID,
            "message": {"id": "msg_1", "content": [
                {"type": "tool_use", "id": "t", "name": "ExitPlanMode", "input": input}]}}));
        assert_eq!(step.events, [], "{input}");
        let step = drive.line(&asks("p", "ExitPlanMode", input));
        let card = card(&step);
        assert!(!card.complete);
        assert_eq!(card.about, None);
        assert_eq!(
            card.answers,
            [ChatChoice::Refuse, ChatChoice::RefuseAndStop]
        );
        let step = drive.command(choose("g1-p", ChatChoice::AllowOnce));
        assert_eq!(step.writes.len(), 0);
    }
}

#[test]
fn the_recorded_questions_and_plan() {
    let play = Play::default();
    for (name, line) in [("q_stdio_many", 10), ("q_stdio_free", 10)] {
        let replayed = replay(name, None, &play);
        let written: Vec<&Value> = (replayed.writes.iter())
            .filter(|(at, _)| *at == line)
            .map(|(_, sent)| &sent["response"]["response"])
            .collect();
        let traced = &trace(name)[line - 1]["msg"]["response"]["response"];
        assert_eq!(written, [traced], "{name}");
        assert!(
            matches!(replayed.at(line), [Event::RequestClosed { .. }]),
            "{name}: {:?}",
            replayed.at(line)
        );
    }
    let many = replay("q_stdio_many", None, &play);
    let ChatAsk::Question { fields, .. } = card_of(many.at(9)).ask else {
        panic!("a question");
    };
    let kinds: Vec<_> = (fields.iter())
        .map(|field| {
            let values: Vec<&str> = field.options.iter().map(|o| o.value.as_str()).collect();
            (field.name.as_str(), field.kind, values)
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("q1", FieldKind::One, vec!["SQLite", "Postgres"]),
            ("q2", FieldKind::Many, vec!["Auth", "Logs", "Metrics"]),
        ]
    );

    let plan = replay("e5_plan", None, &play);
    let shown = "# Plan\n1. do it\n2. check";
    let item = Event::Item(ItemUpdate {
        key: "g1-t1/toolu_2_0".into(),
        turn: Some("g1-t1".into()),
        open: false,
        body: ChatItemBody::Plan {
            text: shown.into(),
            steps: None,
        },
    });
    assert!(plan.at(21).contains(&item), "{:?}", plan.at(21));
    let card = card_of(plan.at(22));
    assert_eq!(card.about.as_deref(), Some("g1-t1/toolu_2_0"));
    assert_eq!(
        card.ask,
        ChatAsk::Permission {
            action: PermissionAction::Tool,
            subject: shown.into(),
            folder: None,
            files: Vec::new(),
            reason: Some(format!(
                "{}\n계획 파일: /fixture/config/plans/tool-write-input-file-path-jiggly-abelson.md",
                comes("실행 전에 묻기")
            )),
        }
    );
    let once = [
        ChatChoice::AllowOnce,
        ChatChoice::Refuse,
        ChatChoice::RefuseAndStop,
    ];
    assert_eq!(card.answers, once);
    assert!(matches!(plan.at(23), [Event::RequestClosed { .. }]));
    assert_eq!(plan.at(27), []);
    let reported = Event::Reported(ReportedSettings {
        permission: Some(ReportedPermission {
            value: Some("default".into()),
            detail: "default".into(),
        }),
        ..ReportedSettings::default()
    });
    let chose = Event::Chose {
        key: SettingKey::Permission,
        value: Some("default".into()),
    };
    assert_eq!(plan.at(52), [reported, chose]);
}

fn card_of(events: &[Event]) -> ChatRequest {
    card(&Step {
        events: events.to_vec(),
        ..Step::default()
    })
}

/// A tool's line with half a character is mended before anything reads it, so what the card shows,
/// what is compared and what is given back are the same text.
#[test]
fn half_a_character_is_shown_and_given_back_alike() {
    let raw = |drive: &mut Drive, line: Value| {
        let line = line.to_string().replace("HALF", "\\ud83d");
        drive.input(super::replay::out(line.as_bytes()))
    };
    let mut drive = working();
    let asked = question("WhichHALF?", false);
    let step = raw(
        &mut drive,
        asks("q", "AskUserQuestion", json!({"questions": [asked]})),
    );
    let ChatAsk::Question { fields, .. } = card(&step).ask else {
        panic!("a question");
    };
    assert_eq!(fields[0].label, "Which\u{fffd}?");
    let step = drive.command(fill(&[("q1", &["Auth"])]));
    let given = &sent(&step)[0]["response"]["response"]["updatedInput"];
    assert_eq!(given["questions"][0]["question"], "Which\u{fffd}?");
    assert_eq!(given["answers"], json!({"Which\u{fffd}?": "Auth"}));

    let call = json!({"type": "assistant", "session_id": ID, "message": {"id": "msg_1",
        "content": [{"type": "tool_use", "id": "t", "name": "Bash",
            "input": {"command": "echo HALF"}}]}});
    raw(&mut drive, call);
    let step = raw(
        &mut drive,
        asks("b", "Bash", json!({"command": "echo HALF"})),
    );
    // The item is not told again: it already shows what would run.
    assert_eq!(step.events.len(), 1);
    let ChatAsk::Permission { subject, .. } = card(&step).ask else {
        panic!("a permission");
    };
    assert_eq!(subject, "echo \u{fffd}");
}

#[test]
fn a_card_is_about_the_newest_call_of_a_reused_id() {
    let call = |name: &str, input: Value| {
        json!({"type": "assistant", "session_id": ID, "message": {"id": "msg_1",
            "content": [{"type": "tool_use", "id": "t", "name": name, "input": input}]}})
    };
    let mut drive = working();
    drive.line(&call("Bash", json!({"command": "a"})));
    drive.line(
        &json!({"type": "user", "session_id": ID, "message": {"role": "user",
        "content": [{"type": "tool_result", "tool_use_id": "t", "content": "ok"}]}}),
    );
    drive.line(&call("Bash", json!({"command": "b"})));
    let step = drive.line(&asks("b", "Bash", json!({"command": "b"})));
    assert_eq!(card(&step).about.as_deref(), Some("g1-t1/t~2"));

    let mut drive = working();
    for wanted in ["g1-t1/t", "g1-t1/t~2"] {
        let step = drive.line(&call("ExitPlanMode", plan()));
        assert!(matches!(&step.events[..], [Event::Item(item)] if item.key == wanted));
    }
    let step = drive.line(&asks("p", "ExitPlanMode", plan()));
    assert_eq!(card(&step).about.as_deref(), Some("g1-t1/t~2"));
}

#[test]
fn an_option_that_says_something_unreadable_cannot_be_picked() {
    for name in ["description", "preview"] {
        let mut asked = question("Which?", false);
        asked["options"][0][name] = json!(["no text"]);
        let mut drive = working();
        let step = drive.line(&asks("q", "AskUserQuestion", json!({"questions": [asked]})));
        let card = card(&step);
        assert!(!card.complete, "{name}");
        assert_eq!(
            card.answers,
            [ChatChoice::Refuse, ChatChoice::RefuseAndStop]
        );
    }
}
