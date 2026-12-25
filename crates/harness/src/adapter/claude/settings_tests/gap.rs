//! A `Set` whose lines may be missing.

use super::*;
use crate::adapter::claude::recover_tests::settle;

/// What is set, the answers that came before the gap, and the line that goes out again.
type Row<'a> = (SettingKey, Option<&'a str>, &'a [(&'a str, Value)], Value);

/// The answer may be among the missing lines: the `Set` starts again, and its old answer is
/// not taken for the new one's.
#[test]
fn a_set_starts_again_after_a_gap() {
    let rows: [Row<'_>; 7] = [
        (SettingKey::Model, Some("sonnet"), &[], model("sonnet")),
        (
            SettingKey::Model,
            Some("sonnet"),
            &[("set_model", json!({"model": "claude-sonnet-5-6"}))],
            model("sonnet"),
        ),
        (
            SettingKey::Model,
            None,
            &[("get_settings", settings()), ("set_model", json!({}))],
            get(),
        ),
        (
            SettingKey::Effort,
            Some("low"),
            &[("get_settings", settings())],
            get(),
        ),
        (
            SettingKey::Effort,
            None,
            &[
                ("get_settings", settings()),
                ("apply_flag_settings", json!({})),
            ],
            get(),
        ),
        (
            SettingKey::Permission,
            Some("acceptEdits"),
            &[
                ("get_settings", settings()),
                ("apply_flag_settings", json!({})),
            ],
            mode("acceptEdits"),
        ),
        (
            SettingKey::Permission,
            Some("acceptEdits"),
            &[("get_settings", settings())],
            get(),
        ),
    ];
    for (key, value, before, again) in rows {
        let mut drive = if key == SettingKey::Permission {
            opened_without_asking()
        } else {
            Drive::opened(open_of("/w"))
        };
        set(&mut drive, key, value);
        for (subtype, body) in before {
            drive.reply(subtype, body.clone());
        }
        let late = drive.sent.last().expect("a request")["request_id"].clone();
        let from = drive.requests().len();
        let step = drive.input(Input::Lost);
        assert_eq!(step.events, [], "{key:?} {value:?}");
        let wrote = since(&drive, from);
        assert_eq!(wrote[1..], [again], "{key:?} {value:?}");
        assert_eq!(wrote[0]["subtype"], "initialize");

        let from = drive.requests().len();
        let late = json!({"type": "control_response",
            "response": {"subtype": "error", "request_id": late, "error": "old"}});
        assert_eq!(drive.line(&late), Step::default(), "{key:?} {value:?}");
        assert_eq!(since(&drive, from).len(), 0);
    }

    // To its end, with the look at the files of the folder.
    let mut drive = Drive::opened(open_of("/w"));
    set(&mut drive, SettingKey::Effort, Some("low"));
    drive.input(Input::Lost);
    let mut answer = settings();
    answer["sources"] = json!([{"source": "projectSettings"}]);
    drive.reply("get_settings", settings());
    let step = drive.reply("get_settings", answer);
    assert!(
        matches!(&step.events[..], [Event::SettingRefused { key: SettingKey::Effort, message }]
            if !message.is_empty())
    );
}

/// The answer may itself be the line that is too long: asked for again and again, it would never
/// end.
#[test]
fn a_set_starts_again_only_once() {
    let again = |drive: &mut Drive, first: &[Value]| {
        let from = drive.requests().len();
        let stream = Stream::Out;
        assert_eq!(drive.input(Input::TooLong { stream }).events, []);
        assert_eq!(since(drive, from)[1..], *first);
        settle(drive, "idle", &[]);
    };
    for (key, value) in [
        (SettingKey::Model, "sonnet"),
        (SettingKey::Effort, "low"),
        (SettingKey::Permission, "acceptEdits"),
    ] {
        let mut drive = if key == SettingKey::Permission {
            opened_without_asking()
        } else {
            Drive::opened(open_of("/w"))
        };
        // The next `Set` of the key has its own second try.
        for _ in 0..2 {
            let from = drive.requests().len();
            set(&mut drive, key, Some(value));
            let first = since(&drive, from);
            again(&mut drive, &first);
            let from = drive.requests().len();
            let stream = Stream::Out;
            let step = drive.input(Input::TooLong { stream });
            assert_eq!(step.events, [refused(key, "")]);
            let wrote = since(&drive, from);
            assert_eq!(wrote.len(), 1, "{wrote:?}");
            assert_eq!(wrote[0]["subtype"], "initialize");
            settle(&mut drive, "idle", &[]);
        }
    }

    // Also after one that came to its end.
    let mut drive = Drive::opened(open_of("/w"));
    for _ in 0..2 {
        set(&mut drive, SettingKey::Effort, Some("low"));
        again(&mut drive, &[get()]);
        drive.reply("get_settings", settings());
        drive.reply("get_settings", settings());
        drive.reply("apply_flag_settings", json!({}));
        let step = drive.reply("get_settings", applied("claude-opus-5-6", Some("low")));
        assert_eq!(step.events, [model_and_effort("opus", "low")]);
    }
}
