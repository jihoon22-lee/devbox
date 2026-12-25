//! What the question to Claude Code sends, and what it makes of the answer.

use super::open_tests::initialized;
use crate::adapter::*;
use serde_json::{Value, json};

const MAIL: &str = "someone@example.invalid";
const OFFICE: &str = "Someone's Organization";

fn asking() -> Box<dyn Probe> {
    tool(Family::Claude).probe("9.9.9").1
}

fn give(line: &Value) -> ProbeStep {
    let mut probe = asking();
    probe.step(ProbeInput::Started);
    probe.step(ProbeInput::Line(line.to_string().as_bytes()))
}

fn response(response: Value) -> Value {
    json!({"type": "control_response", "response": response})
}

fn answered(body: &Value) -> Value {
    response(json!({"subtype": "success", "request_id": "probe", "response": body}))
}

fn signed_in(account: Value) -> Value {
    let mut body = initialized();
    body["account"] = account;
    body
}

fn failed(message: &str) -> Probed {
    Probed::Failed {
        message: message.into(),
    }
}

fn old(version: &str) -> Probed {
    Probed::Old {
        version: version.into(),
        needs: "2.1.357".into(),
    }
}

#[test]
fn one_line_is_asked_and_no_instruction() {
    let (arguments, mut probe) = tool(Family::Claude).probe("9.9.9");
    assert_eq!(
        arguments,
        [
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--safe-mode",
            "--session-id=00000000-0000-4000-8000-000000000000",
        ]
    );
    let ProbeStep::Write(lines) = probe.step(ProbeInput::Started) else {
        panic!("not a write");
    };
    assert_eq!(lines.len(), 1);
    let line: Value = serde_json::from_str(&lines[0]).expect("JSON");
    let expected = json!({"type": "control_request", "request_id": "probe",
        "request": {"subtype": "initialize", "hooks": null}});
    assert_eq!(line, expected);
    assert_eq!(tool(Family::Claude).probe_limit().as_secs(), 20);
}

#[test]
fn the_answer_says_which_of_the_four_it_is() {
    let nobody = json!({"tokenSource": "none", "apiProvider": "firstParty"});
    let mut older = signed_in(nobody.clone());
    older["claude_code_version"] = json!("2.1.356");
    let mut nameless = initialized();
    nameless["claude_code_version"] = json!(null);
    let refused = json!({"subtype": "error", "request_id": "probe", "error": "not\u{1b}[31m now"});
    let shapeless = json!({"subtype": "success", "request_id": "probe", "response": "yes"});
    let unreadable = failed("Claude Code의 답을 읽지 못했습니다.");
    let cases = [
        (answered(&older), old("2.1.356")),
        (answered(&nameless), old("")),
        (answered(&signed_in(nobody)), Probed::SignIn),
        (response(refused), failed("not now")),
        (response(shapeless), unreadable.clone()),
        (response(json!({"request_id": "probe"})), unreadable),
    ];
    for (line, expected) in cases {
        assert_eq!(give(&line), ProbeStep::Done(expected), "{line}");
    }

    // With a key or another provider there is no sign-in to ask for.
    let accounts = [
        json!({"tokenSource": "claude.ai", "apiProvider": "firstParty"}),
        json!({"tokenSource": "none", "apiKeySource": "ANTHROPIC_API_KEY",
            "apiProvider": "firstParty"}),
        json!({"tokenSource": "none", "apiProvider": "bedrock"}),
    ];
    for account in accounts {
        let step = give(&answered(&signed_in(account.clone())));
        let ProbeStep::Done(Probed::Ready {
            version,
            models,
            support,
            ..
        }) = step
        else {
            panic!("{account}: {step:?}");
        };
        assert_eq!(version.as_deref(), Some("2.1.357"));
        let models = models.expect("models");
        let values: Vec<_> = models.iter().map(|model| model.value.as_str()).collect();
        assert_eq!(values, ["opus", "sonnet"]);
        assert_eq!(support, tool(Family::Claude).support());
    }

    let ends = [
        ("error: unknown option '--safe-mode'", old("")),
        (
            "error: unknown option '--no-such'",
            failed("error: unknown option '--no-such'"),
        ),
        (
            "Error: Settings file not found: /x",
            failed("Error: Settings file not found: /x"),
        ),
        ("", failed("")),
    ];
    for (stderr, expected) in ends {
        let step = asking().step(ProbeInput::Ended { stderr });
        assert_eq!(step, ProbeStep::Done(expected), "{stderr}");
    }
}

#[test]
fn lines_of_others_are_passed_over() {
    let waits = ProbeStep::Write(Vec::new());
    let body = initialized();
    let others = [
        response(json!({"subtype": "success", "request_id": "g1-r1", "response": body})),
        response(json!({"subtype": "success", "response": body})),
        json!({"type": "system", "subtype": "init", "request_id": "probe"}),
        json!({"type": "control_request", "request_id": "probe",
            "request": {"subtype": "initialize"}}),
    ];
    let mut probe = asking();
    probe.step(ProbeInput::Started);
    for line in others {
        let step = probe.step(ProbeInput::Line(line.to_string().as_bytes()));
        assert_eq!(step, waits, "{line}");
    }
    let whole = answered(&body).to_string();
    let array = format!("[{whole}]");
    for line in [
        "",
        "warning: something",
        &whole[..whole.len() - 1],
        &array,
        "\u{0}",
    ] {
        assert_eq!(
            probe.step(ProbeInput::Line(line.as_bytes())),
            waits,
            "{line}"
        );
    }
    let step = probe.step(ProbeInput::Line(whole.as_bytes()));
    assert!(matches!(step, ProbeStep::Done(Probed::Ready { .. })));
}

#[test]
fn nothing_of_the_account_is_told() {
    let who = |source: &str| {
        json!({"email": MAIL, "organization": OFFICE, "subscriptionType": "max",
            "tokenSource": source, "apiProvider": "firstParty"})
    };
    let mut unreadable = answered(&signed_in(who("claude.ai")));
    unreadable["response"]["subtype"] = json!("other");
    let lines = [
        (answered(&signed_in(who("claude.ai"))), "Done(Ready"),
        (answered(&signed_in(who("none"))), "Done(SignIn"),
        (unreadable, "Done(Failed"),
    ];
    for (line, start) in lines {
        let told = format!("{:?}", give(&line));
        assert!(told.starts_with(start), "{told}");
        assert!(!told.contains(MAIL) && !told.contains(OFFICE), "{told}");
    }
}

#[test]
fn what_a_conversation_drops_is_named() {
    const MODE: &str = "--permission-mode auto";
    const PROMPTS: &str = "--permission-prompt-tool";
    let long = "x".repeat(100);
    let cut = "x".repeat(40);
    // The words, and what is said of them.
    type Case<'a> = (&'a [&'a str], &'a [(&'a str, bool)]);
    let cases: [Case<'_>; 19] = [
        (&[], &[]),
        (&["--model", "opus", "--dangerously-skip-permissions"], &[]),
        (&["--permission-mode", "plan"], &[]),
        (&["--permission-mode=acceptEdits", "auto"], &[]),
        (&["fix it"], &[("fix it", false)]),
        (&["a\u{202e}b"], &[("a\\u{202e}b", false)]),
        (&[&long, "--verbose"], &[(&cut, false)]),
        // Not to be told from the value of the option.
        (&["--model", "opus", "hi"], &[]),
        (
            &["--permission-prompt-tool", "mcp__x__y"],
            &[(PROMPTS, true)],
        ),
        (
            &[
                "--permission-prompt-tool=a",
                "--permission-mode",
                "auto",
                "--permission-prompt-tool=b",
            ],
            &[(PROMPTS, true), (MODE, true)],
        ),
        (
            &["hi", "--permission-mode=auto"],
            &[("hi", false), (MODE, true)],
        ),
        // The last one is the one the tool takes.
        (
            &["--permission-mode=auto", "--permission-mode", "plan"],
            &[],
        ),
        // Nothing here is about rights besides what is dropped.
        (
            &[
                "--model=opus",
                "--effort",
                "high",
                "--permission-mode=plan",
                "--permission-mode=auto",
            ],
            &[(MODE, true)],
        ),
        // Other rights of the command stay, so not all of them are said to be gone.
        (
            &[
                "--permission-prompt-tool",
                "mcp__p__ask",
                "--dangerously-skip-permissions",
            ],
            &[(PROMPTS, false)],
        ),
        (
            &[
                "--allowedTools",
                "Bash(python3 *)",
                "--permission-prompt-tool=a",
            ],
            &[(PROMPTS, false)],
        ),
        (
            &["--permission-prompt-tool=a", "--permission-mode", "plan"],
            &[(PROMPTS, false)],
        ),
        (
            &["--settings=/s.json", "--permission-mode", "auto"],
            &[(MODE, false)],
        ),
        (
            &[
                "--permission-mode=auto",
                "--permission-prompt-tool=a",
                "--add-dir",
                "/",
            ],
            &[(PROMPTS, false), (MODE, false)],
        ),
        // One that is not known may be about rights.
        (&["--permission-mode=auto", "--no-such"], &[(MODE, false)]),
    ];
    for (words, expected) in cases {
        let words: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
        let found = tool(Family::Claude).ignored(&words);
        let found: Vec<_> = found
            .iter()
            .map(|one| (one.name.as_str(), one.rights))
            .collect();
        assert_eq!(found, expected, "{words:?}");
    }
}
