//! Reduced ACP lines from opencode-ask-2, opencode-die-1 and opencode-cancel-1.

use super::open_tests::{Talk, answered};
use super::turn_tests::{answer, instruct, open_with, say, update};
use super::{Part, replay::written};
use crate::adapter::opencode::OpenCode;
use crate::adapter::registered::Registered;
use crate::adapter::*;
use crate::delegate::{Delegate, DelegateWay, TOOLS};
use crate::model::{ChatItemBody, ItemStatus};
use serde_json::{Value, json};

const SERVER: &str = "devbox_delegate_1a2b3c4d";

fn opening() -> Open {
    Open {
        generation: 1,
        folder: "/w".into(),
        delegate: Some(Delegate {
            server: SERVER.into(),
            program: "/bin/devbox".into(),
            arguments: vec!["agent-tools".into(), "sock".into()],
        }),
        ..Open::default()
    }
}

fn servers() -> Value {
    json!([{"name": SERVER, "command": "/bin/devbox", "args": ["agent-tools", "sock"], "env": []}])
}

fn openings(part: &'static dyn Part) {
    let talk = answered(part, opening());
    assert_eq!(
        talk.request()["params"],
        json!({"cwd":"/w","mcpServers":servers()})
    );
    let mut open = opening();
    open.conversation = Some(Conversation {
        id: "n1".into(),
        used: true,
    });
    let mut talk = answered(part, open);
    if talk.asked() == "session/list" {
        talk.reply(json!({"sessions":[{"sessionId":"n1","cwd":"/w"}]}));
    }
    assert_eq!(talk.asked(), "session/resume");
    assert_eq!(
        talk.request()["params"],
        json!({"cwd":"/w","sessionId":"n1","mcpServers":servers()})
    );
}

fn question(talk: &mut Talk, call: Value, once: &str) -> Step {
    talk.line(
        &json!({"method":"session/request_permission","id":"1","params":{
        "sessionId":"n1","toolCall":call,"options":[
            {"kind":"allow_once","optionId":once,"name":"Allow"},
            {"kind":"reject_once","optionId":"reject","name":"Reject"}]}}),
    )
}

fn card(part: &'static dyn Part, call: Value, option: &str) {
    let mut talk = open_with(part, opening());
    let step = question(&mut talk, call, option);
    assert!(step.writes.is_empty());
    assert!(
        step.events
            .iter()
            .any(|e| matches!(e,Event::Item(i) if matches!(i.body,ChatItemBody::Request(_))))
    );
}

fn replay_call(
    part: &'static dyn Part,
    call: Value,
    option: &str,
    name: &str,
    expected: ItemStatus,
) {
    let mut talk = open_with(part, opening());
    talk.feed(instruct("i1", say("hi")));
    update(&mut talk, call.clone());
    let step = question(&mut talk, call, option);
    assert_eq!(
        written(&step),
        [
            json!({"jsonrpc":"2.0","id":"1","result":{"outcome":{"outcome":"selected","optionId":option}}})
        ]
    );
    assert!(
        !step
            .events
            .iter()
            .any(|e| matches!(e,Event::Item(i) if matches!(i.body,ChatItemBody::Request(_))))
    );
    update(
        &mut talk,
        json!({"sessionUpdate":"tool_call_update","toolCallId":"c","status":"in_progress"}),
    );
    let stopped = expected == ItemStatus::Stopped;
    if stopped {
        let step = talk.feed(Input::Do(Command::Interrupt {
            turn: "g1-t1".into(),
        }));
        assert_eq!(written(&step)[0]["method"], "session/cancel");
    }
    let events = update(
        &mut talk,
        json!({"sessionUpdate":"tool_call_update","toolCallId":"c",
        "status":if expected==ItemStatus::Done {"completed"} else {"failed"}}),
    );
    assert!(events.iter().any(|e| matches!(e,Event::Item(i) if matches!(&i.body,
        ChatItemBody::Tool{name:n,server:Some(s),status,..} if n==name && s==SERVER && *status==expected))),"{events:?}");
    talk.reply(json!({"stopReason":if stopped {"cancelled"} else {"end_turn"}}));
    talk.check_complete();
}

mod opencode {
    use super::*;

    fn call(server: &str, tool: &str) -> Value {
        let name = format!("{server}_{tool}");
        json!({"sessionUpdate":"tool_call","toolCallId":"c","name":name,"title":name,"kind":"other","status":"pending","rawInput":{}})
    }

    #[test]
    fn new_and_resumed_conversations_get_only_their_server() {
        openings(&OpenCode);
    }

    #[test]
    fn a_quiet_reopening_keeps_the_tools() {
        let mut talk = open_with(&OpenCode, opening());
        update(&mut talk, answer("a", "text"));
        talk.feed(Input::Do(Command::Interrupt {
            turn: "g1-t1".into(),
        }));
        assert_eq!(talk.asked(), "session/close");
        talk.reply(json!({}));
        assert_eq!(talk.asked(), "session/resume");
        assert_eq!(talk.request()["params"]["mcpServers"], servers());
    }

    #[test]
    fn only_the_exact_name_is_answered() {
        for tool in TOOLS {
            replay_call(
                &OpenCode,
                call(SERVER, tool.name),
                "once",
                tool.name,
                ItemStatus::Done,
            );
        }
        for field in ["name", "title"] {
            let mut other = call(SERVER, "list_targets");
            other[field] = json!("execute");
            card(&OpenCode, other, "once");
        }
        card(&OpenCode, call(SERVER, "start_child_x"), "once");
        card(&OpenCode, call(SERVER, "start_child"), "always");
    }

    #[test]
    fn the_name_of_an_earlier_generation_is_asked() {
        card(
            &OpenCode,
            call("devbox_delegate_1a2b3c40", "list_targets"),
            "once",
        );
    }

    #[test]
    fn server_death_and_cancellation_end_the_call() {
        for status in [ItemStatus::Failed, ItemStatus::Stopped] {
            replay_call(
                &OpenCode,
                call(SERVER, "start_child"),
                "once",
                "start_child",
                status,
            );
        }
    }

    #[test]
    fn delegation_is_told_as_it_is() {
        assert_eq!(
            OpenCode.delegates(),
            DelegateWay::Server {
                parent: crate::delegate::ServerParent::ToolsChild,
                again: true,
            }
        );
        assert!(
            OpenCode
                .support()
                .contains(&(SupportItem::Delegation, Support::Yes))
        );
    }

    #[test]
    fn a_registered_tool_gets_no_server_or_automatic_answers() {
        let talk = answered(&Registered, opening());
        assert_eq!(talk.request()["params"]["mcpServers"], json!([]));
        card(&Registered, call(SERVER, "list_targets"), "once");
    }
}
