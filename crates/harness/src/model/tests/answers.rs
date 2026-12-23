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
