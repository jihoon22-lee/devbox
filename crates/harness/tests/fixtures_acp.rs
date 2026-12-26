//! Guards the recorded traces of the two tools that speak the agent client protocol.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// The adapter tests point at single lines (`oc:name:line`, `ag:name:line`), so the counts are fixed.
const OPENCODE: [(&str, usize); 38] = [
    ("01-start", 12),
    ("02-trust-disabled", 41),
    ("03-error-401", 9),
    ("03-error-429", 21),
    ("03-error-cut-once", 14),
    ("03-subagent-todo", 24),
    ("04-second-prompt-during-command", 29),
    ("04-second-prompt-during-output", 50),
    ("05-permissions", 89),
    ("05-question-form", 16),
    ("06-cancel", 99),
    ("07-bad-ids", 19),
    ("07-resume", 6),
    ("08-approval-env-content", 17),
    ("08-restore-resume", 10),
    ("08-settings", 64),
    ("09-compaction-busy", 20),
    ("09-compaction-updates", 39),
    ("10-mcp-proc2", 19),
    ("11-background", 42),
    ("11-concurrent-fresh-2", 3),
    ("11-selfrun-cancel", 32),
    ("11-selfrun-permission", 22),
    ("11-selfrun-prompt", 20),
    ("11-selfrun-steering", 20),
    ("11-sigterm-during-command", 13),
    ("13-ask-everything", 86),
    ("13-edits", 70),
    ("14-selfrun-reopened", 27),
    ("14-selfrun-stopped", 39),
    ("14-subagent-closed", 33),
    ("14-subagent-refused", 24),
    ("14-subagent-then-prompt", 32),
    ("14-subagent", 26),
    ("15-compaction-failed", 19),
    ("15-error-context", 23),
    ("15-error-quota", 9),
    ("15-form-partial", 47),
];

const ANTIGRAVITY: [(&str, usize); 39] = [
    ("01-start", 5),
    ("03-error-401", 18),
    ("03-error-429", 19),
    ("03-error-cut", 20),
    ("03-first-turn", 13),
    ("03-plan-subagent", 23),
    ("04-second-prompt-during-command", 21),
    ("04-second-prompt-during-output", 28),
    ("04-second-prompt-during-permission", 21),
    ("04-second-prompt-during-question", 19),
    ("05-permissions", 85),
    ("05-question-decline", 18),
    ("05-question-form", 17),
    ("05-write-permissions", 41),
    ("06-cancel-at-once", 18),
    ("06-cancel", 73),
    ("07-bad-ids", 37),
    ("07-resume", 7),
    ("08-approval-skip-flag", 21),
    ("08-config", 208),
    ("08-restore-resume", 14),
    ("09-compaction", 38),
    ("10-mcp-pps", 111),
    ("11-background-cancel", 25),
    ("11-background-later-cancel", 28),
    ("11-background-second-prompt", 29),
    ("11-background-wait", 25),
    ("11-cron", 20),
    ("11-cron-ended", 21),
    ("11-daemon-selfrun-cancel", 32),
    ("11-daemon-selfrun-nothing", 45),
    ("11-daemon-selfrun-prompt", 48),
    ("11-selfrun-permission", 34),
    ("11-stop-pps-eof-foreground", 20),
    ("11-timer", 21),
    ("13-edits", 78),
    ("13-error-after-tool", 22),
    ("15-compaction-failed", 23),
    ("15-form-partial", 52),
];

const FOLDERS: [(&str, &[(&str, usize)]); 2] = [
    ("opencode/2.6.3", &OPENCODE),
    ("antigravity/1.6.3", &ANTIGRAVITY),
];

fn folder(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name)
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

#[test]
fn acp_fixtures_keep_their_lines() {
    for (name, traces) in FOLDERS {
        // Every entry counts, so a file that the table does not name fails here.
        let found: BTreeMap<String, usize> = fs::read_dir(folder(name))
            .unwrap_or_else(|error| panic!("{name}: {error}"))
            .map(|entry| {
                let path = entry.expect("fixture entry").path();
                let file = path.file_name().expect("file name").to_string_lossy();
                (file.into_owned(), read(&path).lines().count())
            })
            .collect();
        let expected = traces
            .iter()
            .map(|&(trace, lines)| (format!("{trace}.jsonl"), lines))
            .collect();
        assert_eq!(found, expected, "{name}");
    }
}

#[test]
fn acp_fixtures_have_one_shape() {
    for (name, traces) in FOLDERS {
        for &(trace, _) in traces {
            let text = read(&folder(name).join(format!("{trace}.jsonl")));
            let last = text.lines().count();
            let mut earlier = 0;
            for (number, line) in text.lines().enumerate() {
                let at = format!("{name}/{trace}:{}", number + 1);
                let value: Value =
                    serde_json::from_str(line).unwrap_or_else(|error| panic!("{at}: {error}"));
                let fields = value
                    .as_object()
                    .unwrap_or_else(|| panic!("{at}: not an object"));
                assert_eq!(fields.len(), 3, "{at}");
                let dir = fields.get("dir").and_then(Value::as_str);
                assert!(matches!(dir, Some("out" | "in")), "{at}");
                let ms = fields
                    .get("ms")
                    .and_then(Value::as_u64)
                    .unwrap_or_else(|| panic!("{at}: no time"));
                assert!(ms >= earlier, "{at}: {ms} after {earlier}");
                earlier = ms;
                let message = &value["msg"];
                if number == 0 {
                    assert_eq!(dir, Some("out"), "{at}");
                    assert_eq!(message["method"], "initialize", "{at}");
                    assert_eq!(message["params"]["protocolVersion"], 1, "{at}");
                }
                // The one line that is no message says that the tool's output ended.
                if !message.is_object() {
                    assert_eq!(number + 1, last, "{at}");
                    assert_eq!(dir, Some("in"), "{at}");
                    assert_eq!(message, "<stdout closed>", "{at}");
                }
            }
        }
    }
}
