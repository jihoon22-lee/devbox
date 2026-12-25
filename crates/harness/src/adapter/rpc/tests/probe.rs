//! What the probe asks of the two tools, and what it makes of their recorded answers.

use crate::adapter::rpc::replay::trace;
use crate::adapter::*;
use crate::model::ChatModel;
use serde_json::{Value, json};
use std::path::Path;

/// What the tool was recorded to say in this line, as the answer to the question `id`.
fn said(family: Family, name: &str, line: usize, id: &str) -> Value {
    let mut msg = trace(family, name)[line - 1]["msg"].clone();
    if !id.is_empty() {
        msg["id"] = json!(id);
    }
    msg
}

/// The recorded state of a tool that has a model, and the recorded list of its two models.
fn answers(family: Family) -> [Value; 2] {
    let (state, models) = match family {
        Family::Pi => (3, 5),
        _ => (75, 7),
    };
    [
        said(family, "model", state, "state"),
        said(family, "model", models, "models"),
    ]
}

fn given(probe: &mut dyn Probe, line: &Value) -> ProbeStep {
    probe.step(ProbeInput::Line(line.to_string().as_bytes()))
}

/// A probe whose two questions were written.
fn asking(family: Family) -> Box<dyn Probe> {
    let (_, mut probe) = tool(family).probe("9.9.9");
    let mut step = probe.step(ProbeInput::Started);
    if family == Family::Omp {
        assert_eq!(step, ProbeStep::Write(Vec::new()), "omp speaks first");
        step = given(probe.as_mut(), &said(family, "model", 2, ""));
    }
    let asked = [
        json!({"id": "state", "type": "get_state"}).to_string(),
        json!({"id": "models", "type": "get_available_models"}).to_string(),
    ];
    assert_eq!(step, ProbeStep::Write(asked.into()));
    probe
}

/// What comes of these answers and of the run that tells the version.
fn probed(family: Family, answers: &[Value; 2], code: Option<i32>, out: &str) -> Probed {
    let mut probe = asking(family);
    let waits = ProbeStep::Write(Vec::new());
    assert_eq!(given(probe.as_mut(), &answers[1]), waits);
    let version = ProbeStep::Run {
        arguments: vec!["--version".into()],
    };
    assert_eq!(given(probe.as_mut(), &answers[0]), version);
    assert_eq!(given(probe.as_mut(), &answers[0]), waits, "no second run");
    done(probe.step(ProbeInput::Ran {
        code,
        out: out.into(),
        err: Vec::new(),
    }))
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

/// The two recorded models. The state names the default one.
fn models(family: Family) -> Vec<ChatModel> {
    let (efforts, standing): (&[&str], _) = match family {
        Family::Pi => (&["off", "minimal", "low", "medium", "high"], "mock/mock-a"),
        _ => (
            &["off", "auto", "minimal", "low", "medium", "high", "xhigh"],
            "mock/mock-b",
        ),
    };
    ["mock-a", "mock-b"]
        .map(|name| ChatModel {
            value: format!("mock/{name}"),
            label: name.into(),
            is_default: format!("mock/{name}") == standing,
            efforts: efforts.iter().map(ToString::to_string).collect(),
            default_effort: None,
        })
        .into()
}

#[test]
fn the_state_the_models_and_the_version_are_asked() {
    for (family, arguments, limit, out, version) in [
        (
            Family::Pi,
            &["--mode", "rpc", "--no-approve", "--no-session"][..],
            10,
            "1.10.0\n",
            "1.10.0",
        ),
        (
            Family::Omp,
            &[
                "--mode",
                "rpc-ui",
                "--cwd=.",
                "--no-lsp",
                "--no-session",
                "--only-mcp=devbox-none",
            ],
            30,
            "omp/19.8.0\n",
            "19.8.0",
        ),
    ] {
        assert_eq!(tool(family).probe("9.9.9").0, arguments);
        assert_eq!(tool(family).probe_limit().as_secs(), limit);
        let ready = |version: Option<&str>| Probed::Ready {
            name: None,
            version: version.map(Into::into),
            models: Some(models(family)),
            support: tool(family).support().to_vec(),
        };
        let answers = answers(family);
        assert_eq!(probed(family, &answers, Some(0), out), ready(Some(version)));
        // A wrapper may say something first, and the tool works without a version too.
        let wrapped = format!("starting…\n{out}");
        assert_eq!(
            probed(family, &answers, Some(0), &wrapped),
            ready(Some(version))
        );
        assert_eq!(probed(family, &answers, Some(0), "none\n"), ready(None));
        // Behind another option omp writes the number alone, and with `--mode json` elsewhere.
        let mut probe = asking(family);
        answers
            .iter()
            .for_each(|answer| drop(given(probe.as_mut(), answer)));
        let ran = ProbeInput::Ran {
            code: Some(0),
            out: Vec::new(),
            err: format!("{version}\n").into(),
        };
        assert_eq!(done(probe.step(ran)), ready(Some(version)));
        assert_eq!(probed(family, &answers, Some(1), out), ready(None));
        assert_eq!(probed(family, &answers, None, ""), ready(None));
    }
}

#[test]
fn a_long_list_of_models_is_cut_before_it_is_offered() {
    for family in [Family::Pi, Family::Omp] {
        let mut answers = answers(family);
        let mut listed: Vec<Value> = (0..600)
            .map(|n| json!({"provider": "p", "id": format!("m{n}"), "name": "a\u{7}b"}))
            .collect();
        listed.insert(0, json!({"provider": "p", "id": "m\u{7}"}));
        answers[1]["data"]["models"] = listed.into();
        let Probed::Ready { models, .. } = probed(family, &answers, Some(0), "") else {
            panic!("not ready");
        };
        let models = models.expect("models");
        assert_eq!((models.len(), &models[0].value[..]), (500, "p/m0"));
        assert_eq!(models[0].label, "ab · p");
    }
}

#[test]
fn an_old_version_is_said_before_all_else() {
    for (family, out, needs) in [
        (Family::Pi, "1.9.9\n", "1.10.0"),
        (Family::Omp, "omp/19.7.12\n", "19.8.0"),
    ] {
        let version = out.trim().rsplit('/').next().unwrap_or_default().to_owned();
        let old = Probed::Old {
            version,
            needs: needs.into(),
        };
        let refused = json!({"id": "state", "type": "response", "error": "Unknown command"});
        let [state, models] = answers(family);
        for state in [state, refused] {
            assert_eq!(
                probed(family, &[state, models.clone()], Some(0), out),
                old.clone()
            );
        }
    }
}

#[test]
fn an_omp_from_before_an_option_of_ours_is_old() {
    let (_, mut probe) = tool(Family::Omp).probe("9.9.9");
    probe.step(ProbeInput::Started);
    let stderr = "Error: unknown flag: --only-mcp\nRun `omp --help` for available flags.\n";
    let old = Probed::Old {
        version: String::new(),
        needs: "19.8.0".into(),
    };
    assert_eq!(done(probe.step(ProbeInput::Ended { stderr })), old);
}

#[test]
fn the_daemon_an_asked_omp_starts_has_a_place_of_its_own() {
    let folder = Path::new("/data/agent-probe");
    let variables = |family| tool(family).probe("9.9.9").1.variables(folder);
    let expected = [
        ("OMP_DAEMON_DIR", "/data/agent-probe/omp-daemon".into()),
        // One at an address would be shared all the same.
        ("OMP_DAEMON_TCP", "".into()),
    ];
    assert_eq!(variables(Family::Omp), expected);
    assert!(variables(Family::Pi).is_empty());
}

#[test]
fn a_tool_without_a_model_wants_a_sign_in() {
    let nobody = [
        said(Family::Pi, "nologin", 3, "state"),
        said(Family::Pi, "nologin", 5, "models"),
    ];
    let pi = probed(Family::Pi, &nobody, Some(0), "1.10.0\n");
    assert_eq!(pi, Probed::SignIn);
    // omp ends before it says anything.
    let end = said(Family::Omp, "nologin", 2, "");
    let (_, mut probe) = tool(Family::Omp).probe("9.9.9");
    probe.step(ProbeInput::Started);
    let stderr = end["stderr"].as_str().expect("its standard error");
    let ended = probe.step(ProbeInput::Ended { stderr });
    assert_eq!(done(ended), Probed::SignIn);
}

#[test]
fn what_keeps_the_tool_from_answering_is_said() {
    for family in [Family::Pi, Family::Omp] {
        // Half a character does not cost the whole text.
        let mut refused = answers(family);
        refused[0] = json!({"id": "state", "type": "response", "success": false, "error": "no #"});
        let mut probe = asking(family);
        given(probe.as_mut(), &refused[1]);
        let state = refused[0].to_string().replace('#', "\\ud83d");
        probe.step(ProbeInput::Line(state.as_bytes()));
        let ran = ProbeInput::Ran {
            code: Some(0),
            out: Vec::new(),
            err: Vec::new(),
        };
        assert_eq!(done(probe.step(ran)), failed("no \u{fffd}"));
        // Models it does not list keep nobody from a conversation.
        let mut unlisted = answers(family);
        unlisted[1] = json!({"id": "models", "type": "response", "success": false});
        let listed = probed(family, &unlisted, Some(0), "");
        assert!(matches!(listed, Probed::Ready { models: None, .. }));

        let mut probe = asking(family);
        for line in ["", "text", "[]", r#"{"type":"response","id":"other"}"#] {
            let step = probe.step(ProbeInput::Line(line.as_bytes()));
            assert_eq!(step, ProbeStep::Write(Vec::new()), "{line}");
        }
        let ended = probe.step(ProbeInput::Ended {
            stderr: "Unknown option: --x\n",
        });
        assert_eq!(done(ended), failed("Unknown option: --x"));
    }
}

#[test]
fn an_extension_that_asks_at_the_start_does_not_hold_the_probe() {
    // omp answers nothing before it has an answer; a widget wants none.
    let mut probe = asking(Family::Omp);
    let asks = said(Family::Omp, "ext_start", 3, "");
    let no = json!({"type": "extension_ui_response", "id": asks["id"], "cancelled": true});
    let ProbeStep::Write(lines) = given(probe.as_mut(), &asks) else {
        panic!("not a write");
    };
    let written: Vec<Value> = lines
        .iter()
        .map(|line| serde_json::from_str(line).expect("a line"))
        .collect();
    assert_eq!(written, [no]);
    let widget = said(Family::Omp, "ext_start", 8, "");
    let waits = ProbeStep::Write(Vec::new());
    assert_eq!(given(probe.as_mut(), &widget), waits);

    // Pi hears no answer and ends without a word.
    let mut probe = asking(Family::Pi);
    let asks = said(Family::Pi, "ext_start", 3, "");
    assert_eq!(asks["method"], "confirm");
    assert_eq!(given(probe.as_mut(), &asks), waits);
    let ended = done(probe.step(ProbeInput::Ended { stderr: "" }));
    let why = "확장이 시작하면서 질문을 해 Pi가 끝났습니다. 그 확장을 끄고 다시 여세요.";
    assert_eq!(ended, failed(why));
}

#[test]
fn omp_says_in_its_own_line_why_it_does_not_open() {
    let (_, mut probe) = tool(Family::Omp).probe("9.9.9");
    probe.step(ProbeInput::Started);
    let why = json!({"type": "notice", "level": "error", "message": "No such model"});
    given(probe.as_mut(), &why);
    let ended = probe.step(ProbeInput::Ended {
        stderr: "at main (cli.ts:1)",
    });
    assert_eq!(done(ended), failed("No such model"));

    let (_, mut probe) = tool(Family::Omp).probe("9.9.9");
    probe.step(ProbeInput::Started);
    let other = json!({"type": "ready", "supportedProtocolVersions": [2, 3]});
    let step = given(probe.as_mut(), &other);
    let why = "이 omp가 쓰는 대화 방식을 Devbox가 아직 모릅니다.";
    assert_eq!(done(step), failed(why));
}

#[test]
fn an_option_that_loses_against_ours_is_named_once() {
    let ignored = |family: Family, words: &[&str]| -> Vec<(String, bool)> {
        let words: Vec<String> = words.iter().map(ToString::to_string).collect();
        let found = tool(family).ignored(&words).into_iter();
        found.map(|option| (option.name, option.rights)).collect()
    };
    let words = [
        "--mode",
        "json",
        "--approve",
        "-a",
        "--mode",
        "text",
        "--model",
        "x/y",
        "--print",
        "--cwd=/x",
        "--continue",
        "--no-session",
        "--yolo",
        "--approval-mode=yolo",
    ];
    let names = |names: &[&str]| -> Vec<(String, bool)> {
        names.iter().map(|name| ((*name).into(), false)).collect()
    };
    let pi = names(&["--mode", "--approve", "-a", "--print"]);
    assert_eq!(ignored(Family::Pi, &words), pi);
    let omp = names(&["--mode", "--print", "--cwd"]);
    assert_eq!(ignored(Family::Omp, &words), omp);
}
