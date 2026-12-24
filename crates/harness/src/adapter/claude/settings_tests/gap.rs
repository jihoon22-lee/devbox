//! A `Set` whose lines may be missing.

use super::*;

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
