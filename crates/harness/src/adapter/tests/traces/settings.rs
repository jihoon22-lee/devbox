//! How a changed setting ends, and who may change one.

use super::*;

#[test]
fn a_set_ends_with_its_own_value_or_a_refusal() {
    let effort = |value: &str| {
        Event::Reported(ReportedSettings {
            effort: Some(value.into()),
            ..ReportedSettings::default()
        })
    };
    let permission = |value: Option<&str>, detail: &str| {
        Event::Reported(ReportedSettings {
            permission: Some(ReportedPermission {
                value: value.map(str::to_owned),
                detail: detail.into(),
            }),
            ..ReportedSettings::default()
        })
    };
    let refused = |key| Event::SettingRefused {
        key,
        message: String::new(),
    };
    let high = || set(SettingKey::Effort, Some("high"));
    let wide = || set(SettingKey::Permission, Some("wide"));
    let then = |given, events| after_open(vec![(given, Step::default()), line(events)]);
    let kept = [
        then(high(), vec![effort("high-2026"), effort("high")]),
        then(high(), vec![refused(SettingKey::Effort)]),
        then(set_effort(), vec![effort("medium")]),
        then(wide(), vec![permission(Some("wide"), "d")]),
    ];
    for trace in kept {
        assert_eq!(check_contract(&trace), Ok(()));
    }
    let broken = [
        (
            then(high(), vec![effort("high-2026")]),
            "every Set finishes",
        ),
        (
            then(wide(), vec![permission(None, "wide")]),
            "every Set finishes",
        ),
        (
            then(high(), vec![refused(SettingKey::Model)]),
            "SettingRefused only for a Set",
        ),
        (
            after_open(vec![
                (set(SettingKey::Effort, Some("low")), Step::default()),
                (high(), Step::default()),
            ]),
            "one Set is given at a time",
        ),
    ];
    for (row, (trace, rule)) in broken.into_iter().enumerate() {
        let found = check_contract(&trace).map_err(|broken| broken.rule);
        assert_eq!(found, Err(rule), "broken row {row}");
    }
}

#[test]
fn a_setting_is_chosen_only_by_an_answer() {
    let chose = |key, value: Option<&str>| Event::Chose {
        key,
        value: value.map(str::to_owned),
    };
    let wide = || chose(SettingKey::Permission, Some("wide"));
    let closed = || Event::RequestClosed {
        request: "r".into(),
    };
    let answered = |mut rest: Vec<(Input<'static>, Step)>| {
        let mut steps = vec![line(vec![request()]), (answer_request(), Step::default())];
        steps.append(&mut rest);
        after_open(steps)
    };
    for trace in [
        answered(vec![line(vec![closed()]), line(vec![wide()])]),
        answered(vec![line(vec![closed(), chose(SettingKey::Model, None)])]),
    ] {
        assert_eq!(check_contract(&trace), Ok(()));
    }
    let unasked = "a setting is chosen only by an answer";
    let broken = [
        (after_open(vec![line(vec![wide()])]), unasked),
        (after_open(vec![line(vec![request(), wide()])]), unasked),
        (
            answered(vec![
                line(vec![closed()]),
                (set(SettingKey::Effort, Some("high")), Step::default()),
                line(vec![chose(SettingKey::Effort, Some("high"))]),
            ]),
            "every Set finishes",
        ),
    ];
    for (row, (trace, rule)) in broken.into_iter().enumerate() {
        let found = check_contract(&trace).map_err(|broken| broken.rule);
        assert_eq!(found, Err(rule), "broken row {row}");
    }
}

/// Work of a subagent goes on while a new instruction waits for its answer.
#[test]
fn an_item_without_a_turn_is_no_answer() {
    let command = |turn: Option<&str>| {
        Event::Item(ItemUpdate {
            key: "c".into(),
            turn: turn.map(str::to_owned),
            open: false,
            body: ChatItemBody::Command {
                command: "ls".into(),
                folder: None,
                output: ChatOutput::default(),
                exit_code: None,
                status: ItemStatus::Done,
            },
        })
    };
    let trace = |turn| {
        after_open(vec![
            (instruct("i"), Step::default()),
            line(vec![command(turn)]),
            line(vec![
                accepted(),
                started(TurnBy::User),
                ended(TurnEnd::Completed),
            ]),
        ])
    };
    assert_eq!(check_contract(&trace(None)), Ok(()));
    let found = check_contract(&trace(Some("t"))).map_err(|broken| broken.rule);
    assert_eq!(
        found,
        Err("Accepted comes before the first item of the answer")
    );
}
