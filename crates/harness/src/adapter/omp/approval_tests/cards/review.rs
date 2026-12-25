use super::*;

#[test]
fn review_conflicting_starts_or_title_only_allow_refusal() {
    for conflict in ["duplicate", "name", "command", "gap"] {
        let mut drive = running();
        begin(&mut drive, "c", "bash", json!({"command":"old"}));
        let title = match conflict {
            "duplicate" => {
                begin(&mut drive, "c", "bash", json!({"command":"new"}));
                "Allow tool: bash"
            }
            "gap" => {
                drive.step(Input::Lost);
                "Allow tool: bash"
            }
            "name" => "Allow tool: write",
            _ => "Allow tool: bash\nCommand: new",
        };
        let step = fed(&mut drive, select("u", "c", title, &options("bash")));
        let card = request(&step).1;
        assert!(
            !card.complete && card.answers == [ChatChoice::Refuse],
            "{conflict}"
        );
    }
}

#[test]
fn review_cached_approval_names_the_directory_scope() {
    let mut given = open();
    given.settings.permission = Some("always-ask-cached".into());
    let mut drive = Drive::ready(given);
    drive.told(state(FRESH));
    fed(&mut drive, json!({"type":"agent_start"}));
    begin(&mut drive, "c", "bash", json!({"command":"ls"}));
    let step = fed(
        &mut drive,
        select(
            "u",
            "c",
            "Allow tool: bash",
            &["Approve".into(), "Deny".into()],
        ),
    );
    let card = request(&step).1;
    assert_eq!(card.answers, [ChatChoice::Refuse]);
    assert!(
        card.options[0]
            .label
            .contains("이 폴더에서는 다시 묻지 않습니다")
    );
}

#[test]
fn a_cached_grant_uses_the_directory_option_only() {
    for (mode, expected) in [("always-ask-cached", "Approve"), ("unknown", "Deny")] {
        let mut drive = opened(Some(mode));
        begin(&mut drive, "c", "bash", json!({"command":"ls"}));
        let step = fed(
            &mut drive,
            select(
                "u",
                "c",
                "Allow tool: bash",
                &["Approve".into(), "Deny".into()],
            ),
        );
        let card = request(&step).1;
        let answer = ChatAnswer::Fields {
            fields: vec![FieldAnswer {
                name: OPTION.into(),
                values: vec!["directory".into()],
            }],
        };
        assert_eq!(check_answer(card, &answer).is_ok(), expected == "Approve");
        let sent = command(
            &mut drive,
            Command::Answer {
                request: card.id.clone(),
                answer,
            },
        );
        assert_eq!(written(&sent)[0]["value"], expected);
    }
}

#[test]
fn review_a_background_job_is_only_a_nested_parent() {
    let mut drive = running();
    begin(&mut drive, "c", "bash", json!({"command":"old"}));
    end(
        &mut drive,
        "c",
        false,
        json!({"async":{"state":"running","jobId":"job"}}),
    );
    let mut line = select("u", "c", "Allow tool: bash\nCommand: new", &options("bash"));
    let step = fed(&mut drive, line.clone());
    let card = request(&step).1;
    assert!(card.about.is_none());
    assert_eq!(card.answers, [ChatChoice::Refuse]);
    assert!(shown(card).1.contains("new"));
    line["id"] = "other".into();
    line["parentToolCallId"] = "c".into();
    let nested = fed(&mut drive, line);
    assert!(request(&nested).1.about.is_some());
}
