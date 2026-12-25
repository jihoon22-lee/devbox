//! What the question to Codex sends, and what it makes of the replies.

use crate::adapter::*;
use crate::model::ChatModel;
use serde_json::{Value, json};

const MAIL: &str = "someone@example.invalid";
const REQUIRED: [&str; 8] = [
    "thread/start",
    "thread/resume",
    "turn/start",
    "turn/interrupt",
    "config/read",
    "item/commandExecution/requestApproval",
    "item/fileChange/requestApproval",
    "item/permissions/requestApproval",
];
const QUESTIONS: [&str; 2] = [
    "item/tool/requestUserInput",
    "mcpServer/elicitation/request",
];
const OPTIONAL: [&str; 8] = [
    "turn/steer",
    "thread/compact/start",
    "thread/backgroundTerminals/list",
    "thread/backgroundTerminals/terminate",
    "skills/list",
    "thread/items/list",
    "thread/turns/list",
    "model/list",
];

fn probe() -> Box<dyn Probe> {
    tool(Family::Codex).probe("9.9.9").1
}

fn written(step: ProbeStep) -> Vec<Value> {
    let ProbeStep::Write(lines) = step else {
        panic!("not a write: {step:?}");
    };
    lines
        .iter()
        .map(|line| serde_json::from_str(line).expect("JSON"))
        .collect()
}

fn give(probe: &mut Box<dyn Probe>, line: Value) -> ProbeStep {
    probe.step(ProbeInput::Line(line.to_string().as_bytes()))
}

fn initialized(version: &str) -> Value {
    json!({"id": 1, "result": {"userAgent": format!("devbox/{version} (linux)")}})
}

fn account(signed_in: bool) -> Value {
    let account = json!({"type": "chatgpt", "email": MAIL, "planType": "pro"});
    let account = if signed_in { account } else { Value::Null };
    json!({"id": 2, "result": {"account": account, "requiresOpenaiAuth": true}})
}

fn models() -> Value {
    let effort = json!([{"reasoningEffort": "low", "description": "low"}]);
    let model = |name: &str, hidden: bool| {
        json!({"model": name, "displayName": name, "hidden": hidden,
            "supportedReasoningEfforts": effort, "defaultReasoningEffort": "low",
            "isDefault": false})
    };
    json!({"id": 3, "result": {"data": [model("shown", false), model("kept-back", true)]}})
}

/// Up to the step after both replies.
fn answered(version: &str) -> (Box<dyn Probe>, ProbeStep) {
    let mut probe = probe();
    probe.step(ProbeInput::Started);
    give(&mut probe, initialized(version));
    give(&mut probe, account(true));
    let step = give(&mut probe, models());
    (probe, step)
}

fn done(step: ProbeStep) -> Probed {
    let ProbeStep::Done(probed) = step else {
        panic!("not done: {step:?}");
    };
    probed
}

fn support_of(probed: Probed) -> Vec<(SupportItem, Support)> {
    let Probed::Ready { support, .. } = probed else {
        panic!("not ready: {probed:?}");
    };
    support
}

/// The two files of `generate-json-schema`, without the methods in `missing`.
fn schema(missing: &[&str]) -> Vec<Vec<u8>> {
    let file = |methods: Vec<&str>| {
        let one_of: Vec<Value> = methods
            .into_iter()
            .filter(|method| !missing.contains(method))
            .map(|method| json!({"properties": {"method": {"enum": [method]}}}))
            .collect();
        json!({ "oneOf": one_of }).to_string().into_bytes()
    };
    let requests = REQUIRED
        .iter()
        .chain(&OPTIONAL)
        .filter(|method| !method.starts_with("item/"))
        .copied();
    let server = REQUIRED
        .iter()
        .filter(|method| method.starts_with("item/"))
        .chain(&QUESTIONS)
        .copied();
    vec![file(requests.collect()), file(server.collect())]
}

fn without(missing: &[&str]) -> Probed {
    let (mut probe, _) = answered("0.181.0");
    done(probe.step(ProbeInput::Files(Some(schema(missing)))))
}

#[test]
fn asks_three_things_and_starts_no_conversation() {
    let (arguments, mut probe) = tool(Family::Codex).probe("9.9.9");
    assert_eq!(arguments, ["app-server"]);
    let first = written(probe.step(ProbeInput::Started));
    assert_eq!(first.len(), 1);
    assert_eq!(first[0]["method"], "initialize");
    assert_eq!(first[0]["params"]["clientInfo"]["version"], "9.9.9");
    let next = written(give(&mut probe, initialized("0.180.0")));
    assert_eq!(
        next,
        [
            json!({"method": "initialized"}),
            json!({"id": 2, "method": "account/read", "params": {"refreshToken": false}}),
            json!({"id": 3, "method": "model/list", "params": {}}),
        ]
    );
}

#[test]
fn ready_has_the_shown_models_and_no_mail_address() {
    // 0.180.0 was checked, so it is not asked for its messages.
    let (_, step) = answered("0.180.0");
    let probed = done(step);
    assert!(!format!("{probed:?}").contains(MAIL));
    assert_eq!(
        probed,
        Probed::Ready {
            name: None,
            version: Some("0.180.0".into()),
            models: Some(vec![ChatModel {
                value: "shown".into(),
                label: "shown".into(),
                efforts: vec!["low".into()],
                default_effort: Some("low".into()),
                is_default: false,
            }]),
            support: tool(Family::Codex).support().to_vec(),
        }
    );
}

#[test]
fn replies_count_in_either_order_and_other_lines_do_not() {
    let mut probe = probe();
    probe.step(ProbeInput::Started);
    give(&mut probe, initialized("0.180.0"));
    for line in [
        "not json",
        r#"{"method":"configWarning","params":{}}"#,
        r#"{"id":2,"method":"item/tool/call","params":{}}"#,
        r#"{"id":9,"result":{}}"#,
    ] {
        let step = probe.step(ProbeInput::Line(line.as_bytes()));
        assert_eq!(written(step), Vec::<Value>::new(), "{line}");
    }
    assert_eq!(written(give(&mut probe, models())), Vec::<Value>::new());
    let probed = done(give(&mut probe, account(true)));
    assert!(matches!(probed, Probed::Ready { .. }), "{probed:?}");
}

#[test]
fn signed_out_old_and_broken_are_told_apart() {
    let mut signed_out = probe();
    signed_out.step(ProbeInput::Started);
    give(&mut signed_out, initialized("0.180.0"));
    assert_eq!(done(give(&mut signed_out, account(false))), Probed::SignIn);

    let mut old = probe();
    old.step(ProbeInput::Started);
    assert_eq!(
        done(give(&mut old, initialized("0.179.9"))),
        Probed::Old {
            version: "0.179.9".into(),
            needs: "0.180.0".into()
        }
    );

    for id in [1, 2] {
        let mut broken = probe();
        broken.step(ProbeInput::Started);
        if id == 2 {
            give(&mut broken, initialized("0.180.0"));
        }
        let step = give(
            &mut broken,
            json!({"id": id, "error": {"code": -1, "message": "bad config"}}),
        );
        let message = "bad config".into();
        assert_eq!(done(step), Probed::Failed { message });
    }
}

#[test]
fn a_tool_that_ended_failed_with_what_it_said() {
    let mut probe = probe();
    probe.step(ProbeInput::Started);
    let step = probe.step(ProbeInput::Ended {
        stderr: "Error: no longer supported",
    });
    let message = "Error: no longer supported".into();
    assert_eq!(done(step), Probed::Failed { message });
}

#[test]
fn a_model_list_that_fails_leaves_the_models_unknown() {
    let mut probe = probe();
    probe.step(ProbeInput::Started);
    give(&mut probe, initialized("0.180.0"));
    give(&mut probe, account(true));
    let step = give(&mut probe, json!({"id": 3, "error": {"message": "no"}}));
    let Probed::Ready { models, .. } = done(step) else {
        panic!("not ready");
    };
    assert_eq!(models, None);
}

#[test]
fn a_version_above_the_checked_one_is_asked_for_its_messages() {
    for version in ["0.180.1", "0.181.0", "1.0.0", "0.181"] {
        let (_, step) = answered(version);
        assert_eq!(
            step,
            ProbeStep::Files {
                arguments: [
                    "app-server",
                    "generate-json-schema",
                    "--experimental",
                    "--out"
                ]
                .map(String::from)
                .to_vec(),
                names: ["ClientRequest.json", "ServerRequest.json"]
                    .map(String::from)
                    .to_vec(),
            },
            "{version}"
        );
    }
    assert_eq!(support_of(without(&[])), tool(Family::Codex).support());
}

#[test]
fn a_missing_method_that_is_needed_fails_by_name() {
    for method in REQUIRED {
        let message = format!("이 버전의 Codex에는 {method}가 없습니다.");
        assert_eq!(without(&[method]), Probed::Failed { message }, "{method}");
    }
}

#[test]
fn a_missing_method_that_is_not_needed_turns_its_item_off() {
    use SupportItem::*;
    let table: [(&[&str], Option<SupportItem>); 10] = [
        (&["turn/steer"], Some(Steer)),
        (&["thread/compact/start"], Some(Compact)),
        (&["thread/backgroundTerminals/list"], Some(Work)),
        (&["thread/backgroundTerminals/terminate"], Some(Work)),
        (&["skills/list"], Some(Commands)),
        (&["thread/items/list"], Some(History)),
        (&["thread/turns/list"], Some(History)),
        (&QUESTIONS, Some(Question)),
        (&QUESTIONS[..1], None),
        (&QUESTIONS[1..], None),
    ];
    for (missing, off) in table {
        let mut expected = tool(Family::Codex).support().to_vec();
        for (item, support) in &mut expected {
            if Some(*item) == off {
                *support = Support::No;
            }
        }
        assert_eq!(support_of(without(missing)), expected, "{missing:?}");
    }
}

#[test]
fn files_that_cannot_be_had_leave_what_was_yes_unknown() {
    let garbage = vec![b"{}".to_vec(), b"not json".to_vec()];
    let half = vec![schema(&[]).remove(0), br#"{"oneOf":[]}"#.to_vec()];
    for files in [None, Some(Vec::new()), Some(garbage), Some(half)] {
        let (mut probe, _) = answered("0.181.0");
        let support = support_of(done(probe.step(ProbeInput::Files(files))));
        assert_eq!(support.len(), 11);
        assert!(
            support
                .iter()
                .all(|(_, support)| *support == Support::Unknown)
        );
    }
}

#[test]
fn options_a_conversation_does_not_use_are_named_once() {
    let ignored = |line: &str| {
        let words: Vec<String> = line.split(' ').map(String::from).collect();
        tool(Family::Codex)
            .ignored(&words)
            .into_iter()
            .map(|option| (option.name, option.rights))
            .collect::<Vec<_>>()
    };
    let named = |name: &str, rights: bool| vec![(name.to_owned(), rights)];
    assert_eq!(
        ignored("-c x=y --enable a --approve-for-me --no-alt-screen"),
        []
    );
    assert_eq!(
        ignored("-cx=y --config=a=b --disable=a --no-daemon app"),
        []
    );
    assert_eq!(ignored("--sandbox=read-only"), named("--sandbox", true));
    assert_eq!(ignored("-sread-only"), named("-s", true));
    assert_eq!(ignored("-aon-request"), named("-a", true));
    let bypass = "--dangerously-bypass-approvals-and-sandbox";
    assert_eq!(ignored(bypass), named(bypass, true));
    assert_eq!(ignored("-m gpt-5.5"), named("-m", false));
    assert_eq!(ignored("--new-thing"), named("--new-thing", false));
    assert_eq!(ignored("-m a -mb -m=c"), named("-m", false));
    assert_eq!(ignored("-한글"), named("-한", false));
}
