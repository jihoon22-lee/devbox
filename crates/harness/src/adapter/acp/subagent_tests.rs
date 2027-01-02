//! ACP v1 child sessions share a connection, never the parent's request or tool-call namespace.

use super::open_tests::Talk;
use super::plain::Plain;
use super::replay::written;
use super::turn_tests::{asked, opened, update};
use crate::adapter::opencode::OpenCode;
use crate::adapter::{Command, Event, Input, Step};
use crate::model::{ChatAnswer, ChatChoice, ChatItemBody, ChatRequest, ItemStatus};
use serde_json::{Value, json};

fn send(talk: &mut Talk, owner: &str, update: Value) -> Step {
    talk.line(&json!({"method":"session/update","params":{"sessionId":owner,"update":update}}))
}

fn announce(talk: &mut Talk, owner: &str, id: &str, mut patch: Value) -> Step {
    patch["sessionUpdate"] = json!("subagent_update");
    patch["sessionId"] = json!(id);
    send(talk, owner, patch)
}

fn active() -> Value {
    json!({"title":"Reviewer","description":"Tests","capabilities":{"cancel":{}},"state":{"state":"running"}})
}

fn jobs(step: &Step) -> Value {
    step.events
        .iter()
        .rev()
        .find_map(|event| match event {
            Event::Work(Some(work)) => Some(json!(work)),
            _ => None,
        })
        .expect("child work list")
}

fn stop(talk: &mut Talk, id: &str) -> Step {
    talk.feed(Input::Do(Command::EndWork { work: id.into() }))
}

fn permission(talk: &mut Talk, session: &str, id: u64) -> Step {
    talk.line(&json!({"id":id,"method":"session/request_permission","params":{
        "sessionId":session, "toolCall":{"toolCallId":"same","rawInput":{"command":"echo hello"}},
        "options":[{"optionId":"yes","kind":"allow_once"},{"optionId":"no","kind":"reject_once"}]
    }}))
}

fn form(talk: &mut Talk, session: &str, id: u64) -> Step {
    talk.line(&json!({"id":id,"method":"elicitation/create","params":{
        "mode":"form","sessionId":session,"toolCallId":"same","message":"OK?",
        "requestedSchema":{"type":"object","properties":{},"required":[]}
    }}))
}

fn card(step: &Step) -> ChatRequest {
    step.events
        .iter()
        .find_map(|event| match event {
            Event::Item(item) => match &item.body {
                ChatItemBody::Request(card) => Some(card.as_ref().clone()),
                _ => None,
            },
            _ => None,
        })
        .expect("request from the right session")
}

fn choose(talk: &mut Talk, card: ChatRequest, choice: ChatChoice) -> Step {
    talk.feed(Input::Do(Command::Answer {
        request: card.id,
        answer: ChatAnswer::Choice { choice },
    }))
}

#[test]
fn capability_and_patches_belong_to_the_announcing_parent() {
    let mut talk = opened(&Plain);
    assert_eq!(
        talk.written[0]["params"]["clientCapabilities"]["subagents"],
        json!({})
    );
    let first = jobs(&announce(&mut talk, "n1", "a", active()));
    assert_eq!(first[0]["canCancel"], true);
    assert_eq!(first[0]["subagent"], true);
    assert!(
        first[0]["command"]
            .as_str()
            .expect("label")
            .contains("Reviewer")
    );
    let next = jobs(&announce(
        &mut talk,
        "a",
        "b",
        json!({"title":"Nested","description":"Search"}),
    ));
    assert_eq!(next[1]["canCancel"], false);
    assert!(stop(&mut talk, "b").writes.is_empty());
    for (parent, child) in [
        ("n1", "b"),
        ("a", "n1"),
        ("b", "a"),
        ("b", "b"),
        ("foreign", "x"),
    ] {
        assert!(
            announce(&mut talk, parent, child, active())
                .events
                .is_empty()
        );
    }
    assert!(stop(&mut talk, "b").writes.is_empty());
    let patched = jobs(&announce(&mut talk, "n1", "a", json!({"title":null})));
    assert!(
        patched[0]["command"]
            .as_str()
            .expect("label")
            .contains("Tests")
    );
    assert_eq!(patched[0]["canCancel"], true);
    let revoked = jobs(&announce(&mut talk, "n1", "a", json!({"capabilities":{}})));
    assert_eq!(revoked[0]["canCancel"], false);
    assert!(stop(&mut talk, "a").writes.is_empty());
}

#[test]
fn cancel_replies_only_to_the_target_and_waits_for_the_real_stop() {
    let mut talk = asked(&Plain);
    announce(&mut talk, "n1", "a", active());
    announce(&mut talk, "a", "b", active());
    let parent = card(&permission(&mut talk, "n1", 1));
    let child = card(&permission(&mut talk, "a", 2));
    let question = card(&form(&mut talk, "a", 3));
    let grandchild = card(&permission(&mut talk, "b", 4));
    assert_eq!(json!(child)["requester"], "Reviewer");
    assert_eq!(json!(question)["requester"], "Reviewer");
    let step = stop(&mut talk, "a");
    let out = written(&step);
    assert_eq!(out.len(), 3);
    assert!(
        out.contains(
            &json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"a"}})
        )
    );
    assert!(
        out.contains(&json!({"jsonrpc":"2.0","id":2,"result":{"outcome":{"outcome":"cancelled"}}}))
    );
    assert!(out.contains(&json!({"jsonrpc":"2.0","id":3,"result":{"action":"cancel"}})));
    assert!(
        choose(&mut talk, child, ChatChoice::AllowOnce)
            .writes
            .is_empty()
    );
    assert!(
        choose(&mut talk, question, ChatChoice::Accept)
            .writes
            .is_empty()
    );
    assert_eq!(
        written(&choose(&mut talk, parent, ChatChoice::AllowOnce))[0]["id"],
        1
    );
    assert_eq!(
        written(&choose(&mut talk, grandchild, ChatChoice::AllowOnce))[0]["id"],
        4
    );
    let still = jobs(&announce(
        &mut talk,
        "n1",
        "a",
        json!({"state":{"state":"unknown"},"title":"Checking"}),
    ));
    assert_eq!(still.as_array().expect("list").len(), 2);
    let idle = jobs(&announce(
        &mut talk,
        "n1",
        "a",
        json!({"state":{"state":"idle","stopReason":"cancelled"}}),
    ));
    assert_eq!(idle.as_array().expect("list").len(), 1);
    assert_eq!(idle[0]["id"], "b");
    assert!(stop(&mut talk, "a").writes.is_empty());
    let again = jobs(&announce(
        &mut talk,
        "n1",
        "a",
        json!({"state":{"state":"running"}}),
    ));
    assert_eq!(again.as_array().expect("list").len(), 2);
}

#[test]
fn identical_call_ids_and_late_requests_remain_session_scoped() {
    let mut talk = asked(&OpenCode);
    announce(&mut talk, "n1", "a", active());
    let tool = json!({"sessionUpdate":"tool_call","toolCallId":"same","rawInput":{"command":"ls"}});
    update(&mut talk, tool.clone());
    send(&mut talk, "a", tool);
    let parent = card(&permission(&mut talk, "n1", 1));
    let child = card(&permission(&mut talk, "a", 2));
    assert_ne!(parent.about, child.about);
    assert!(child.about.is_some());
    assert_eq!(
        written(&choose(&mut talk, child, ChatChoice::Refuse))[0]["id"],
        2
    );
    let failed = json!({"sessionUpdate":"tool_call_update","toolCallId":"same","status":"failed"});
    let status = |events: &[Event], expected| {
        events.iter().any(|e| {
            matches!(e,Event::Item(i)
        if matches!(i.body,ChatItemBody::Command{status,..} if status == expected))
        })
    };
    assert!(status(
        &update(&mut talk, failed.clone()),
        ItemStatus::Failed
    ));
    assert!(status(
        &send(&mut talk, "a", failed).events,
        ItemStatus::Refused
    ));
    talk.reply(json!({"stopReason":"end_turn"}));
    let late = card(&form(&mut talk, "a", 3));
    assert_eq!(json!(late)["requester"], "Reviewer");
    assert_eq!(
        written(&choose(&mut talk, late, ChatChoice::Accept))[0]["id"],
        3
    );
    assert!(written(&permission(&mut talk, "foreign", 4))[0]["error"].is_object());
}

#[test]
fn invalid_or_conflicting_session_ids_never_acquire_controls() {
    let mut talk = opened(&OpenCode);
    for id in ["", " ", "n1", &"a".repeat(257)] {
        assert!(announce(&mut talk, "n1", id, active()).events.is_empty());
        assert!(stop(&mut talk, id).writes.is_empty());
    }
    let native = |id| {
        json!({"method":"opencode/session/child_update","params":{
        "rootSessionId":"n1","childSessionId":id,"type":"status","status":"running","title":"Native"}})
    };
    talk.line(&native("x"));
    assert!(announce(&mut talk, "n1", "x", active()).events.is_empty());
    assert!(written(&permission(&mut talk, "x", 9))[0]["error"].is_object());
    announce(&mut talk, "n1", "a", active());
    assert!(talk.line(&native("a")).events.is_empty());
    let request = talk.line(&json!({"id":10,"method":"session/request_permission","params":{
        "sessionId":"a","toolCall":{"toolCallId":"op","_meta":{"opencode/child-session":{"id":"x"}}},
        "options":[{"optionId":"yes","kind":"allow_once"}]
    }}));
    assert!(written(&request)[0]["error"].is_object());
    for cap in [json!({"cancel":true}), json!({"cancel":null}), Value::Null] {
        announce(&mut talk, "n1", "a", json!({"capabilities":cap}));
        assert!(stop(&mut talk, "a").writes.is_empty());
    }
    assert_eq!(written(&stop(&mut talk, "x"))[0]["method"], "session/close");
}

fn reconnecting(resume: bool, used: bool) -> Talk {
    use crate::adapter::registered::Registered;
    use crate::adapter::{Conversation, Open};
    let open = Open {
        generation: 1,
        folder: "/w".into(),
        conversation: Some(Conversation {
            id: "n1".into(),
            used,
        }),
        ..Open::default()
    };
    let mut talk = Talk::start(&Registered, open);
    let caps = if resume {
        json!({"sessionCapabilities":{"resume":{}}})
    } else {
        json!({"loadSession":true})
    };
    talk.reply(json!({"protocolVersion":1,"agentCapabilities":caps}));
    assert_eq!(
        talk.asked(),
        if resume {
            "session/resume"
        } else {
            "session/load"
        }
    );
    talk
}

#[test]
fn only_a_live_announcement_can_allow_cancellation_on_reconnect() {
    for resume in [true, false] {
        let mut talk = reconnecting(resume, true);
        assert!(announce(&mut talk, "n1", "a", active()).events.is_empty());
        assert!(stop(&mut talk, "a").writes.is_empty());
        let work = jobs(&talk.reply(json!({})));
        assert_eq!(work[0]["canCancel"], resume);
        if !resume {
            assert!(stop(&mut talk, "a").writes.is_empty());
            announce(&mut talk, "n1", "a", active());
        }
        assert_eq!(
            written(&stop(&mut talk, "a"))[0]["method"],
            "session/cancel"
        );
        assert!(stop(&mut talk, "a").writes.is_empty());
    }
}

#[test]
fn root_close_never_writes_a_close_or_resume_for_a_standard_child() {
    let mut talk = opened(&OpenCode);
    announce(&mut talk, "n1", "a", active());
    update(&mut talk, super::turn_tests::answer("m", "result"));
    talk.feed(Input::Do(Command::Interrupt {
        turn: "g1-t1".into(),
    }));
    assert_eq!(talk.asked(), "session/close");
    talk.reply(json!({}));
    assert_eq!(talk.asked(), "session/resume");
    talk.reply(json!({}));
    assert!(stop(&mut talk, "a").writes.is_empty());
    assert!(
        talk.written
            .iter()
            .all(|line| line["params"]["sessionId"] != "a")
    );
    assert!(written(&form(&mut talk, "a", 12))[0]["error"].is_object());
}

#[test]
fn directed_message_chunks_keep_their_own_transcript_and_never_prompt() {
    let mut talk = opened(&Plain);
    announce(&mut talk, "n1", "a", active());
    let body = json!({"sessionUpdate":"session_message","messageId":"shared",
        "senderSessionId":"n1","recipientSessionId":"a","content":[{"type":"text","text":"look"}]});
    let show = |step: Step| {
        assert!(step.writes.is_empty());
        let [Event::Item(item)] = &step.events[..] else {
            panic!("one message")
        };
        assert_eq!(item.turn, None);
        let ChatItemBody::Notice { text, .. } = &item.body else {
            panic!("separate from user and assistant")
        };
        (item.key.clone(), text.clone())
    };
    let (first, text) = show(send(&mut talk, "a", body.clone()));
    assert!(text.contains("Reviewer"));
    let (second, _) = show(send(&mut talk, "n1", body));
    assert_ne!(first, second);
    let chunk = json!({"sessionUpdate":"session_message_chunk","messageId":"shared","content":{"type":"text","text":" here"}});
    let (key, text) = show(send(&mut talk, "a", chunk.clone()));
    assert_eq!(key, first);
    assert!(text.ends_with("look here"));
    assert!(send(&mut talk, "other", chunk).events.is_empty());
    assert!(stop(&mut talk, "other").writes.is_empty());
}

#[test]
fn new_child_requests_are_live_even_while_the_parent_is_loading_or_resuming() {
    for resume in [true, false] {
        let mut talk = reconnecting(resume, true);
        assert!(written(&permission(&mut talk, "child", 8))[0]["error"].is_object());
        announce(&mut talk, "n1", "a", active());
        announce(&mut talk, "a", "child", active());
        let ask = permission(&mut talk, "child", 9);
        assert!(ask.writes.is_empty());
        assert_eq!(card(&ask).requester.as_deref(), Some("Reviewer"));
        let question = form(&mut talk, "child", 10);
        assert!(question.writes.is_empty());
        assert_eq!(card(&question).requester.as_deref(), Some("Reviewer"));
        assert!(stop(&mut talk, "child").writes.is_empty());
        let denied = choose(&mut talk, card(&ask), ChatChoice::Refuse);
        assert_eq!(written(&denied)[0]["id"], 9);
        let allowed = choose(&mut talk, card(&question), ChatChoice::Accept);
        let reply = written(&allowed);
        assert_eq!(reply[0]["id"], 10);
        assert_eq!(reply[0]["result"]["action"], "accept");
        let live = card(&form(&mut talk, "child", 11));
        let withdrawn = talk.line(&json!({"method":"$/cancel_request","params":{"requestId":11}}));
        assert_eq!(written(&withdrawn)[0]["result"]["action"], "cancel");
        assert!(
            choose(&mut talk, live, ChatChoice::Accept)
                .writes
                .is_empty()
        );
        let pending = card(&form(&mut talk, "child", 12));
        assert_eq!(jobs(&talk.reply(json!({})))[1]["canCancel"], resume);
        assert_eq!(
            written(&choose(&mut talk, pending, ChatChoice::Accept))[0]["id"],
            12
        );
    }
}

#[test]
fn failed_parent_open_discards_pending_child_approvals_even_if_the_root_is_replaced() {
    for resume in [true, false] {
        for used in [true, false] {
            let mut talk = reconnecting(resume, used);
            announce(&mut talk, "n1", "a", active());
            let pending = card(&permission(&mut talk, "a", 27));
            let failure = talk.error(-32602, "gone");
            assert!(failure.events.contains(&Event::RequestClosed {
                request: pending.id.clone()
            }));
            assert!(written(&failure).contains(
                &json!({"jsonrpc":"2.0","id":27,"result":{"outcome":{"outcome":"cancelled"}}})
            ));
            if !used {
                assert_eq!(talk.asked(), "session/new");
                talk.reply(json!({"sessionId":"replacement"}));
            }
            assert!(
                choose(&mut talk, pending, ChatChoice::AllowOnce)
                    .writes
                    .is_empty()
            );
            assert!(stop(&mut talk, "a").writes.is_empty());
        }
    }
}

#[test]
fn a_child_error_is_reported_once_per_failed_run_and_does_not_fail_the_parent() {
    let mut talk = asked(&Plain);
    let failed = json!({"state":{"state":"idle","stopReason":"error","error":{"code":-32001,"message":"No access"}}});
    for _ in 0..2 {
        announce(&mut talk, "n1", "a", active());
        let step = announce(&mut talk, "n1", "a", failed.clone());
        assert_eq!(jobs(&step), json!([]));
        let notes: Vec<_> = step
            .events
            .iter()
            .filter_map(|event| match event {
                Event::Item(item) if item.turn.is_none() => match &item.body {
                    ChatItemBody::Notice { text, .. } => Some(text),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        assert_eq!(notes.len(), 1);
        assert!(
            notes[0].contains("Reviewer")
                && notes[0].contains("실패")
                && notes[0].contains("No access")
        );
        assert!(
            !step
                .events
                .iter()
                .any(|event| matches!(event, Event::TurnEnded { .. }))
        );
        assert!(
            announce(&mut talk, "n1", "a", failed.clone())
                .events
                .is_empty()
        );
    }
}

#[test]
fn idle_leaves_make_room_without_orphaning_parents_or_live_requests() {
    let mut talk = opened(&Plain);
    let idle = json!({"state":{"state":"idle","stopReason":"end_turn"}});
    for n in 0..200 {
        let id = format!("child-{n}");
        announce(&mut talk, "n1", &id, active());
        announce(&mut talk, "n1", &id, idle.clone());
    }
    let waiting = card(&form(&mut talk, "child-0", 44));
    announce(&mut talk, "child-1", "new", active());
    let pending = card(&permission(&mut talk, "new", 45));
    assert_eq!(pending.requester.as_deref(), Some("Reviewer"));
    // The announcing parent and the oldest idle child with a live request were not recycled.
    assert!(
        announce(&mut talk, "child-1", "new", json!({"title":"Renamed"}))
            .events
            .iter()
            .any(|event| matches!(event, Event::Work(Some(_))))
    );
    assert_eq!(
        written(&choose(&mut talk, waiting, ChatChoice::Accept))[0]["id"],
        44
    );
    assert_eq!(
        written(&choose(&mut talk, pending, ChatChoice::AllowOnce))[0]["id"],
        45
    );
    assert!(written(&permission(&mut talk, "child-2", 46))[0]["error"].is_object());
}

#[test]
fn a_quiet_resume_accepts_a_fresh_request_before_it_reenables_cancel() {
    let mut talk = opened(&OpenCode);
    announce(&mut talk, "n1", "a", active());
    update(&mut talk, super::turn_tests::answer("m", "result"));
    talk.feed(Input::Do(Command::Interrupt {
        turn: "g1-t1".into(),
    }));
    assert_eq!(talk.asked(), "session/close");
    talk.reply(json!({}));
    assert_eq!(talk.asked(), "session/resume");
    assert!(written(&form(&mut talk, "a", 1))[0]["error"].is_object());
    announce(&mut talk, "n1", "a", active());
    let question = card(&form(&mut talk, "a", 2));
    assert!(stop(&mut talk, "a").writes.is_empty());
    assert_eq!(
        written(&choose(&mut talk, question, ChatChoice::Accept))[0]["id"],
        2
    );
    assert_eq!(jobs(&talk.reply(json!({})))[0]["canCancel"], true);
    assert_eq!(
        written(&stop(&mut talk, "a"))[0]["method"],
        "session/cancel"
    );
}

#[test]
fn a_cancel_that_did_not_reach_the_tool_can_be_retried() {
    let mut talk = opened(&Plain);
    announce(&mut talk, "n1", "a", active());
    let sending = talk.give(Input::Do(Command::EndWork { work: "a".into() }));
    assert_eq!(jobs(&sending)[0]["canCancel"], false);
    let failed = talk.give(Input::NotWritten(sending.writes[0].id));
    assert_eq!(jobs(&failed)[0]["canCancel"], true);
    assert_eq!(
        written(&stop(&mut talk, "a"))[0]["method"],
        "session/cancel"
    );
}

#[test]
fn a_childs_relative_paths_follow_the_live_parent_directory_until_overridden() {
    use crate::model::ChatAsk;
    let mut talk = opened(&OpenCode);
    announce(&mut talk, "n1", "a", json!({"cwd":"/one"}));
    announce(&mut talk, "a", "b", active());
    let folder = |talk: &mut Talk, session: &str, id: u64| {
        let step = talk.line(&json!({"id":id,"method":"session/request_permission","params":{
            "sessionId":session,"toolCall":{"toolCallId":"same","name":"shell","rawInput":{"command":"ls","workdir":"part"}},
            "options":[{"optionId":"once","kind":"allow_once"}]
        }}));
        let ChatAsk::Permission { folder, .. } = card(&step).ask else {
            panic!("permission")
        };
        folder.expect("command directory")
    };
    assert_eq!(folder(&mut talk, "b", 1), "/one/part");
    announce(&mut talk, "n1", "a", json!({"cwd":"/two"}));
    assert_eq!(folder(&mut talk, "b", 2), "/two/part");
    announce(&mut talk, "a", "b", json!({"cwd":"/own"}));
    assert_eq!(folder(&mut talk, "b", 3), "/own/part");
    announce(&mut talk, "a", "b", json!({"cwd":null}));
    assert_eq!(folder(&mut talk, "b", 4), "/two/part");
    announce(&mut talk, "n1", "a", json!({"cwd":null}));
    assert_eq!(folder(&mut talk, "b", 5), "/w/part");
    assert_eq!(folder(&mut talk, "n1", 6), "/w/part");
}
