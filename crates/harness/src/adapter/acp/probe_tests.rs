//! What the probe asks of the two tools, and what it makes of made-up answers.

use super::open_tests::initialized;
use super::replay::{ANTIGRAVITY, OPENCODE};
use crate::adapter::*;
use crate::model::ChatModel;
use serde_json::{Value, json};

const BOTH: [Family; 2] = [Family::OpenCode, Family::Antigravity];

fn given(probe: &mut dyn Probe, line: &Value) -> ProbeStep {
    probe.step(ProbeInput::Line(line.to_string().as_bytes()))
}

/// What follows the reply to `initialize`, and the probe.
fn told(family: Family, reply: &Value) -> (Box<dyn Probe>, ProbeStep) {
    let (_, mut probe) = tool(family).probe("9.9.9");
    probe.step(ProbeInput::Started);
    let step = given(probe.as_mut(), &json!({"id": 1, "result": reply}));
    (probe, step)
}

/// A probe that waits for the run that lists the models, and that run.
fn listing(family: Family) -> (Box<dyn Probe>, ProbeStep) {
    let (probe, step) = told(family, &initialized(json!("9.0.0")));
    assert!(matches!(step, ProbeStep::Run { .. }), "{step:?}");
    (probe, step)
}

/// The end of the run that lists the models.
fn end(probe: &mut dyn Probe, code: Option<i32>, out: &str, err: &str) -> ProbeStep {
    probe.step(ProbeInput::Ran {
        code,
        out: out.into(),
        err: err.into(),
    })
}

/// What comes of that run.
fn ran(family: Family, code: Option<i32>, out: &str, err: &str) -> Probed {
    done(end(listing(family).0.as_mut(), code, out, err))
}

fn done(step: ProbeStep) -> Probed {
    match step {
        ProbeStep::Done(probed) => probed,
        step => panic!("not done: {step:?}"),
    }
}

fn failed(message: &str) -> Probed {
    Probed::Failed {
        message: message.into(),
    }
}

fn model(value: &str, label: &str, efforts: &[&str]) -> ChatModel {
    ChatModel {
        value: value.into(),
        label: label.into(),
        efforts: efforts.iter().map(ToString::to_string).collect(),
        ..ChatModel::default()
    }
}

#[test]
fn the_handshake_is_that_of_a_conversation_and_opens_none() {
    let rows: [(Family, &[&str], &[&str], u64); 2] = [
        (Family::OpenCode, &["acp"], &["models", "--standalone"], 30),
        (
            Family::Antigravity,
            &["acp", "--process-per-session"],
            &["models"],
            10,
        ),
    ];
    for (family, arguments, listing, limit) in rows {
        let (given_to, mut probe) = tool(family).probe("9.9.9");
        assert_eq!(given_to, arguments);
        assert_eq!(tool(family).probe_limit().as_secs(), limit);
        let ProbeStep::Write(lines) = probe.step(ProbeInput::Started) else {
            panic!("not a write");
        };
        let open = Open {
            folder: "/w".into(),
            client: "9.9.9".into(),
            ..Open::default()
        };
        let step = tool(family).open(open).step(Input::Started);
        let written = step.writes[0].bytes.strip_suffix(b"\n");
        assert_eq!(lines.len(), 1);
        assert_eq!(Some(lines[0].as_bytes()), written);
        assert!(lines[0].contains(r#""method":"initialize""#));

        let (mut probe, step) = told(family, &initialized(json!("9.0.0")));
        let arguments = listing.iter().map(ToString::to_string).collect();
        assert_eq!(step, ProbeStep::Run { arguments });
        // A second reply starts no second run.
        let again = json!({"id": 1, "result": initialized(json!("9.0.0"))});
        let waits = ProbeStep::Write(Vec::new());
        assert_eq!(given(probe.as_mut(), &again), waits);
    }
}

#[test]
fn the_reply_says_whether_it_can_be_opened() {
    for (family, needs) in [(Family::OpenCode, "2.6.3"), (Family::Antigravity, "1.6.3")] {
        let old = Probed::Old {
            version: "1.0.0".into(),
            needs: needs.into(),
        };
        assert_eq!(done(told(family, &initialized(json!("1.0.0"))).1), old);
        let mut other = initialized(json!("9.0.0"));
        other["protocolVersion"] = json!(2);
        let protocol = failed("Devbox가 아는 ACP 판이 아닙니다.");
        assert_eq!(done(told(family, &other).1), protocol);

        let (_, mut probe) = tool(family).probe("9.9.9");
        probe.step(ProbeInput::Started);
        let waits = ProbeStep::Write(Vec::new());
        for line in [
            &json!({"method": "x"}),
            &json!({"id": 2, "result": {}}),
            &json!("text"),
        ] {
            assert_eq!(given(probe.as_mut(), line), waits, "{line}");
        }
        // Half a character does not cost the whole text.
        let refused = br#"{"id":1,"error":{"code":-32603,"message":"no \ud83d\u001b[8m"}}"#;
        let refused = probe.step(ProbeInput::Line(refused));
        assert_eq!(done(refused), failed("no \u{fffd}"));

        let (_, mut probe) = tool(family).probe("9.9.9");
        probe.step(ProbeInput::Started);
        let ended = probe.step(ProbeInput::Ended {
            stderr: "unknown option --auto\n",
        });
        assert_eq!(done(ended), failed("unknown option --auto"));
    }
}

#[test]
fn what_the_tool_did_not_say_does_not_work() {
    let lacking = |family: Family, reply: &Value| -> Vec<SupportItem> {
        let (mut probe, _) = told(family, reply);
        let ran = ProbeInput::Ran {
            code: Some(0),
            out: Vec::new(),
            err: Vec::new(),
        };
        let Probed::Ready { support, .. } = done(probe.step(ran)) else {
            panic!("not ready");
        };
        let known = tool(family).support();
        assert_eq!(support.len(), known.len());
        let changed = support
            .iter()
            .zip(known)
            .filter(|(now, known)| now != known);
        changed
            .map(|(now, _)| {
                assert_eq!(now.1, Support::No);
                now.0
            })
            .collect()
    };
    let bare = json!({"protocolVersion": 1, "agentInfo": {"version": "9.0.0"}});
    let mut steers = bare.clone();
    steers["_meta"] = json!({"steering": {"supported": true}});
    assert_eq!(
        lacking(Family::OpenCode, &bare),
        [SupportItem::Steer, SupportItem::Work]
    );
    assert_eq!(lacking(Family::OpenCode, &steers), [SupportItem::Work]);
    assert_eq!(lacking(Family::Antigravity, &bare), []);
    // The tools that were recorded lack nothing.
    for (family, trace) in [
        (Family::OpenCode, OPENCODE.lines("01-start")),
        (Family::Antigravity, ANTIGRAVITY.lines("03-first-turn")),
    ] {
        let mut replies = trace.iter().map(|line| &line["msg"]["result"]);
        let reply = replies.find(|reply| reply["protocolVersion"] == 1);
        assert_eq!(lacking(family, reply.expect("a reply")), [], "{family:?}");
    }
}

/// What a registered tool that says this of itself can do.
fn registered(reply: &Value) -> Probed {
    done(told(Family::Registered, reply).1)
}

#[test]
fn a_registered_tool_is_asked_for_nothing_but_the_handshake() {
    let family = Family::Registered;
    let (arguments, mut probe) = tool(family).probe("9.9.9");
    assert_eq!(arguments, [""; 0]);
    assert_eq!(tool(family).probe_limit().as_secs(), 10);
    let ProbeStep::Write(lines) = probe.step(ProbeInput::Started) else {
        panic!("not a write");
    };
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains(r#""method":"initialize""#));

    let agent = json!({"name": "goose", "title": "Goose ACP", "version": "1.2.0"});
    let rows = [
        (json!({}), Support::No),
        (json!({"loadSession": false}), Support::No),
        (json!({"loadSession": true}), Support::Yes),
        (json!({"sessionCapabilities": {"resume": {}}}), Support::Yes),
        (
            json!({"sessionCapabilities": {"resume": null}}),
            Support::No,
        ),
    ];
    for (abilities, resume) in rows {
        let reply = json!({
            "protocolVersion": 1, "agentInfo": agent, "agentCapabilities": abilities,
        });
        let Probed::Ready {
            name,
            version,
            models,
            support,
        } = registered(&reply)
        else {
            panic!("not ready: {abilities}");
        };
        assert_eq!(name.as_deref(), Some("Goose ACP"));
        assert_eq!((version.as_deref(), models), (Some("1.2.0"), None));
        assert!(
            support.contains(&(SupportItem::Resume, resume)),
            "{abilities}"
        );
        // Nothing else is known to work before it was seen.
        let mut others = support
            .iter()
            .filter(|(item, _)| *item != SupportItem::Resume);
        assert!(others.all(|(_, support)| *support != Support::Yes));
    }

    let name = |agent: Value| match registered(&json!({"protocolVersion": 1, "agentInfo": agent})) {
        Probed::Ready { name, .. } => name,
        probed => panic!("not ready: {probed:?}"),
    };
    assert_eq!(name(json!({"name": "goose"})).as_deref(), Some("goose"));
    assert_eq!(
        name(json!({"name": "goose", "title": " "})).as_deref(),
        Some("goose")
    );
    assert_eq!(name(Value::Null), None);
    let other = registered(&json!({"protocolVersion": 2, "agentInfo": agent}));
    assert_eq!(other, failed("Devbox가 아는 ACP 판이 아닙니다."));
}

#[test]
fn the_models_come_from_a_run_of_their_own() {
    let models = |family, out: &str| match ran(family, Some(0), out, "Fetching...") {
        Probed::Ready {
            version, models, ..
        } => {
            assert_eq!(version.as_deref(), Some("9.0.0"));
            models
        }
        probed => panic!("not ready: {probed:?}"),
    };
    let list = "mock/m1\r\nmock/deep/m2\n\nnot a model\nplain\nmock/\u{1b}[8mx\n";
    assert_eq!(
        models(Family::OpenCode, list),
        Some(vec![
            model("mock/m1", "mock/m1", &[]),
            model("mock/deep/m2", "mock/deep/m2", &[]),
        ])
    );
    let list = "gemini-4-neon-high\tGemini Neon (High)\n\
                gemini-4-neon-xhigh\tGemini Neon (XHigh)\n\
                gemini-4-neon-low\tGemini Neon (Low)\n\
                gemini-4-neon-low\tGemini Neon (Low)\n\
                orchestrator-neon\tOrchestrator (Neon)\n\
                orchestrator\tOrchestrator (Carbon)\n\
                gemini-lone\tGemini Lone (Carbon)\n\
                Fetching available models...\n\
                gemini-pro-high\tGemini\u{1b}[8m Pro (High)\n\
                gemini-pro-\u{1b}[8mlow\tGemini Pro (\u{1b}[8mLow)\n";
    assert_eq!(
        models(Family::Antigravity, list),
        Some(vec![
            model("gemini-4-neon", "Gemini Neon", &["low", "high", "xhigh"]),
            // Folded as the conversation itself reads the pairs of its models.
            model("orchestrator", "Orchestrator", &["neon"]),
            model("gemini-lone", "Gemini Lone (Carbon)", &[]),
            model("gemini-pro", "Gemini Pro", &["high"]),
        ])
    );
    for family in BOTH {
        assert_eq!(models(family, ""), None, "{family:?}");
    }
}

#[test]
fn a_tool_without_a_list_is_ready_all_the_same() {
    let sign_in = "Error: Please sign in to view available models.";
    for family in BOTH {
        // One that did not end in time leaves no time for another.
        for (code, err) in [(None, sign_in), (Some(0), sign_in)] {
            let probed = ran(family, code, "", err);
            let ready = matches!(probed, Probed::Ready { models: None, .. });
            assert!(ready, "{family:?} {code:?} {probed:?}");
        }
    }
    let probed = ran(Family::Antigravity, Some(1), "", sign_in);
    assert_eq!(probed, Probed::SignIn);
}

#[test]
fn a_list_that_failed_is_asked_for_once_more() {
    // OpenCode lists models that work without signing in.
    let sign_in = "Error: Please sign in to view available models.";
    let rows = [
        (Family::OpenCode, sign_in, "mock/m1"),
        (Family::OpenCode, "database is locked", "mock/m1"),
        (Family::Antigravity, "no network", "gemini-lone\tGemini"),
    ];
    for (family, err, list) in rows {
        for (code, out) in [(0, list), (1, "")] {
            let (mut probe, first) = listing(family);
            let again = end(probe.as_mut(), Some(1), "", err);
            assert_eq!(again, first, "{family:?}");
            let probed = done(end(probe.as_mut(), Some(code), out, err));
            let Probed::Ready { models, .. } = probed else {
                panic!("not ready: {probed:?}");
            };
            assert_eq!(models.is_some(), code == 0, "{family:?} {err}");
        }
    }
    let (mut probe, _) = listing(Family::Antigravity);
    end(probe.as_mut(), Some(1), "", "no network");
    let probed = done(end(probe.as_mut(), Some(1), "", sign_in));
    assert_eq!(probed, Probed::SignIn);
}

#[test]
fn review_registered_initialize_can_require_sign_in() {
    let (_, mut probe) = tool(Family::Registered).probe("9.9.9");
    probe.step(ProbeInput::Started);
    let error = json!({"id":1,"error":{"code":-32000,"message":"Authentication required"}});
    assert_eq!(done(given(probe.as_mut(), &error)), Probed::SignIn);
}
