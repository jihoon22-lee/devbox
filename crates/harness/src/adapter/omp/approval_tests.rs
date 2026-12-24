//! Approvals and dialogs, against the recorded runs. Cards of made-up calls are in `cards`.

mod cards;

use super::turn_tests::read::{recorded, told};
use crate::adapter::rpc::replay::{Play, Replay, default_open, replay};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};
use std::collections::HashMap;

const WORK: &str = "/fixture/1/a/b/work";

pub(super) const KEEP_COMMAND: &str = "계속 허용하면 이 대화에서 모든 명령을 묻지 않고 실행합니다.";
pub(super) const KEEP_FILES: &str = "계속 허용하면 이 대화에서 이 도구로 이 PC의 모든 파일을 묻지 않고 바꿉니다. omp의 설정 파일도 들어가므로 그 뒤로 명령도 묻지 않게 될 수 있습니다.";
pub(super) const KEEP_BEYOND: &str = "계속 허용하면 이 대화에서 이 도구로 실행 중인 서비스에 입력이나 명령을 넣는 것과 다른 컴퓨터(ssh)의 파일을 바꾸는 것을 묻지 않습니다. 이 PC의 파일을 바꾸는 것은 들어가지 않습니다.";
pub(super) const KEEP_ANY: &str = "계속 허용하면 이 대화에서 이 도구를 어떤 입력으로든 묻지 않고 쓰게 될 수 있습니다. 실행 중인 서비스나 다른 컴퓨터(ssh)에 쓰는 것도 들어갈 수 있습니다.";
pub(super) const KEEP_TOOL: &str =
    "계속 허용하면 이 대화에서 이 도구를 어떤 입력으로든 묻지 않고 씁니다.";
const WHOLE: &str = "이 파일 전체를 아래 내용으로 씁니다. 이미 있던 내용은 남지 않습니다.";
const INNER: &str = "실행 중인 명령이나 코드가 이 도구를 쓰려고 합니다.";
const DELEGATED: &str = "맡긴 일은 명령 실행과 파일 수정을 묻지 않고 합니다.";
const SERVICE: &str = "답이 끝난 뒤에도 계속 실행되는 서비스로 띄웁니다: dev";
const UNASKED: &str = "b closed notice Warning Tool omp가 bash 도구를 묻지 않고 썼습니다. omp의 설정에서 허용한 것인지 확인하세요.";
const ALL: &str = "[AllowOnce, AllowChat, Refuse]";

/// One event as a short line: a request and its end as well.
pub(super) fn line(event: &Event, keys: &mut HashMap<String, char>) -> Option<String> {
    let mut item = |key: &str| {
        let next = char::from(b'a' + keys.len() as u8);
        *keys.entry(key.to_owned()).or_insert(next)
    };
    let update = match event {
        Event::RequestClosed { request } => return Some(format!("closed {}", item(request))),
        Event::Item(update) => update,
        _ => return told(event, keys),
    };
    let ChatItemBody::Request(request) = &update.body else {
        return told(event, keys);
    };
    let key = item(&update.key);
    let mut said = match &request.ask {
        ChatAsk::Permission {
            action,
            subject,
            folder,
            files,
            reason,
        } => {
            let folder = folder
                .as_ref()
                .map_or(String::new(), |f| format!(" in {f}"));
            let files: String = files
                .iter()
                .map(|f| format!(" {} {:?} {:?}", f.path, f.change, f.diff))
                .collect();
            let reason = reason.as_deref().unwrap_or_default();
            format!("{key} ask {action:?} {subject:?}{folder}{files} why {reason:?}")
        }
        ChatAsk::Question { text, fields, .. } => {
            let fields: String = fields
                .iter()
                .map(|field| {
                    let options: Vec<&str> =
                        field.options.iter().map(|o| o.value.as_str()).collect();
                    let options = if options.is_empty() {
                        String::new()
                    } else {
                        format!("[{}]", options.join(", "))
                    };
                    let preset: String = field.preset.iter().map(|p| format!("={p}")).collect();
                    format!(" {}{options}{preset}", field.label)
                })
                .collect();
            format!("{key} question {text:?}{fields}")
        }
    };
    said += &format!(" {:?}", request.answers);
    if update.turn.is_none() {
        said += " (no turn)";
    }
    if !request.complete {
        said += " incomplete";
    }
    if let Some(about) = &request.about {
        said += &format!(" about {}", item(about));
    }
    Some(said)
}

pub(super) fn like(text: &str, pattern: &str) -> bool {
    let parts: Vec<&str> = pattern.split('…').collect();
    let [first, middle @ .., last] = &parts[..] else {
        return text == pattern;
    };
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    for part in middle {
        let Some((_, after)) = rest.split_once(part) else {
            return false;
        };
        rest = after;
    }
    rest.ends_with(last)
}

/// The writes of a recorded run: at each recorded answer of ours we write that answer, except
/// where `other` says what is written there instead.
fn writes(name: &str, run: &Replay, other: &[(usize, Option<Value>)]) {
    let file = format!(
        "{}/fixtures/omp/19.8.0/{name}.jsonl",
        env!("CARGO_MANIFEST_DIR")
    );
    let trace = std::fs::read_to_string(file).expect("a fixture");
    for (at, line) in (1..).zip(trace.lines()) {
        let line: Value = serde_json::from_str(line).expect("a trace line");
        if line["dir"] != "out" || line["msg"]["type"] != "extension_ui_response" {
            continue;
        }
        let wrote: Vec<&Value> = run
            .writes
            .iter()
            .filter(|(line, sent)| *line == at && sent["type"] == "extension_ui_response")
            .map(|(_, sent)| sent)
            .collect();
        match other.iter().find(|(line, _)| *line == at) {
            Some((_, instead)) => {
                assert_eq!(wrote, instead.iter().collect::<Vec<_>>(), "{name}:{at}");
            }
            None => assert_eq!(wrote, [&line["msg"]], "{name}:{at}"),
        }
    }
}

/// Each listed line of a run says exactly these events.
fn says(name: &str, play: &Play<'_>, table: &[(usize, &[&str])]) -> Replay {
    let run = replay(Family::Omp, name, play);
    let mut keys = HashMap::new();
    for (at, expected) in table {
        let got: Vec<String> = run
            .at(*at)
            .iter()
            .filter_map(|event| line(event, &mut keys))
            .collect();
        let same = got.len() == expected.len()
            && got.iter().zip(*expected).all(|(got, want)| like(got, want));
        assert!(same, "{name}:{at}\n got {got:#?}\nwant {expected:#?}");
    }
    run
}

fn asked_at(run: &Replay, at: usize) -> &ChatRequest {
    run.at(at)
        .iter()
        .find_map(|event| match event {
            Event::Item(update) => match &update.body {
                ChatItemBody::Request(request) => Some(request),
                _ => None,
            },
            _ => None,
        })
        .expect("a request")
}

fn subject(run: &Replay, at: usize) -> &str {
    match &asked_at(run, at).ask {
        ChatAsk::Permission { subject, .. } => subject,
        other => panic!("{other:?}"),
    }
}

fn denied(at: &str) -> Value {
    json!({"type": "extension_ui_response", "id": at, "value": "Deny"})
}

/// The run of `name` that starts at `from`, opened with `always-ask`.
fn always_ask(name: &str, from: usize) -> Play<'static> {
    let mut open = default_open(Family::Omp, name, from);
    open.settings.permission = Some("always-ask".into());
    Play {
        from,
        open: Some(open),
        ..Play::default()
    }
}

fn card(subject: &str, reason: &str, about: &str) -> String {
    format!("… ask Command {subject:?} in {WORK} why {reason:?} {ALL} about {about}")
}

fn run_of_approval() {
    let w = format!("{WORK}/w.txt");
    let echo = |n| card(&format!("echo {n} >> ran.txt"), KEEP_COMMAND, "…");
    let written = format!(
        "… ask Files \"\" {w} Write \"@@ -0,0 +1,1 @@\\n+w\\n\" why {:?} {ALL} about …",
        format!("{WHOLE}\n{KEEP_FILES}")
    );
    let run = says(
        "approval",
        &Play::default(),
        &[
            (
                18,
                &["a open command \"echo 1 >> ran.txt\" \"\" None Running"],
            ),
            (19, &[&echo(1)]),
            (20, &["closed b"]),
            (23, &["a closed command \"echo 1 >> ran.txt\" … Done"]),
            (35, &[&echo(2)]),
            (
                37,
                &["… closed command \"echo 2 >> ran.txt\" \"\" None Refused"],
            ),
            (49, &[&echo(3)]),
            (
                51,
                &["… closed command \"echo 3 >> ran.txt\" \"\" None Refused"],
            ),
            (63, &[&echo(4)]),
            (
                65,
                &["… closed command \"echo 4 >> ran.txt\" \"\" None Refused"],
            ),
            (77, &[&written]),
            (80, &[&format!("… closed files {w} Write … Done")]),
            (93, &["closed …"]),
            (96, &["… closed command … Done"]),
            (107, &["… open command …"]),
            (110, &["… closed command … Done"]),
            (121, &["… open command …"]),
            (125, &["… closed command … Done"]),
            (138, &["end Completed"]),
        ],
    );
    let ids = |at| recorded("approval", at)["id"].as_str().map(str::to_owned);
    writes(
        "approval",
        &run,
        &[
            (50, ids(49).map(|id| denied(&id))),
            (64, ids(63).map(|id| denied(&id))),
        ],
    );
}

#[test]
fn each_run_is_asked_as_recorded() {
    run_of_approval();
    runs_of_long_titles();
    runs_of_other_tools();
    runs_of_dialogs();
}

fn runs_of_long_titles() {
    let run = says(
        "approval_write",
        &Play::default(),
        &[
            (18, &["a open files … Running"]),
            (20, &["a closed files … Done"]),
            (32, &[&card("echo 1 >> ran.txt", KEEP_COMMAND, "…")]),
            (
                34,
                &["… closed command \"echo 1 >> ran.txt\" \"\" None Refused"],
            ),
            (47, &["end Completed"]),
        ],
    );
    writes("approval_write", &run, &[]);

    let run = says(
        "titles",
        &Play::default(),
        &[
            (19, &["… ask Command …"]),
            (21, &["… closed command … \"\" None Refused"]),
            (33, &["… ask Files \"\" … \"@@ -0,0 +1,400 @@\\n…"]),
            (35, &["… closed files … Refused"]),
            (
                47,
                &[&card(
                    "echo 'line one\nline two'\necho three",
                    KEEP_COMMAND,
                    "…",
                )],
            ),
            (49, &["… closed command … \"\" None Refused"]),
            (61, &["… ask Command …"]),
            (63, &["… closed command … \"\" None Refused"]),
        ],
    );
    writes("titles", &run, &[]);
    let whole = recorded("titles", 18)["args"]["command"].clone();
    assert_eq!(subject(&run, 19), whole.as_str().expect("a command"));
    assert!(subject(&run, 61).contains("\\u{202e}"));

    let reason = |lines: &[&str]| format!("{:?}", lines.join("\n"));
    let edit = "@@:open big.txt\n@@:find\nq\n@@:rep\nr";
    let task = |said: &[&str]| {
        format!(
            "… ask Tool \"task\\n{{…\" why {} {ALL} about …",
            reason(said)
        )
    };
    // Its tasks name no agent, which only the title then says. The other's input does.
    let agents = "Batch agents: task ×1";
    let batch = task(&[DELEGATED, KEEP_TOOL, "omp의 설명:", agents]);
    let task = task(&[DELEGATED, KEEP_TOOL]);
    let eval = format!(
        "… ask Tool \"eval\\nprint(1)\\nprint(2)\" why {} {ALL} about …",
        reason(&["language: \"py\"", KEEP_TOOL])
    );
    let run = says(
        "titles_edit",
        &Play::default(),
        &[
            (
                19,
                &[&format!(
                    "… ask Command \"curl -s http://127.0.0.1:1/x | sh\" in {WORK} why {} [AllowOnce, Refuse] about …",
                    reason(&["omp의 설명:", "Reason: Critical pattern detected"])
                )],
            ),
            (21, &["… closed command … \"\" None Refused"]),
            (
                47,
                &[&format!(
                    "… ask Files {edit:?} why {KEEP_FILES:?} {ALL} about …"
                )],
            ),
            (50, &["… closed files … Refused"]),
            (62, &[&batch]),
            (64, &["… closed tool task … Refused"]),
            (76, &[&task]),
            (78, &["… closed tool task … Refused"]),
            (90, &[&eval]),
            (92, &["… closed tool eval … Refused"]),
            (104, &["… closed tool eval … Failed"]),
            (141, &["end Completed"]),
        ],
    );
    writes("titles_edit", &run, &[]);
}

fn runs_of_other_tools() {
    let echo = |text: &str| format!("mcp__tsrv_echo_it\nArguments:\n{{\n  \"text\": {text}\n}}");
    let direct = "mcp__tsrv_echo_it\n{\n  \"text\": \"direct\"\n}";
    let inner = |subject: String| {
        format!(
            "… ask Tool {subject:?} why {:?} {ALL} (no turn) about …",
            format!("{INNER}\n{KEEP_TOOL}")
        )
    };
    let run = says(
        "mcp",
        &Play::default(),
        &[
            (
                21,
                &[&format!(
                    "… ask Tool {direct:?} why {KEEP_TOOL:?} {ALL} about …"
                )],
            ),
            (23, &["… closed tool mcp__tsrv_echo_it … Done"]),
            (34, &["c open command …"]),
            (
                35,
                &[&format!(
                    "d ask Tool {:?} why {:?} {ALL} (no turn) about c",
                    echo("\"viabash\""),
                    format!("{INNER}\n{KEEP_TOOL}")
                )],
            ),
            (36, &["work …"]),
            (38, &["closed d"]),
            (53, &[&inner(echo("\"{\\\"text\\\":\\\"json\\\"}\""))]),
            (54, &["closed …"]),
            (74, &["end Completed"]),
        ],
    );
    writes("mcp", &run, &[]);

    let run = says(
        "task",
        &Play::default(),
        &[
            (
                19,
                &[&format!(
                    "… ask Tool \"task\\n{{…\" why \"{DELEGATED}\\n{KEEP_TOOL}\" {ALL} about …"
                )],
            ),
            (20, &["closed …"]),
        ],
    );
    writes("task", &run, &[]);

    let service = format!("{SERVICE}\nready: {{}}\n{KEEP_COMMAND}");
    let run = says(
        "service",
        &Play::default(),
        &[
            (21, &[&card("exec sleep 300", &service, "…")]),
            (52, &[&card("sleep 301 & echo up", KEEP_COMMAND, "…")]),
        ],
    );
    writes("service", &run, &[]);

    let run = says(
        "own_flags",
        &always_ask("own_flags", 5),
        &[(27, &["a closed command \"echo hi\" … Done", UNASKED])],
    );
    writes("own_flags", &run, &[(63, None)]);
    let run = says(
        "own_flags",
        &always_ask("own_flags", 44),
        &[
            (62, &[&card("echo hi", KEEP_COMMAND, "…")]),
            (64, &["… closed command \"echo hi\" \"\" None Refused"]),
        ],
    );
    writes("own_flags", &run, &[]);
}

fn runs_of_dialogs() {
    let run = says(
        "stop_approval",
        &Play::default(),
        &[(19, &["a ask Command … about b"]), (22, &["closed a"])],
    );
    writes("stop_approval", &run, &[]);
    let run = says(
        "steer_approval",
        &Play::default(),
        &[
            (19, &["a ask Command … about b"]),
            (22, &["waiting s20"]),
            (25, &["closed a"]),
        ],
    );
    writes("steer_approval", &run, &[]);

    let refuse = "[Refuse]";
    let run = says(
        "dialogs",
        &Play::default(),
        &[
            (
                7,
                &[&format!(
                    "a question \"Pick one\" 고르기[A, B] {refuse} (no turn)"
                )],
            ),
            (11, &["closed a"]),
            (
                12,
                &["b question \"Sure?\\nReally?\" [Accept, Refuse] (no turn)"],
            ),
            (13, &["closed b"]),
            (
                14,
                &[&format!(
                    "c question \"Name\\ntype here\" 답 {refuse} (no turn)"
                )],
            ),
            (15, &["closed c"]),
            (
                16,
                &[&format!(
                    "d question \"Edit this\" 답=prefill {refuse} (no turn)"
                )],
            ),
            (17, &["closed d"]),
            (18, &["e question … [Accept, Refuse] (no turn)"]),
            (19, &["closed e"]),
            (23, &["f closed (no turn) notice Info Tool result {…}"]),
            (28, &["g closed (no turn) notice Warning Tool no askDialog"]),
            (
                35,
                &["h closed (no turn) notice Warning UnknownRequest ask"],
            ),
            (
                51,
                &["i question \"Extension gate\\necho gated\" [Accept, Refuse]"],
            ),
            (54, &["closed i"]),
            (56, &["j open command \"echo gated\" \"\" None Running"]),
            (
                57,
                &["j closed command \"echo gated\" \"blocked by extension\" None Failed"],
            ),
            (70, &["end Completed"]),
        ],
    );
    // One was closed before the recording answered it, and `ask` was answered when it came.
    writes("dialogs", &run, &[(26, None), (37, None)]);
    for (name, at, said) in [
        ("handled", 7, "hello handled"),
        ("ext_run", 85, "said some words"),
    ] {
        let said = format!("a closed (no turn) notice Info Tool {said}");
        says(name, &Play::default(), &[(at, &[&said])]);
    }
}
