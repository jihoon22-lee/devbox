//! What the card does not show completely can only be refused.

use super::*;

/// The card offers refusals only, and nothing else is taken for it.
fn only_refusals(drive: &mut Drive, request: &ChatRequest) {
    assert!(!request.complete, "{request:?}");
    let refusal = |c: &ChatChoice| matches!(c, ChatChoice::Refuse | ChatChoice::RefuseAndStop);
    assert!(request.answers.iter().all(refusal), "{request:?}");
    let allow = ChatAnswer::Choice {
        choice: ChatChoice::AllowOnce,
    };
    let fields = ChatAnswer::Fields { fields: Vec::new() };
    for answer in [allow, fields] {
        assert!(check_answer(request, &answer).is_err());
        let step = send(drive, &request.id, answer);
        assert!(step.writes.is_empty());
        let request = request.id.clone();
        assert_eq!(step.events, [Event::AnswerFailed { request }]);
    }
    let step = choose(drive, &request.id, ChatChoice::Refuse);
    assert_eq!(step.writes.len(), 1);
}

#[test]
fn a_command_that_is_not_all_there_can_only_be_refused() {
    let long = "x".repeat(65 * 1024);
    let params = [
        json!({"command": long}),
        json!({"command": null}),
        json!({}),
        json!({"command": "y", "kind": "writeStdin"}),
        json!({"command": "y", "kind": "humanCommand"}),
        json!({"command": "y", "reason": 1}),
        json!({"command": "y", "networkApprovalContext": {"host": "h"}}),
        json!({"command": "y", "additionalPermissions": {"network": {"enabled": true}}}),
    ];
    for params in params {
        let mut drive = drive();
        let request = card(&ask(&mut drive, 0, COMMAND, params));
        only_refusals(&mut drive, &request);
    }
}

#[test]
fn files_that_are_not_all_there_can_only_be_refused() {
    let large = added(&"x\n".repeat(128 * 1024));
    let unknown = json!([{"path": "/w/a", "kind": {"type": "chmod"}, "diff": ""}]);
    let bare = json!([{"path": "/w/a", "kind": {"type": "add"}}]);
    let rows = [
        None,
        Some(json!([])),
        Some(large),
        Some(unknown),
        Some(bare),
    ];
    for (row, changes) in rows.into_iter().enumerate() {
        let mut drive = drive();
        if let Some(changes) = changes {
            file_item(&mut drive, changes);
        }
        let request = card(&ask(&mut drive, 0, FILES, json!({})));
        assert!(!request.complete, "row {row}");
        only_refusals(&mut drive, &request);
    }
    let mut drive = drive();
    file_item(&mut drive, added("x\n"));
    let request = card(&ask(&mut drive, 0, FILES, json!({"grantRoot": "/w"})));
    only_refusals(&mut drive, &request);
}

#[test]
fn a_form_or_question_that_cannot_be_read_can_only_be_refused() {
    let approval = |meta: Value| {
        json!({"serverName": "s", "mode": "form", "message": "Allow?", "_meta": meta,
            "requestedSchema": {"type": "object", "properties": {}}})
    };
    let asked = [
        (ELICITATION, form(json!({"a": {"type": "object"}}))),
        (
            ELICITATION,
            form(json!({"a": {"type": "array", "items": {}}})),
        ),
        (
            ELICITATION,
            json!({"serverName": "s", "mode": "openai/form", "message": "m",
                "requestedSchema": {}}),
        ),
        (
            ELICITATION,
            approval(json!({"codex_approval_kind": "later", "tool_name": "t",
                "tool_params": {}})),
        ),
        (
            ELICITATION,
            approval(json!({"codex_approval_kind": "mcp_tool_call", "tool_name": "t"})),
        ),
        (INPUT, json!({"questions": [{"question": "no id"}]})),
        (INPUT, json!({"questions": []})),
        (
            INPUT,
            json!({"questions": [{"id": "a", "question": "1"}, {"id": "a", "question": "2"}]}),
        ),
        (PERMISSIONS, json!({"cwd": "/w"})),
    ];
    for (method, params) in asked {
        let mut drive = drive();
        let request = card(&ask(&mut drive, 0, method, params.clone()));
        assert!(!request.complete, "{params}");
        only_refusals(&mut drive, &request);
    }
}
