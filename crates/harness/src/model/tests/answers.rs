use super::{KIB, field, option, permission, question};
use crate::model::*;

#[test]
fn shown_follows_what_was_asked_and_not_the_state() {
    let request = permission(Vec::new());
    let shown = request.shown();
    assert_eq!(shown.len(), 64);
    let answered = ChatRequest {
        state: RequestState::Gone,
        ..request.clone()
    };
    assert_eq!(answered.shown(), shown);
    let mut other = request.clone();
    let ChatAsk::Permission { subject, .. } = &mut other.ask else {
        panic!("not a permission")
    };
    subject.push('!');
    let changed = [
        other,
        ChatRequest {
            requester: Some("review".into()),
            ..request.clone()
        },
        ChatRequest {
            answers: vec![ChatChoice::Refuse],
            ..request.clone()
        },
        ChatRequest {
            complete: false,
            ..request.clone()
        },
        ChatRequest {
            about: None,
            ..request
        },
    ];
    for request in changed {
        assert_ne!(request.shown(), shown);
    }
}

/// Existing cards keep the name of what they showed: an answer on its way still fits.
#[test]
fn a_card_without_options_of_the_tool_is_named_as_before() {
    let request = permission(Vec::new());
    let parts = (&request.about, &request.ask, &request.answers, true);
    let before = serde_json::to_vec(&parts).expect("JSON");
    assert_eq!(request.shown(), crate::model::text::sha256_hex(&before));
    let stored = serde_json::to_string(&request).expect("JSON");
    assert!(!stored.contains("options"), "{stored}");

    let own = own_options(&[("0", "Yes", false), ("1", "No", true)]);
    let mut names = vec![request.shown(), own.shown()];
    let changed = [
        own_options(&[("0", "Yes!", false), ("1", "No", true)]),
        own_options(&[("0", "Yes", false), ("1", "No", false)]),
        own_options(&[("0", "Yes", false)]),
    ];
    names.extend(changed.iter().map(ChatRequest::shown));
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 5);
}

/// An approval with these options of the tool: value, label and whether it refuses.
fn own_options(options: &[(&str, &str, bool)]) -> ChatRequest {
    let options = options.iter().map(|(value, label, refuses)| ToolOption {
        value: (*value).into(),
        label: (*label).into(),
        refuses: *refuses,
    });
    ChatRequest {
        answers: vec![ChatChoice::Refuse],
        options: options.collect(),
        ..permission(Vec::new())
    }
}

#[test]
fn an_option_of_the_tool_is_picked_by_its_value() {
    let own = own_options(&[("0", "Yes", false), ("1", "No", true)]);
    for value in ["0", "1"] {
        assert_eq!(check_answer(&own, &fields(&[(OPTION, &[value])])), Ok(()));
    }
    assert_eq!(check_answer(&own, &choice(ChatChoice::Refuse)), Ok(()));
    type Given<'a> = &'a [(&'a str, &'a [&'a str])];
    let wrong: [(Given<'_>, &str); 6] = [
        (&[], OPTION),
        (&[(OPTION, &[])], OPTION),
        (&[(OPTION, &["2"])], OPTION),
        (&[(OPTION, &["0", "1"])], OPTION),
        (&[(OPTION, &["0"]), (OPTION, &["1"])], OPTION),
        (&[("other", &["0"])], "other"),
    ];
    for (given, field) in wrong {
        let said = check_answer(&own, &fields(given));
        assert_eq!(said, Err(field.into()), "{given:?}");
    }
    let once = check_answer(&own, &choice(ChatChoice::AllowOnce));
    assert_eq!(once, Err("choice".into()));
    // Only what the card shows can be picked.
    let cut = ChatRequest {
        complete: false,
        ..own
    };
    let said = check_answer(&cut, &fields(&[(OPTION, &["1"])]));
    assert_eq!(said, Err("fields".into()));
    let none = check_answer(&permission(Vec::new()), &fields(&[(OPTION, &["0"])]));
    assert_eq!(none, Err("fields".into()));
}

fn fields(values: &[(&str, &[&str])]) -> ChatAnswer {
    let fields = values
        .iter()
        .map(|(name, values)| FieldAnswer {
            name: (*name).into(),
            values: values.iter().map(|v| (*v).into()).collect(),
        })
        .collect();
    ChatAnswer::Fields { fields }
}

fn choice(choice: ChatChoice) -> ChatAnswer {
    ChatAnswer::Choice { choice }
}

#[test]
fn an_answer_is_checked_against_its_request() {
    let permission = permission(Vec::new());
    let bare = question(Vec::new());
    let asked = question(vec![
        ChatField {
            required: true,
            options: vec![option("x"), option("y")],
            ..field("one", FieldKind::One)
        },
        ChatField {
            options: vec![option("x")],
            ..field("many", FieldKind::Many)
        },
        ChatField {
            options: vec![option("x")],
            other: true,
            ..field("free", FieldKind::One)
        },
        field("number", FieldKind::Number),
        field("date", FieldKind::Date),
        field("text", FieldKind::Text),
    ]);
    let long = "t".repeat(64 * KIB + 1);
    let ok = |request: &ChatRequest, answer: ChatAnswer| {
        assert_eq!(check_answer(request, &answer), Ok(()))
    };
    let err = |request: &ChatRequest, answer: ChatAnswer, name: &str| {
        assert_eq!(
            check_answer(request, &answer),
            Err(name.to_owned()),
            "{answer:?}"
        );
    };

    for request in [&permission, &bare, &asked] {
        ok(request, choice(ChatChoice::Refuse));
        ok(request, choice(ChatChoice::RefuseAndStop));
    }
    ok(&permission, choice(ChatChoice::AllowOnce));
    err(&permission, choice(ChatChoice::Accept), "choice");
    err(&permission, fields(&[]), "fields");
    ok(&bare, choice(ChatChoice::Accept));
    err(&bare, choice(ChatChoice::AllowOnce), "choice");
    err(&bare, fields(&[]), "fields");
    err(&asked, choice(ChatChoice::Accept), "choice");

    ok(&asked, fields(&[("one", &["x"])]));
    ok(
        &asked,
        fields(&[
            ("one", &["y"]),
            ("many", &["x"]),
            ("free", &["typed"]),
            ("number", &["-1.5e3"]),
            ("date", &["2028-02-29"]),
            ("text", &[""]),
        ]),
    );
    err(&asked, fields(&[]), "one");
    err(&asked, fields(&[("one", &[""])]), "one");
    err(&asked, fields(&[("one", &["x", "y"])]), "one");
    err(&asked, fields(&[("one", &["z"])]), "one");
    err(&asked, fields(&[("one", &["x"]), ("one", &["x"])]), "one");
    err(&asked, fields(&[("one", &["x"]), ("nope", &["x"])]), "nope");
    err(&asked, fields(&[("one", &["x"]), ("", &["x"])]), "");
    err(
        &asked,
        fields(&[("one", &["x"]), ("many", &["x", "z"])]),
        "many",
    );
    for bad in ["1,5", " 1", "NaN", "0x1"] {
        err(
            &asked,
            fields(&[("one", &["x"]), ("number", &[bad])]),
            "number",
        );
    }
    for bad in [
        "2027-02-29",
        "2026-13-01",
        "2026-1-01",
        "+026-01-01",
        "2026-01-00",
    ] {
        err(&asked, fields(&[("one", &["x"]), ("date", &[bad])]), "date");
    }
    err(
        &asked,
        fields(&[("one", &["x"]), ("text", &[long.as_str()])]),
        "text",
    );

    let cut = ChatRequest {
        complete: false,
        ..asked
    };
    err(&cut, fields(&[("one", &["x"])]), "fields");
    ok(&cut, choice(ChatChoice::Refuse));
    let cut = ChatRequest {
        complete: false,
        ..permission
    };
    err(&cut, choice(ChatChoice::AllowOnce), "choice");
}
