//! Reduced exchanges from codex-approve-1, codex-resume-1 and codex-ask-1.
use super::{Drive, instruct, item, open_of, started};
use crate::adapter::codex::Codex;
use crate::adapter::*;
use crate::delegate::{Delegate, DelegateWay, ServerParent, own_tool};
use crate::model::*;
use serde_json::json;

const SERVER: &str = "devbox_delegate_1a2b3c4d";

fn delegated() -> Open {
    let mut open = open_of("/w");
    open.delegate = Some(Delegate {
        server: SERVER.into(),
        program: "/bin/devbox".into(),
        arguments: vec!["agent-tools".into(), "/run/ask".into()],
    });
    open
}

#[test]
fn start_and_resume_each_give_only_our_server_approval() {
    for resume in [false, true] {
        let mut open = delegated();
        open.conversation = resume.then(|| Conversation {
            id: "t-1".into(),
            used: true,
        });
        let mut off = open.clone();
        off.delegate = None;
        assert_eq!(Codex.arguments(&open), Codex.arguments(&off));
        let plain = Drive::configured(off, json!([]));
        let mut expected = plain.thread_request().clone();
        expected["params"]["config"]["mcp_servers"] = json!({SERVER: {
            "command": "/bin/devbox", "args": ["agent-tools", "/run/ask"],
            "default_tools_approval_mode": "approve"
        }});
        let mut drive = Drive::opened(open.clone());
        assert_eq!(drive.thread_request(), &expected);
        assert_eq!(
            expected["method"],
            if resume {
                "thread/resume"
            } else {
                "thread/start"
            }
        );
        drive.command(instruct("i-1", ChosenSettings::default()));
        drive.line(&started("u-1"));
        let step = drive.line(&item(
            "item/completed",
            json!({
                "type": "mcpToolCall", "id": "call_2_0", "server": SERVER,
                "tool": "list_targets", "status": "completed", "arguments": {},
                "result": {"content": [{"type": "text", "text": "ANSWER_FROM_ours {}"}]}
            }),
        ));
        assert!(step.events.iter().any(|event| matches!(event,
            Event::Item(ItemUpdate { body: ChatItemBody::Tool { server, name, output, .. }, .. })
                if own_tool(server.as_deref(), name, &open) == Some("list_targets")
                    && output.text == "ANSWER_FROM_ours {}"
        )));
    }
}

#[test]
fn another_servers_call_is_still_asked() {
    for server in ["devbox", SERVER] {
        let mut drive = Drive::opened(delegated());
        let step = drive.line(&json!({
            "method": "mcpServer/elicitation/request", "id": 0, "params": {
                "threadId": "t-1", "turnId": "u", "serverName": server, "mode": "form",
                "_meta": {"codex_approval_kind": "mcp_tool_call", "tool_name": "start_child",
                    "tool_params": {"target": "t1", "instruction": "hi"}},
                "message": "Allow?", "requestedSchema": {"type": "object", "properties": {}}
            }
        }));
        assert!(step.writes.is_empty());
        assert!(step.events.iter().any(|event| matches!(event,
            Event::Item(ItemUpdate { body: ChatItemBody::Request(ChatRequest {
                ask: ChatAsk::Permission { subject, .. }, .. }), open: true, .. })
                if subject.starts_with(&format!("{server} · start_child"))
        )));
    }
}

#[test]
fn the_note_says_that_commands_run() {
    let choices = Codex.permissions(FolderSettings::Use, &[], "codex");
    assert_eq!(choices[1].value, "workspace");
    assert_eq!(
        choices[1].note,
        "작업 폴더 안에서는 파일 수정과 명령 실행을 묻지 않습니다. 그 밖은 먼저 묻습니다"
    );
}

#[test]
fn the_folder_check_ignores_our_layer() {
    let mut open = delegated();
    open.trust = FolderSettings::Use;
    open.shown = vec!["/w/.codex/skills/a/SKILL.md".into()];
    let server = json!({"mcp_servers": {SERVER: {"command": "/bin/devbox"}}});
    let layer = json!({"name": {"type": "sessionFlags"}, "config": server});
    let drive = Drive::configured(open.clone(), json!([layer]));
    assert!(drive.failure().is_none());
    assert_eq!(drive.thread_request()["method"], "thread/start");
    // The very same keys from an unshown project file must still stop the opening.
    let folder =
        json!({"name": {"type": "project", "dotCodexFolder": "/w/.codex"}, "config": server});
    let drive = Drive::configured(open, json!([folder]));
    assert!(matches!(
        drive.failure(),
        Some(OpenFailure::FolderFiles { .. })
    ));
}

#[test]
fn delegation_is_told_as_it_is() {
    let support = match Codex.delegates() {
        DelegateWay::Server {
            parent: ServerParent::Tool,
            again: false,
        } => Support::Yes,
        DelegateWay::No => Support::Unknown,
        other => panic!("unexpected delegation route {other:?}"),
    };
    assert!(
        Codex
            .support()
            .contains(&(SupportItem::Delegation, support))
    );
}

#[test]
fn another_server_cannot_claim_a_delegation_tool() {
    let open = delegated();
    let mut drive = Drive::opened(open.clone());
    drive.command(instruct("i-1", ChosenSettings::default()));
    drive.line(&started("u-1"));
    let step = drive.line(&item(
        "item/completed",
        json!({
            "type":"mcpToolCall", "id":"call", "server":"other",
            "tool":"start_child", "status":"completed", "arguments":{}
        }),
    ));
    assert!(step.events.iter().any(|event| matches!(event,
        Event::Item(ItemUpdate { body: ChatItemBody::Tool { server, name, .. }, .. })
            if own_tool(server.as_deref(), name, &open).is_none()
    )));
}
