use super::{
    Pi,
    open_tests::{Drive, FRESH, open, state},
    turn_tests::fed,
};
use crate::{
    adapter::{Event, Family, Open, Support, SupportItem, Tool},
    delegate::{Delegate, DelegateWay, own_tool},
    model::{ChatItemBody, ItemStatus},
};
use serde_json::json;

const SERVER: &str = "devbox_delegate_1a2b3c4d";

fn enabled() -> Open {
    Open {
        delegate: Some(Delegate {
            server: SERVER.into(),
            program: "/bin/a \"b\"/devbox".into(),
            arguments: vec!["agent-tools".into(), "/private/test.ask".into()],
            file: Some("/private/test.js".into()),
        }),
        ..open()
    }
}

#[test]
fn the_file_says_only_what_it_must() {
    let open = enabled();
    let delegate = open.delegate.as_ref().expect("delegate");
    assert_eq!(
        Pi.delegate_file(delegate).as_deref(),
        Some(
            r#"export default function (pi) { pi.registerMcpServer("devbox_delegate_1a2b3c4d", {command: "/bin/a \"b\"/devbox", args: ["agent-tools","/private/test.ask"], exposure: "direct", timeout: 120}); }"#
        )
    );
    let mut expected = Pi.arguments(&super::open_tests::open());
    expected.extend(["-e".into(), "/private/test.js".into()]);
    assert_eq!(Pi.arguments(&open), expected);
}

#[test]
fn an_extension_error_does_not_fail_the_opening() {
    let mut d = Drive::new(enabled());
    let error = |event: &str| json!({"type":"extension_error","extensionPath":"/private/test.js","event":event,"error":"no loaded extension connects MCP servers"});
    assert!(
        !fed(&mut d, error("other"))
            .events
            .contains(&Event::Delegates(false))
    );
    assert!(
        fed(&mut d, error("register_mcp_server"))
            .events
            .contains(&Event::Delegates(false))
    );
    let opened = d.told(state(FRESH, "/sessions/s.jsonl", 0));
    assert!(
        opened
            .events
            .iter()
            .any(|event| matches!(event, Event::Opened { .. }))
    );
    let mut plain = Drive::new(open());
    assert!(
        !fed(&mut plain, error("register_mcp_server"))
            .events
            .contains(&Event::Delegates(false))
    );
}

#[test]
fn only_our_server_marks_a_call_even_after_an_abort_or_server_exit() {
    let open = enabled();
    let mut d = Drive::new(open.clone());
    d.told(state(FRESH, "/sessions/s.jsonl", 0));
    fed(&mut d, json!({"type":"agent_start"}));
    for (number, server, name, text, failed) in [
        (1, SERVER, "list_targets", "answer", false),
        (2, SERVER, "start_child", "MCP request aborted", true),
        (3, SERVER, "start_child", "MCP connection closed", true),
        (4, SERVER, "start_child", "answer", false),
        (5, "devbox_delegate_12345678", "start_child", "other", false),
        (6, SERVER, "start_child_more", "other", false),
    ] {
        let id = format!("call_{number}_0");
        let tool = format!("mcp__{server}__{name}");
        let start = fed(
            &mut d,
            json!({"type":"tool_execution_start","toolName":tool,"toolCallId":id,"args":{}}),
        );
        let end = fed(
            &mut d,
            json!({"type":"tool_execution_end","toolName":tool,"toolCallId":id,"result":{"content":[{"type":"text","text":text}]},"isError":failed}),
        );
        for (step, running) in [(start, true), (end, false)] {
            let item = step
                .events
                .iter()
                .find_map(|e| {
                    if let Event::Item(i) = e {
                        Some(i)
                    } else {
                        None
                    }
                })
                .expect("tool item");
            let ChatItemBody::Tool {
                server,
                name,
                status,
                ..
            } = &item.body
            else {
                panic!("tool")
            };
            assert_eq!(
                own_tool(server.as_deref(), name, &open).is_some(),
                number <= 4
            );
            assert_eq!(
                *status,
                if running {
                    ItemStatus::Running
                } else if failed {
                    ItemStatus::Failed
                } else {
                    ItemStatus::Done
                }
            );
        }
    }
}

#[test]
fn delegation_is_told_as_it_is() {
    use crate::rights::{Reach, Rights::All, reach};
    assert_eq!(
        Pi.delegates(),
        DelegateWay::Server {
            parent: crate::delegate::ServerParent::Tool,
            again: true
        }
    );
    assert!(
        Pi.support()
            .contains(&(SupportItem::Delegation, Support::Yes))
    );
    assert_eq!(
        reach(Family::Pi, "unasked"),
        Some(Reach {
            parent: All,
            child: All
        })
    );
}
