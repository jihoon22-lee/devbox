//! Claude Code's dynamic server and can_use_tool exchange (claude-basic-2).
use super::*;
use crate::adapter::claude::{
    Claude,
    open_tests::{initialized, settings},
};
use crate::delegate::{Delegate, DelegateWay, ServerParent, TOOLS, own_tool};

const SERVER: &str = "devbox_delegate_1a2b3c4d";
const START: &str = "mcp__devbox_delegate_1a2b3c4d__start_child";

fn delegated() -> Open {
    let mut open = open_of("/w");
    open.delegate = Some(Delegate {
        file: None,
        server: SERVER.into(),
        program: "/bin/a b/devbox".into(),
        arguments: vec!["agent-tools".into(), "/run/a b/ask".into()],
    });
    open
}

#[test]
fn the_server_is_one_argument_on_start_and_resume() {
    let profile = ["--strict-mcp-config", "--mcp-config=user.json"].map(str::to_owned);
    assert!(Claude.ignored(&profile).is_empty());
    for resume in [false, true] {
        let mut open = delegated();
        open.conversation = resume.then(|| Conversation {
            id: ID.into(),
            used: true,
        });
        let mut words = Claude.arguments(&open);
        let last = words.pop().expect("one more argument");
        let config: Value =
            serde_json::from_str(last.strip_prefix("--mcp-config=").expect("one word"))
                .expect("JSON");
        assert_eq!(
            config,
            json!({"mcpServers": {SERVER: {
                "command": "/bin/a b/devbox", "args": ["agent-tools", "/run/a b/ask"]
            }}})
        );
        open.delegate = None;
        assert_eq!(words, Claude.arguments(&open));
        assert_eq!(words.contains(&format!("--resume={ID}")), resume);
        assert!(!words.iter().any(|word| word.starts_with("--allowedTools")));
    }
}

#[test]
fn only_our_exact_name_is_allowed() {
    let mut open = delegated();
    open.settings.permission = Some("plan".into());
    let mut first = initialized();
    first["current_permission_mode"] = json!("plan");
    let mut drive = Drive::new(open);
    drive.questions(first, settings());
    drive.reply("apply_flag_settings", json!({}));
    drive.reply("set_permission_mode", json!({"mode": "default"}));
    drive.reply("set_permission_mode", json!({"mode": "plan"}));
    assert!(drive.is_open());
    drive.line(
        &json!({"type": "system", "subtype": "status", "status": "requesting", "session_id": ID}),
    );
    for tool in TOOLS {
        let name = format!("mcp__{SERVER}__{}", tool.name);
        let input = match tool.name {
            "list_targets" => json!({}),
            "start_child" => json!({"target": "t1", "instruction": "hi"}),
            "send_child" => json!({"child": "child-1", "instruction": "더\n보기"}),
            _ => json!({"child": "child-1"}),
        };
        let more =
            json!({"mcp_server": {"name": SERVER, "source": "dynamic"}, "tool_use_id": tool.name});
        let step = drive.line(&asks(tool.name, &name, input.clone(), more));
        assert!(step.events.is_empty());
        assert_eq!(
            sent(&step),
            [responds(
                tool.name,
                json!({"behavior": "allow", "updatedInput": input})
            )]
        );
    }
    for name in [
        "mcp__devbox_delegate_1a2b3c4d__start_child_x",
        "mcp__devbox__start_child",
        "mcp__devbox_delegate_1a2b3c4d__START_CHILD",
        "mcp__DEVBOX_delegate_1a2b3c4d__start_child",
        "mcp__devbox_delegate_1a2b3c4e__start_child",
        "start_child",
        "Bash",
    ] {
        let line = asks(
            name,
            name,
            json!({}),
            json!({"mcp_server": {"name": SERVER}}),
        );
        let step = drive.line(&line);
        assert!(step.writes.is_empty());
        assert_eq!(card(&step), card(&working().line(&line)));
    }
    let duplicate = asks("Bash", START, json!({}), json!({}));
    assert_eq!(sent(&drive.line(&duplicate)), [refusal("Bash")]);
    let turn = drive
        .events
        .iter()
        .find_map(|event| match event {
            Event::TurnStarted { turn, .. } => Some(turn.clone()),
            _ => None,
        })
        .expect("open turn");
    drive.command(Command::Interrupt { turn });
    let stopped = asks("stopped", START, json!({}), json!({"tool_use_id":"s"}));
    assert_eq!(sent(&drive.line(&stopped)), [refusal("stopped")]);
    let mut off = working();
    let step = off.line(&asks("off", START, json!({}), json!({})));
    assert!(step.writes.is_empty());
    card(&step);
}

#[test]
fn delegation_without_a_tool_use_id_gets_a_card() {
    for extra in [json!({}), json!({"tool_use_id":""})] {
        let mut drive = Drive::opened(delegated());
        let step = drive.line(&asks("no-id", START, json!({}), extra));
        assert!(step.writes.is_empty());
        card(&step);
    }
}

#[test]
fn a_subagent_uses_the_same_server() {
    let open = delegated();
    let mut drive = Drive::opened(open.clone());
    let input = json!({"target": "t1", "instruction": "hi"});
    let mut usage = uses("toolu_1_0", START, input.clone());
    usage["parent_tool_use_id"] = json!("inner");
    let initial = drive.line(&usage);
    assert!(initial.events.iter().any(|event| matches!(event,
        Event::Item(ItemUpdate { body: ChatItemBody::Tool { server, name, .. }, .. })
            if own_tool(server.as_deref(), name, &open) == Some("start_child")
    )));
    let step = drive.line(&asks(
        "a",
        START,
        input.clone(),
        json!({"agent_id": "inner", "tool_use_id":"toolu_1_0"}),
    ));
    assert!(step.events.is_empty());
    assert_eq!(
        sent(&step),
        [responds(
            "a",
            json!({"behavior": "allow", "updatedInput": input})
        )]
    );
}

#[test]
fn delegation_is_told_as_it_is() {
    assert_eq!(
        Claude.delegates(),
        DelegateWay::Server {
            parent: ServerParent::Tool,
            again: true
        }
    );
    assert!(
        Claude
            .support()
            .contains(&(SupportItem::Delegation, Support::Yes))
    );
}

fn call_without_a_request(drive: &mut Drive, input: Value) -> String {
    drive.line(&json!({"type":"system","subtype":"status","status":"requesting","session_id":ID}));
    let initial = drive.line(&uses("use", START, input));
    initial
        .events
        .iter()
        .find_map(|event| match event {
            Event::Item(ItemUpdate {
                key,
                body:
                    ChatItemBody::Tool {
                        server: Some(server),
                        name,
                        ..
                    },
                ..
            }) if server == SERVER && name == "start_child" => Some(key.clone()),
            _ => None,
        })
        .expect("the call has its server before any request")
}

#[test]
fn a_call_without_a_request_keeps_its_server() {
    let mut drive = Drive::opened(delegated());
    let key = call_without_a_request(&mut drive, json!({"target":"t1","instruction":"hi"}));
    let result = drive.line(&json!({"type":"user", "session_id":ID, "message":{
        "role":"user", "content":[{"type":"tool_result","tool_use_id":"use","content":"done"}]
    }}));
    assert!(
        result
            .events
            .iter()
            .any(|e| matches!(e, Event::Closed {key: closed, ..} if closed == &key))
    );
    assert!(
        !result
            .events
            .iter()
            .any(|e| matches!(e, Event::Item(item) if item.key == key))
    );
}

#[test]
fn conflicting_mcp_identity_gets_a_card_and_no_ownership() {
    for metadata in [
        json!({"name":"other", "source":"dynamic"}),
        json!({"name":SERVER, "source":"user"}),
        json!({"name":SERVER, "source":42}),
        json!({"name":SERVER, "source":null}),
        json!("invalid"),
    ] {
        let open = delegated();
        let mut drive = Drive::opened(open.clone());
        let mut input = json!({"target":"t1","instruction":"hi"});
        let key = call_without_a_request(&mut drive, input.clone());
        if metadata["source"] == "user" {
            input["instruction"] = json!("changed");
        }
        let line = asks(
            "id",
            START,
            input,
            json!({"tool_use_id":"use","mcp_server":metadata}),
        );
        let step = drive.line(&line);
        assert!(step.writes.is_empty());
        assert_eq!(card(&step).about.as_ref(), Some(&key));
        let update = step
            .events
            .iter()
            .rev()
            .find_map(|event| match event {
                Event::Item(update) if update.key == key => Some(update),
                _ => None,
            })
            .expect("tool");
        let ChatItemBody::Tool { server, name, .. } = &update.body else {
            panic!("tool")
        };
        assert_eq!(own_tool(server.as_deref(), name, &open), None);
    }
}
