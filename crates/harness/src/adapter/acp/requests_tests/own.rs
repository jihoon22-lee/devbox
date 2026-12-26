//! Approvals that are answered with the tool's own options.

use super::*;
use crate::adapter::registered::Registered;
use crate::model::{OPTION, ToolOption};

fn offered(options: Value) -> (Talk, ChatRequest, Step) {
    let mut talk = asked(&Registered);
    let step = talk.line(&permission(json!(7), shell("c", "ls"), options));
    let card = card(&step.events);
    (talk, card, step)
}

fn picks(request: &str, name: &str, values: &[&str]) -> Input<'static> {
    let values = values.iter().map(ToString::to_string).collect();
    let name = name.into();
    Input::Do(Command::Answer {
        request: request.into(),
        answer: ChatAnswer::Fields {
            fields: vec![FieldAnswer { name, values }],
        },
    })
}

#[test]
fn every_option_has_the_name_the_tool_gave_it() {
    let options = json!([
        {"optionId": "a", "kind": "allow_always", "name": "Always allow ls"},
        {"optionId": "b", "kind": "ask_captain", "name": "Ask the captain"},
        {"optionId": "c", "name": "Hm\u{202e}"},
        {"optionId": "d", "kind": "reject_always", "name": "Never"},
        {"optionId": "e", "kind": "reject_once", "name": "Not now"},
    ]);
    let wanted = [
        ("Always allow ls", false),
        ("Ask the captain", false),
        ("Hm\\u{202e}", false),
        ("Never", true),
        ("Not now", true),
    ];
    let wanted: Vec<ToolOption> = (0..)
        .zip(wanted)
        .map(|(at, (label, refuses)): (u32, _)| ToolOption {
            value: at.to_string(),
            label: label.into(),
            refuses,
        })
        .collect();
    for (value, id) in [("0", "a"), ("1", "b"), ("2", "c"), ("3", "d"), ("4", "e")] {
        let (mut talk, card, _) = offered(options.clone());
        assert!(card.complete);
        assert_eq!(card.options, wanted);
        // None of them is our "once".
        assert_eq!(card.answers, [Refuse]);
        assert!(!talk.saved().contains("captain"));
        let step = talk.feed(picks(&card.id, OPTION, &[value]));
        assert_eq!(sent(&step), [selected(7, id)]);
    }
    let (mut talk, card, _) = offered(options);
    for wrong in [
        picks(&card.id, OPTION, &["5"]),
        picks(&card.id, OPTION, &["01"]),
        picks(&card.id, OPTION, &[]),
        picks(&card.id, OPTION, &["0", "1"]),
        picks(&card.id, "other", &["0"]),
        answer(&card.id, AllowOnce),
    ] {
        let step = talk.feed(wrong);
        assert_eq!(sent(&step), [Value::Null; 0]);
        assert_eq!(step.events, [failed_answer(&card.id)]);
    }
    let step = talk.feed(answer(&card.id, Refuse));
    assert_eq!(sent(&step), [selected(7, "e")]);
}

#[test]
fn what_cannot_be_shown_or_sent_back_can_only_be_refused() {
    let one = |id: &str, name: &str| json!({"optionId": id, "kind": "allow_once", "name": name});
    let long = "x".repeat(257);
    for options in [
        json!([]),
        json!(null),
        json!([one("a", "A"), one("a", "B")]),
        json!([one("a", "A"), one("b", " ")]),
        json!([one("a", "A"), {"optionId": "b", "kind": "allow_once"}]),
        json!([one("a", "A"), {"name": "B", "kind": "allow_once"}]),
        json!([one("a", "A"), one(&long, "B")]),
        json!([one("a", "A"), "b"]),
        json!([one("a", "A"), one("b", &"y".repeat(5000))]),
        json!(
            (0..21)
                .map(|n| one(&n.to_string(), "A"))
                .collect::<Vec<_>>()
        ),
    ] {
        let (mut talk, card, _) = offered(options.clone());
        assert!(!card.complete, "{options}");
        assert_eq!((card.options.len(), &card.answers[..]), (0, &[Refuse][..]));
        let step = talk.feed(picks(&card.id, OPTION, &["0"]));
        assert_eq!(step.events, [failed_answer(&card.id)]);
        assert_eq!(sent(&talk.feed(answer(&card.id, Refuse))), [cancelled(7)]);
    }
}

#[test]
fn a_refusal_of_the_tools_own_refuses_the_call() {
    let options = json!([
        {"optionId": "a", "kind": "allow_once", "name": "Yes"},
        {"optionId": "n", "kind": "reject_always", "name": "Never"},
    ]);
    for (value, status) in [("0", ItemStatus::Failed), ("1", ItemStatus::Refused)] {
        let mut talk = asked(&Registered);
        let mut call = shell("c", "ls");
        let ask = permission(json!(7), call.clone(), options.clone());
        call["sessionUpdate"] = json!("tool_call");
        update(&mut talk, call);
        let card = card(&talk.line(&ask).events);
        talk.feed(picks(&card.id, OPTION, &[value]));
        let over =
            json!({"sessionUpdate": "tool_call_update", "toolCallId": "c", "status": "failed"});
        let events = update(&mut talk, over);
        let ended = events.iter().find_map(|event| match event {
            Event::Item(ItemUpdate {
                body: ChatItemBody::Command { status, .. } | ChatItemBody::Tool { status, .. },
                ..
            }) => Some(*status),
            Event::Closed { status, .. } => Some(*status),
            _ => None,
        });
        assert_eq!(ended, Some(status), "{events:?}");
    }
}

#[test]
fn our_refusal_is_for_this_once_whatever_the_tool_calls_its_own() {
    // Neither what lasts nor what only sounds like it is sent in its place.
    let lasting = json!({"optionId": "never", "kind": "reject_always", "name": "Never"});
    let sounds = json!({"optionId": "yes", "kind": "allow_always", "name": "거절"});
    let once = json!({"optionId": "no", "kind": "reject_once", "name": "Not now"});
    for (options, sends) in [
        (json!([lasting]), cancelled(7)),
        (json!([sounds]), cancelled(7)),
        (json!([sounds, lasting, once]), selected(7, "no")),
    ] {
        let (mut talk, card, _) = offered(options);
        assert!(card.complete);
        assert_eq!(card.answers, [Refuse]);
        assert_eq!(sent(&talk.feed(answer(&card.id, Refuse))), [sends]);
    }
}

/// A registered tool offering one approval option.
fn unnamed(mut call: Value) -> ChatRequest {
    call["toolCallId"] = json!("c");
    let yes = json!([{"optionId": "yes", "kind": "allow_once", "name": "Yes"}]);
    let mut talk = asked(&Registered);
    card(&talk.line(&permission(json!(7), call, yes)).events)
}

#[test]
fn a_title_alone_can_only_be_refused() {
    let diff = json!([{"type": "diff", "path": "/a", "newText": "x"}]);
    let bare = json!({"title": "Deploy"});
    let empty = json!({"title": "Deploy", "rawInput": {}});
    for call in [bare, empty.clone()] {
        let card = unnamed(call.clone());
        let expected = (PermissionAction::Tool, "Deploy", None, None);
        assert_eq!(parts(&card), expected);
        assert!(!card.complete, "{call}");
        assert_eq!((card.options.len(), &card.answers[..]), (0, &[Refuse][..]));
    }
    // A name says what is called, and a diff what is changed.
    for (field, value) in [("name", json!("deploy")), ("content", diff)] {
        let mut call = empty.clone();
        call[field] = value;
        assert!(unnamed(call).complete, "{field}");
    }
}

#[test]
fn a_call_without_a_name_says_its_title_and_where() {
    use PermissionAction::{Files, Tool};
    let drop = "DROP TABLE users";
    let query = |title: &str| json!({"title": title, "rawInput": {"command": drop}});
    let diff = json!([{"type": "diff", "path": "/w/a.txt", "newText": "x"}]);
    let edit = |title: &str| json!({"title": title, "content": diff});
    let at = |mut call: Value, paths: &[&str]| {
        let paths = paths.iter().map(|path| json!({"path": path, "line": 3}));
        call["locations"] = paths.collect();
        call
    };
    let read = json!({"title": "Read", "rawInput": {"path": "a.txt"}});
    for (call, action, subject, reason) in [
        (
            query("prod-db: execute"),
            Tool,
            drop,
            Some("prod-db: execute"),
        ),
        (query("Run\u{202e}"), Tool, drop, Some("Run\\u{202e}")),
        (query(drop), Tool, drop, None),
        (query("TABLE"), Tool, drop, Some("TABLE")),
        (query(" "), Tool, drop, None),
        (json!({"rawInput": {"command": drop}}), Tool, drop, None),
        (
            edit("Undo the release"),
            Files,
            "",
            Some("Undo the release"),
        ),
        (edit("a.txt"), Files, "", None),
        // Where it is, when the card does not say it.
        (
            at(query("Clean"), &["/etc", "/w"]),
            Tool,
            drop,
            Some("Clean\n경로: /etc\n경로: /w"),
        ),
        (
            at(edit("Tidy"), &["a.txt", "/w/b.txt"]),
            Files,
            "",
            Some("Tidy\n경로: /w/b.txt"),
        ),
        (
            at(read, &["/w/a.txt", "/w/a"]),
            Tool,
            "Read\n{\n  \"path\": \"a.txt\"\n}",
            Some("경로: /w/a"),
        ),
    ] {
        let card = unnamed(call.clone());
        assert_eq!(parts(&card), (action, subject, None, reason), "{call}");
        assert!(card.complete, "{call}");
    }
    // Something is said of a place that cannot be read.
    for places in [json!("/etc"), json!([{"line": 3}])] {
        let mut call = query("Clean");
        call["locations"] = places;
        assert!(!unnamed(call).complete);
    }
}

#[test]
fn command_and_title_words_do_not_hide_a_reported_path() {
    let card = unnamed(json!({
        "title": "Clean",
        "rawInput": {"command": "rm -r build", "cwd": "/tmp"},
        "locations": [{"path": "/w/build"}, {"path": "/w/Clean"}, {"path": "/tmp"},
                      {"path": "/w/build"}]
    }));
    assert!(card.complete);
    assert_eq!(parts(&card).2, Some("/tmp"));
    assert_eq!(
        parts(&card).3,
        Some("Clean\ncwd: /tmp\n경로: /w/build\n경로: /w/Clean")
    );
}

#[test]
fn many_locations_stop_at_the_reason_limit() {
    use super::super::items::RESOLUTIONS;
    let locations: Vec<_> = (0..1000)
        .map(|i| json!({"path": format!("/{i:0255}")}))
        .collect();
    RESOLUTIONS.set(0);
    let card = unnamed(json!({
        "title": "Clean", "rawInput": {"command": "clean"}, "locations": locations
    }));
    let count = RESOLUTIONS.get();
    // Stop after the first line that crosses the limit, resolving each place just once.
    let fitting = (64 * 1024 - "Clean".len()) / ("\n경로: ".len() + 256);
    assert_eq!(count, fitting + 1, "path resolutions");
    assert!(!card.complete);
    assert!(card.options.is_empty());
    assert_eq!(card.answers, [Refuse]);
    assert_eq!(parts(&card).3.expect("reason").len(), 64 * 1024);
}

const LITERAL: &str = r"/w/a\u{200b}b";
const INVISIBLE: &str = "/w/a\u{200b}b";

fn ambiguous(call: Value, locations: usize) {
    let card = unnamed(call);
    assert!(!card.complete, "{card:?}");
    assert_eq!(
        parts(&card).3.expect("reason").matches("경로: ").count(),
        locations
    );
    assert!(card.options.is_empty());
    assert_eq!(card.answers, [Refuse]);
}

#[test]
fn escaped_paths_can_collide_with_an_input_path() {
    ambiguous(
        json!({
            "title": "Read", "rawInput": {"path": LITERAL},
            "locations": [{"path": INVISIBLE}]
        }),
        1,
    );
}

#[test]
fn escaped_paths_can_collide_between_locations() {
    ambiguous(
        json!({
            "title": "Clean", "rawInput": {"command": "clean"},
            "locations": [{"path": INVISIBLE}, {"path": LITERAL}, {"path": INVISIBLE}]
        }),
        2,
    );
}

#[test]
fn escaped_paths_use_the_original_folder_and_file_names() {
    for mut call in [
        json!({"title": "Clean", "rawInput": {"command": "clean", "cwd": INVISIBLE}}),
        json!({"title": "Edit", "content": [{"type": "diff", "path": INVISIBLE, "newText": "x"}]}),
    ] {
        call["locations"] = json!([{"path": "a\u{200b}b"}]);
        let same = unnamed(call.clone());
        assert!(same.complete);
        assert!(!parts(&same).3.unwrap_or_default().contains("경로: "));
        call["locations"] = json!([{"path": LITERAL}]);
        ambiguous(call, 1);
    }
}

#[test]
fn review_refusal_needs_a_unique_id_even_among_unknown_options() {
    let once = json!({"optionId":"n","kind":"reject_once","name":"No"});
    for other in [
        json!({"optionId":"n","kind":"unknown","name":"Maybe"}),
        json!({"optionId":"n","kind":"reject_always","name":"Never"}),
        json!({"optionId":"n","name":"Other"}),
    ] {
        for options in [json!([once, other]), json!([other, once])] {
            let (mut talk, card, _) = offered(options);
            assert!(!card.complete);
            assert_eq!(sent(&talk.feed(answer(&card.id, Refuse))), [cancelled(7)]);
        }
    }
    // Two spellings of the same id still give the peer only one value.
    let mut talk = asked(&Registered);
    let line = br#"{"id":7,"method":"session/request_permission","params":{"sessionId":"n1","toolCall":{"name":"delete","rawInput":{}},"options":[{"optionId":"\u006e","kind":"reject_once","name":"No"},{"optionId":"n","name":"Other"}]}}"#;
    let request = card(&talk.raw(line).events);
    assert_eq!(
        sent(&talk.feed(answer(&request.id, Refuse))),
        [cancelled(7)]
    );
}

#[test]
fn review_named_calls_still_show_the_target() {
    let mut call = json!({"name":"delete","title":"Remove backup","rawInput":{},
        "locations":[{"path":"/backup"}]});
    let card = unnamed(call.clone());
    assert!(card.complete);
    assert!(parts(&card).1.contains("delete"));
    assert_eq!(parts(&card).3, Some("Remove backup\n경로: /backup"));
    for field in ["name", "title"] {
        let mut large = call.clone();
        large[field] = json!("x".repeat(65537));
        let card = unnamed(large);
        assert!(!card.complete);
        assert!(card.options.is_empty());
    }
    for locations in [
        json!([{}]),
        json!([{"path":""}]),
        json!([{"path":INVISIBLE},{"path":LITERAL}]),
        json!([{"path":"x".repeat(65536)}]),
    ] {
        call["locations"] = locations;
        let card = unnamed(call.clone());
        assert!(!card.complete);
        assert!(card.options.is_empty());
    }
}
