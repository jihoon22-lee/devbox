//! Guards the recorded traces: no personal values, no moved lines, a closed schema.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// The adapter tests point at single lines (`T:name:line`), so the counts are fixed.
const TRACES: [(&str, usize); 23] = [
    ("01-protocol-errors", 21),
    ("01-startup-simple-turn", 27),
    ("03-code-mode-default-model", 84),
    ("03-end-states-noretry", 121),
    ("03-end-states-retry", 61),
    ("03-plan-and-reasoning", 45),
    ("03-second-turn-and-steer", 43),
    ("04-interrupt-approval", 28),
    ("04-interrupt-command", 22),
    ("04-interrupt-output", 40),
    ("05-approvals-command", 151),
    ("05-approvals-filechange", 117),
    ("05-server-requests", 203),
    ("06-danger-full-access-command-1-before-crash", 31),
    ("06-danger-full-access-command-2-resume", 26),
    ("06-first-rollout-kill-00-resume", 6),
    ("06-two-servers-B", 12),
    ("08-extra-checks", 106),
    ("08-settings", 138),
    ("09-tokens-and-compaction", 123),
    ("10-skills-and-mentions", 83),
    ("11-background-danger-full-access", 98),
    ("12-user-config", 57),
];

const PATHS: [&str; 5] = ["/home/", "/root/", "/Users/", "/tmp/", "/mnt/c/"];
const TOKEN_PREFIXES: [&str; 3] = ["sk-", "sess-", "eyJ"];
/// Account and host names that many machines have, and that the recordings use as plain words.
const ORDINARY_NAMES: [&str; 11] = [
    "root",
    "user",
    "dev",
    "admin",
    "runner",
    "codex",
    "ubuntu",
    "debian",
    "localhost",
    "test",
    "build",
];

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

fn codex() -> PathBuf {
    fixtures().join("codex/0.180.0")
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).expect("fixture folder") {
        let path = entry.expect("fixture entry").path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.push(path);
        }
    }
    found.sort();
    found
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn has_word(line: &str, word: &str) -> bool {
    line.match_indices(word).any(|(at, _)| {
        !line[..at].chars().next_back().is_some_and(is_word)
            && !line[at + word.len()..].chars().next().is_some_and(is_word)
    })
}

/// An ordinary name is not personal. A short one is a whole word, so that it does not match inside another.
fn has_name(line: &str, name: &str) -> bool {
    if name.is_empty()
        || ORDINARY_NAMES
            .iter()
            .any(|ordinary| name.eq_ignore_ascii_case(ordinary))
    {
        return false;
    }
    let (line, name) = (line.to_lowercase(), name.to_lowercase());
    if name.chars().count() >= 5 {
        line.contains(&name)
    } else {
        has_word(&line, &name)
    }
}

fn has_email(line: &str) -> bool {
    line.match_indices('@').any(|(at, _)| {
        let local = |c: char| c.is_ascii_alphanumeric() || "._%+-".contains(c);
        let domain: String = line[at + 1..]
            .chars()
            .take_while(|&c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
            .collect();
        line[..at].chars().next_back().is_some_and(local)
            && domain
                .trim_end_matches('.')
                .rsplit_once('.')
                .is_some_and(|(name, top)| {
                    !name.is_empty()
                        && top.len() >= 2
                        && top.chars().all(|c| c.is_ascii_alphabetic())
                })
    })
}

fn has_token(line: &str) -> bool {
    TOKEN_PREFIXES.iter().any(|prefix| {
        line.match_indices(prefix).any(|(at, _)| {
            let rest = line[at + prefix.len()..].chars();
            !line[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric())
                && rest.take_while(|&c| is_word(c) || c == '-').count() >= 16
        })
    })
}

fn personal_kinds(line: &str, host: &str, user: &str) -> Vec<&'static str> {
    // JSON escapes would otherwise glue their letter to the next word.
    let line = line
        .replace("\\n", " ")
        .replace("\\r", " ")
        .replace("\\t", " ");
    [
        ("path", PATHS.iter().any(|path| line.contains(path))),
        ("e-mail", has_email(&line)),
        ("token", has_token(&line)),
        ("host name", has_name(&line, host)),
        ("user name", has_name(&line, user)),
    ]
    .into_iter()
    .filter_map(|(kind, found)| found.then_some(kind))
    .collect()
}

/// Names the file, line and kind only, so a failure does not repeat the value.
fn personal_values(dir: &Path, host: &str, user: &str) -> Vec<String> {
    let mut found = Vec::new();
    for path in files(dir) {
        for (number, line) in read(&path).lines().enumerate() {
            for kind in personal_kinds(line, host, user) {
                found.push(format!("{}:{}: {kind}", path.display(), number + 1));
            }
        }
    }
    found
}

#[test]
fn fixtures_hold_no_personal_values() {
    let host = fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    let (host, user) = (host.trim(), std::env::var("USER").unwrap_or_default());

    let found = personal_values(&fixtures(), host, &user);
    assert!(
        found.is_empty(),
        "{} personal values:\n{}",
        found.len(),
        found.join("\n")
    );

    assert!(personal_kinds("\"see @ref.txt\"", "", "").is_empty());
    assert!(personal_kinds("\"see\\n@ref.txt, @deprecated\"", "", "").is_empty());
    assert_eq!(personal_kinds("a@example.org", "", ""), ["e-mail"]);
    assert_eq!(personal_kinds("key sk-0123456789abcdef", "", ""), ["token"]);
    assert!(personal_kinds("task-0123456789abcdef", "", "").is_empty());
    assert_eq!(
        personal_kinds("on\\nbox-1 by someone", "box-1", "someone"),
        ["host name", "user name"]
    );
    // An ordinary name is not personal, in any case.
    assert!(personal_kinds("the root user of localhost", "LocalHost", "Root").is_empty());
    assert!(personal_kinds("codex in dev", "codex", "dev").is_empty());
    // A long name is found inside a longer word and in other letters.
    assert_eq!(
        personal_kinds("of alexander22", "", "alexander"),
        ["user name"]
    );
    assert_eq!(
        personal_kinds("on DESKTOP-Q7", "desktop-q7", ""),
        ["host name"]
    );
    // A short name is found only as a word.
    assert_eq!(personal_kinds("by KIM.", "", "kim"), ["user name"]);
    assert!(personal_kinds("skimmed kimono", "", "kim").is_empty());

    let copy =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("personal-{}", std::process::id()));
    fs::create_dir_all(&copy).expect("copy folder");
    let text = read(&codex().join("01-startup-simple-turn.jsonl"));
    fs::write(copy.join("copy.jsonl"), format!("{text}\"/home/x\"\n")).expect("copy");
    let found = personal_values(&copy, "", "");
    fs::remove_dir_all(&copy).expect("remove copy");
    assert_eq!(found.len(), 1, "{found:?}");
}

#[test]
fn fixtures_keep_their_lines() {
    let names: BTreeSet<String> = files(&codex())
        .iter()
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "jsonl")
        })
        .filter_map(|path| path.file_stem()?.to_str().map(str::to_owned))
        .collect();
    assert_eq!(
        names,
        TRACES.iter().map(|(name, _)| (*name).to_owned()).collect()
    );

    for (name, lines) in TRACES {
        let text = read(&codex().join(format!("{name}.jsonl")));
        assert_eq!(text.lines().count(), lines, "{name}");
        for (number, line) in text.lines().enumerate() {
            let at = format!("{name}:{}", number + 1);
            let value: Value =
                serde_json::from_str(line).unwrap_or_else(|error| panic!("{at}: {error}"));
            let fields = value
                .as_object()
                .unwrap_or_else(|| panic!("{at}: not an object"));
            assert_eq!(fields.len(), 3, "{at}");
            assert!(
                matches!(
                    fields.get("dir").and_then(Value::as_str),
                    Some("out" | "in")
                ),
                "{at}"
            );
            assert!(fields.get("ms").is_some_and(Value::is_u64), "{at}");
            // Only the malformed input probes are raw lines, written as a string.
            let raw = name == "01-protocol-errors" && (15..=17).contains(&(number + 1));
            assert!(
                fields
                    .get("msg")
                    .is_some_and(|msg| msg.is_object() || raw && msg.is_string()),
                "{at}"
            );
        }
    }
}

fn references<'a>(value: &'a Value, found: &mut Vec<&'a str>) {
    match value {
        Value::Object(fields) => {
            found.extend(fields.get("$ref").and_then(Value::as_str));
            fields.values().for_each(|field| references(field, found));
        }
        Value::Array(items) => items.iter().for_each(|item| references(item, found)),
        _ => {}
    }
}

#[test]
fn schema_has_every_request_the_adapter_sends() {
    let text = read(&codex().join("schema.json"));
    assert!(text.len() <= 200 * 1024, "{} bytes", text.len());
    let schema: Value = serde_json::from_str(&text).expect("schema.json");

    let params = [
        "Initialize",
        "ThreadStart",
        "ThreadResume",
        "ThreadRead",
        "ThreadTurnsList",
        "ThreadItemsList",
        "ThreadCompactStart",
        "ThreadBackgroundTerminalsList",
        "ThreadBackgroundTerminalsTerminate",
        "TurnStart",
        "TurnSteer",
        "TurnInterrupt",
        "ConfigRead",
        "ModelList",
        "SkillsList",
        "GetAccount",
    ];
    let responses = [
        "CommandExecutionRequestApproval",
        "FileChangeRequestApproval",
        "PermissionsRequestApproval",
        "McpServerElicitationRequest",
        "ToolRequestUserInput",
    ];
    let wanted = params
        .iter()
        .map(|name| format!("{name}Params"))
        .chain(responses.iter().map(|name| format!("{name}Response")));
    for name in wanted {
        assert!(schema["definitions"][&name].is_object(), "{name}");
    }

    let mut found = Vec::new();
    references(&schema, &mut found);
    assert!(!found.is_empty());
    for reference in found {
        let pointer = reference
            .strip_prefix('#')
            .unwrap_or_else(|| panic!("outside the file: {reference}"));
        assert!(
            schema.pointer(pointer).is_some(),
            "unreachable: {reference}"
        );
    }
}
