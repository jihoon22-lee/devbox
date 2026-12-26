use super::open_tests::{Drive, FRESH, open, state, written};
use super::{Omp, turn_tests::read::fed};
use crate::adapter::{Command, Event, Family, Input, Step, Support, SupportItem, Tool};
use crate::adapter::{Open, Stream};
use crate::delegate::Delegate;
use crate::delegate::{Asked, DelegateWay, TOOLS};
use crate::model::ChatItemBody;
use serde_json::{Value, json};

fn enabled() -> Open {
    Open {
        delegate: Some(Delegate {
            file: None,
            server: String::new(),
            program: String::new(),
            arguments: vec![],
        }),
        ..open()
    }
}

#[test]
fn every_ready_registers_the_five_tools() {
    let mut d = Drive::new(enabled());
    for _ in 0..2 {
        let step = d.line(
            Stream::Out,
            json!({"type":"ready","supportedProtocolVersions":[1]}),
        );
        let lines: Vec<_> = written(&step)
            .into_iter()
            .filter(|v: &Value| v["type"] == "set_host_tools")
            .collect();
        assert_eq!(lines.len(), 1);
        let tools = lines[0]["tools"].as_array().expect("tools");
        assert_eq!(tools.len(), 5);
        for (item, desc) in tools.iter().zip(TOOLS) {
            assert_eq!(item["name"], format!("devbox_{}", desc.name));
            assert_eq!(item["loadMode"], "essential");
            assert_eq!(item["parameters"]["required"], json!(desc.fields));
            assert_eq!(item["parameters"]["additionalProperties"], false);
        }
    }
}

pub(super) fn running(success: bool) -> Drive {
    let mut d = Drive::ready(enabled());
    let opened = d.told(state(FRESH));
    assert!(
        opened
            .events
            .iter()
            .any(|e| matches!(e, Event::Opened { .. }))
    );
    let reply = fed(
        &mut d,
        json!({"type":"response","id":"d3","command":"set_host_tools",
        "success":success,"data":{"toolNames":TOOLS.map(|t|format!("devbox_{}",t.name))}}),
    );
    assert_eq!(reply.events, [Event::Delegates(success)]);
    fed(&mut d, json!({"type":"agent_start"}));
    d
}

fn select() -> Value {
    json!({"type":"extension_ui_request","method":"select","id":"approval","toolCallId":"call_8_0",
    "title":"Allow tool: devbox_start_child","options":["Approve","Approve devbox_start_child for this session","Deny"],"approval":true})
}

fn card(step: Step) {
    assert!(step.writes.is_empty());
    assert!(
        step.events
            .iter()
            .any(|e| matches!(e, Event::Item(i) if matches!(i.body,ChatItemBody::Request(_))))
    );
}

fn ask(d: &mut Drive) -> Step {
    fed(
        d,
        json!({"type":"host_tool_call","id":"160109f1a4b30047","toolName":"devbox_start_child",
        "toolCallId":"call_8_0","arguments":{"target":"t1"}}),
    )
}

#[test]
fn a_refused_registration_owns_nothing() {
    let mut d = running(false);
    card(fed(&mut d, select()));
    let rejected = ask(&mut d);
    assert!(rejected.events.is_empty());
    assert_eq!(written(&rejected)[0]["isError"], true);
}

#[test]
fn a_look_alike_question_is_shown() {
    for patch in [
        json!({"title":"Allow tool: devbox_start_child: rm -rf"}),
        json!({"approval":null}),
        json!({"options":["Approve for this session","Deny"]}),
        json!({"title":"Allow tool: devbox_other"}),
        json!({"parentToolCallId":"outer"}),
    ] {
        let mut d = running(true);
        let mut q = select();
        for (key, v) in patch.as_object().expect("object") {
            q[key] = v.clone();
        }
        card(fed(&mut d, q));
    }
}

#[test]
fn only_the_registered_tools_are_approved_once() {
    let mut d = running(true);
    fed(
        &mut d,
        json!({"type":"tool_execution_start","toolCallId":"call_8_0","toolName":"devbox_start_child","args":{}}),
    );
    let yes = fed(&mut d, select());
    assert!(yes.events.is_empty());
    assert_eq!(
        written(&yes),
        [json!({"type":"extension_ui_response","id":"approval","value":"Approve"})]
    );
    let no = fed(
        &mut d,
        json!({"type":"host_tool_call","id":"x","toolName":"start_child","arguments":{}}),
    );
    assert!(no.events.is_empty());
    assert_eq!(written(&no)[0]["isError"], true);
}

fn tell(d: &mut Drive) -> Step {
    d.step(Input::Do(Command::Tell {
        call: "160109f1a4b30047".into(),
        error: true,
        text: "private reply".into(),
    }))
}

#[test]
fn a_result_is_written_once() {
    let mut d = running(true);
    let call = "160109f1a4b30047".to_string();
    assert_eq!(
        ask(&mut d).events,
        [Event::Asked(Asked {
            call: call.clone(),
            name: "start_child".into(),
            arguments: r#"{"target":"t1"}"#.into()
        })]
    );
    d.adapter = Omp.load(&d.adapter.save()).expect("restore waiting");
    let result = tell(&mut d);
    assert_eq!(
        written(&result),
        [json!({"type":"host_tool_result","id":call,"isError":true,
        "result":{"content":[{"type":"text","text":"private reply"}]}})]
    );
    let saved = d.adapter.save();
    assert!(!saved.state.contains("private reply"));
    d.adapter = Omp.load(&saved).expect("restore writing");
    assert!(tell(&mut d).writes.is_empty());
    assert!(
        d.step(Input::NotWritten(result.writes[0].id))
            .events
            .is_empty()
    );
    let retry = tell(&mut d);
    assert_eq!(written(&result), written(&retry));
    assert_eq!(
        d.step(Input::Wrote(retry.writes[0].id)).events,
        [Event::Told { call }]
    );
    assert!(tell(&mut d).writes.is_empty());
}

#[test]
fn a_cancel_uses_the_host_id_and_ends_the_call() {
    let mut d = running(true);
    ask(&mut d);
    let cancel = fed(
        &mut d,
        json!({"type":"host_tool_cancel","id":"160109f29ef30048","targetId":"160109f1a4b30047"}),
    );
    assert_eq!(
        cancel.events,
        [Event::AskOver {
            call: "160109f1a4b30047".into()
        }]
    );
    assert!(tell(&mut d).writes.is_empty());
}

#[test]
fn delegation_is_told_as_it_is() {
    use crate::rights::{Reach, Rights::*, reach};
    assert_eq!(Omp.delegates(), DelegateWay::OwnLine);
    assert!(
        Omp.support()
            .contains(&(SupportItem::Delegation, Support::Yes))
    );
    for (mode, parent, child) in [
        ("always-ask", Reads, Reads),
        ("write", Edits, All),
        ("yolo", All, All),
    ] {
        assert_eq!(reach(Family::Omp, mode), Some(Reach { parent, child }));
    }
}
