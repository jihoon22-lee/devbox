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

#[test]
fn look_task_and_elided_arguments_must_agree_with_the_title() {
    for (tool, start, title) in [
        (
            "task",
            json!({"agent":"writer","task":"original"}),
            "Agent: reader\nTask:\nchanged",
        ),
        (
            "task",
            json!({"agent":"writer","task":"original"}),
            "Agent: writer\nTask:\nchanged",
        ),
        (
            "task",
            json!({"tasks":[{"agent":"writer","task":"x"},{"agent":"reader","task":"original"}]}),
            "Batch agents: writer ×1, reader ×1\nAgent: writer\nTask:\nx\nAgent: reader\nTask:\nchanged",
        ),
        (
            "task",
            json!({"agent":"writer","task":"original"}),
            "Agent: changed",
        ),
        (
            "mcp__x",
            json!({"text":"original"}),
            "Arguments:\n{\n  \"text\": \"changed[…4ch elided…]\"\n}",
        ),
        (
            "bash",
            json!({"command":"original"}),
            "Command: ori[…4ch elided…]changed",
        ),
    ] {
        let mut drive = running();
        begin(&mut drive, "c", tool, start);
        let title = format!("Allow tool: {tool}\n{title}");
        let step = fed(&mut drive, select("u", "c", &title, &options(tool)));
        let card = request(&step).1;
        assert!(
            !card.complete && card.answers == [ChatChoice::Refuse],
            "{title}"
        );
        let text = format!("{:?}", card.ask);
        assert!(
            text.contains("original") && text.contains("changed"),
            "{text}"
        );
    }
}

#[test]
fn look_a_visible_prefix_and_suffix_can_identify_shortened_arguments() {
    let mut drive = running();
    let tool = "mcp__x";
    begin(&mut drive, "c", tool, json!({"text":"original"}));
    let title = "Allow tool: mcp__x\nArguments:\n{\n  \"text\": \"ori[…3ch elided…]al\"\n}";
    let step = fed(&mut drive, select("u", "c", title, &options(tool)));
    let card = request(&step).1;
    assert!(
        card.complete && card.answers.contains(&ChatChoice::AllowOnce),
        "{card:?}"
    );
}
