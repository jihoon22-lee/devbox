//! What Claude Code is asked before a conversation. The answer to one `initialize` holds the
//! version, the sign-in and the models, so nothing is sent to a model and no record is made.

use super::open::{judge, models};
use super::{CLAUDE_MIN_VERSION, Claude, message, wire};
use crate::adapter::{IgnoredOption, OpenFailure, Probe, ProbeInput, ProbeStep, Probed, Tool as _};
use crate::model::text::{mend_surrogates, visible};
use serde_json::json;

const REQUEST: &str = "probe";
const UNREADABLE: &str = "Claude Code의 답을 읽지 못했습니다.";
/// Said by a version from before that option.
const NO_SAFE_MODE: &str = "unknown option '--safe-mode'";
/// Of an instruction in the command, in characters.
const MAX_INSTRUCTION: usize = 40;
const PROMPTS: &str = "--permission-prompt-tool";
const MODE: &str = "--permission-mode";
/// What [`ignored`] says of a command that names this mode last. An opening narrows it.
pub(super) const AUTO: &str = "--permission-mode auto";
/// Options that say nothing about rights. Any other may, also one that is not known.
const NOT_RIGHTS: [&str; 5] = [
    "--append-system-prompt",
    "--effort",
    "--fallback-model",
    "--model",
    "--verbose",
];

/// In safe mode no hook, server or skill of the user runs. What still can is the `apiKeyHelper` of
/// the user's own settings. The daemon omits the profile options until the real opening.
/// The id makes a command that opens an earlier conversation fail instead of doing so; no record
/// is made under it.
pub(super) fn arguments() -> Vec<String> {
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
    .map(String::from)
    .into()
}

/// What the words of the profile's command say and a conversation does not do.
pub(super) fn ignored(words: &[String]) -> Vec<IgnoredOption> {
    let option = |name: &str, rights| IgnoredOption {
        name: name.to_owned(),
        rights,
    };
    let mut found = Vec::new();
    // An instruction. Behind an option it cannot be told from the option's value.
    let first = words.first().filter(|word| !word.is_empty());
    if let Some(first) = first.filter(|word| !word.starts_with('-')) {
        let shown: String = visible(first).chars().take(MAX_INSTRUCTION).collect();
        found.push(option(&shown, false));
    }
    let name = |word: &String| word.split('=').next().unwrap_or_default().to_owned();
    // The tool takes the last one.
    let mode = words.iter().rposition(|word| name(word) == MODE);
    let value = mode.and_then(|at| match words[at].split_once('=') {
        Some((_, value)) => Some(value),
        None => words.get(at + 1).map(String::as_str),
    });
    let auto = value == Some("auto");
    // Everything else about rights holds in a conversation too.
    let mut options = words.iter().filter(|word| word.starts_with('-')).map(name);
    let rights = options
        .all(|name| NOT_RIGHTS.contains(&name.as_str()) || name == PROMPTS || auto && name == MODE);
    if words.iter().any(|word| name(word) == PROMPTS) {
        found.push(option(PROMPTS, rights));
    }
    if auto {
        found.push(option(AUTO, rights));
    }
    found
}

/// One answer says everything, so nothing is kept between the lines.
pub(super) struct Probing;

impl Probe for Probing {
    fn step(&mut self, input: ProbeInput<'_>) -> ProbeStep {
        let probed = match input {
            ProbeInput::Started => {
                let initialize = json!({"subtype": "initialize", "hooks": null});
                return ProbeStep::Write(vec![wire::request(REQUEST, &initialize)]);
            }
            ProbeInput::Line(line) => answer(line),
            ProbeInput::Ended { stderr } if stderr.contains(NO_SAFE_MODE) => {
                Some(old(String::new()))
            }
            ProbeInput::Ended { stderr } => Some(failed(stderr)),
            ProbeInput::Files(_) | ProbeInput::Ran { .. } => None,
        };
        probed.map_or(ProbeStep::Write(Vec::new()), ProbeStep::Done)
    }
}

/// What a line says when it is the answer to our question.
fn answer(line: &[u8]) -> Option<Probed> {
    let line = mend_surrogates(line);
    let line = wire::parse(&line)?;
    if line.kind.as_deref() != Some("control_response") {
        return None;
    }
    let answer = line.read::<wire::ControlResponse>()?.response?;
    if answer.request_id.as_deref() != Some(REQUEST) {
        return None;
    }
    let body = answer.response.as_ref();
    let body: Option<wire::Initialized> =
        body.and_then(|body| serde_json::from_str(body.get()).ok());
    Some(match (answer.subtype.as_deref(), body) {
        (Some("success"), Some(said)) => match judge(&said) {
            Ok(()) => Probed::Ready {
                name: None,
                version: said.claude_code_version.as_deref().map(message),
                models: Some(models(&said)),
                support: Claude.support().to_vec(),
            },
            Err(OpenFailure::SignIn) => Probed::SignIn,
            Err(OpenFailure::TooOld { version }) => old(message(&version)),
            Err(_) => failed(UNREADABLE),
        },
        (Some("error"), _) => failed(&answer.error.unwrap_or_default()),
        _ => failed(UNREADABLE),
    })
}

/// Without a version when the tool did not say it.
fn old(version: String) -> Probed {
    Probed::Old {
        version,
        needs: CLAUDE_MIN_VERSION.into(),
    }
}

fn failed(text: &str) -> Probed {
    Probed::Failed {
        message: message(text),
    }
}
