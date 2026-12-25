//! The recorded Claude Code traces that later tests cite by line number.
//! Personal values are checked for every fixture folder in `fixtures.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

const TRACES: [(&str, usize); 81] = [
    // opening and settings
    ("cmd_list", 32),
    ("e12_no_login", 14),
    ("e1_ids", 59),
    ("e1_same_id_twice", 42),
    ("e29_bypass", 68),
    ("e36_order", 8),
    ("e49_together", 31),
    ("e49_tool_default", 52),
    ("e9_clear", 43),
    ("set_control", 47),
    // turns and items
    ("acc_kinds", 66),
    ("e15_hook", 71),
    ("e2_later_in_turn", 49),
    ("e32_tokens", 89),
    ("e4_thinking", 63),
    ("e51_command_results", 228),
    ("e75_sub_files", 45),
    ("mid_cmd", 24),
    ("mid_text", 23),
    ("out_400", 14),
    ("out_400_too_long", 12),
    ("out_401", 14),
    ("out_429", 14),
    ("out_529", 14),
    ("out_blocks", 36),
    ("out_cut", 23),
    ("out_cut_tool", 30),
    ("out_max_tokens", 18),
    ("out_refusal", 16),
    ("out_subagent", 34),
    // approvals and questions
    ("e30_no_input", 53),
    ("e31_mcp_tool", 70),
    ("e46_sub_perm", 84),
    ("e47_two_at_once", 59),
    ("e5_plan", 80),
    ("e69_plan_asks", 76),
    ("e72_hook_changes", 54),
    ("e8_files", 149),
    ("int_ctl_perm", 45),
    ("permio_deny", 18),
    ("permio_remember_session", 28),
    ("q_stdio_free", 18),
    ("q_stdio_many", 18),
    // interrupt, compaction, closing, gaps
    ("acc_kill_resend_output", 42),
    ("cmp_auto_env", 30),
    ("cmp_fail", 28),
    ("cmp_interrupt", 29),
    ("cmp_manual", 38),
    ("cmp_nothing", 41),
    ("e24_interrupt_hook", 29),
    ("e33_interrupt_queued", 26),
    ("end_eof_idle", 13),
    ("end_term_command", 12),
    ("int_ctl_command", 45),
    ("int_ctl_idle", 38),
    ("int_ctl_output", 45),
    ("permio_init_after_reconnect", 21),
    ("q_interrupt_cancel", 21),
    // background work and turns the tool starts
    ("bg_cron", 20),
    ("bg_interrupt", 38),
    ("bg_report", 33),
    ("bg_stop_task", 24),
    ("e16_work", 85),
    ("e26_stop_cron", 37),
    ("e2_later_in_self", 58),
    ("e43_self_interrupt", 75),
    ("e52_bg_sub", 73),
    ("e52_bg_sub_ours", 79),
    ("e52_bg_sub_turn", 47),
    ("e53_deny_stop", 78),
    ("e53_stop_agent", 73),
    ("e73_failed", 83),
    ("e73_long_timeout", 48),
    ("e73_sub_bg_cmd", 72),
    ("e73_sub_timeout", 45),
    ("e74_sub_waits_auto", 59),
    ("e76_mcp_slow", 96),
    ("e76_monitor", 70),
    ("e76_workflow", 53),
    ("e78_deny_sub", 53),
    // settings that appeared in the folder during a chat
    ("e88_folder_guard", 82),
];

const OURS: [&str; 2] = [
    "00000001-0000-4000-8000-000000000001",
    "00000002-0000-4000-8000-000000000002",
];

fn claude() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/claude/2.1.357")
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn parse(path: &Path) -> Vec<Value> {
    read(path)
        .lines()
        .enumerate()
        .map(|(number, line)| {
            serde_json::from_str(line)
                .unwrap_or_else(|error| panic!("{}:{}: {error}", path.display(), number + 1))
        })
        .collect()
}

fn trace(name: &str) -> Vec<Value> {
    parse(&claude().join(format!("{name}.jsonl")))
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("{}: {error}", dir.display()))
        .map(|entry| entry.expect("fixture entry").path())
        .collect()
}

#[test]
fn claude_traces_keep_their_lines() {
    let names: BTreeSet<String> = entries(&claude())
        .iter()
        .filter(|path| path.is_file())
        .filter_map(|path| path.file_name()?.to_str().map(str::to_owned))
        .collect();
    assert_eq!(
        names,
        TRACES
            .iter()
            .map(|(name, _)| format!("{name}.jsonl"))
            .collect()
    );
    assert_eq!(TRACES.iter().map(|(_, lines)| lines).sum::<usize>(), 3870);

    for (name, lines) in TRACES {
        let trace = trace(name);
        assert_eq!(trace.len(), lines, "{name}");
        for (number, line) in trace.iter().enumerate() {
            let at = format!("{name}:{}", number + 1);
            let fields = line
                .as_object()
                .unwrap_or_else(|| panic!("{at}: not an object"));
            assert!(
                fields
                    .keys()
                    .all(|key| ["dir", "ms", "msg", "proc"].contains(&key.as_str())),
                "{at}"
            );
            assert!(
                matches!(line["dir"].as_str(), Some("in" | "out" | "note")),
                "{at}"
            );
            assert!(line["ms"].is_u64(), "{at}");
            assert!(line["msg"].is_object(), "{at}");
        }
    }
}

#[test]
fn every_claude_run_starts_with_a_spawn() {
    for (name, _) in TRACES {
        let mut spawned = BTreeSet::new();
        for (number, line) in trace(name).iter().enumerate() {
            let at = format!("{name}:{}", number + 1);
            let process = line["proc"].as_str().map(str::to_owned);
            let spawn = line["dir"] == "note" && line["msg"]["spawn"]["args"].as_array().is_some();
            assert!(number > 0 || spawn, "{at}: the first line is not a spawn");
            if spawn {
                spawned.insert(process);
            } else if line["dir"] != "note" {
                assert!(spawned.contains(&process), "{at}: no spawn before it");
            }
        }
    }
}

#[test]
fn claude_traces_are_of_one_version() {
    let (mut inits, mut answers) = (0, 0);
    for (name, _) in TRACES {
        for (number, line) in trace(name).iter().enumerate() {
            let at = format!("{name}:{}", number + 1);
            let message = &line["msg"];
            if line["dir"] != "in" {
                continue;
            }
            let version = if message["type"] == "system" && message["subtype"] == "init" {
                inits += 1;
                &message["claude_code_version"]
            } else {
                // Only the answer to `initialize` lists both.
                let answer = &message["response"]["response"];
                if answer.get("commands").is_none() || answer.get("models").is_none() {
                    continue;
                }
                answers += 1;
                &answer["claude_code_version"]
            };
            assert_eq!(version, "2.1.357", "{at}");
        }
    }
    assert!(inits > 0 && answers > 0, "{inits} {answers}");
}

#[test]
fn the_journals_name_our_instructions() {
    let journal = |name: &str| parse(&claude().join(format!("journal/{name}.jsonl")));
    let (steer, killed, cancelled) = (journal("steer"), journal("killed"), journal("cancelled"));
    assert_eq!(
        BTreeMap::from([
            ("steer", steer.len()),
            ("killed", killed.len()),
            ("cancelled", cancelled.len()),
        ]),
        BTreeMap::from([("steer", 12), ("killed", 5), ("cancelled", 10)])
    );
    assert_eq!(entries(&claude().join("journal")).len(), 3);

    assert_eq!(steer[3]["uuid"], OURS[0]);
    assert_eq!(steer[9]["attachment"]["source_uuid"], OURS[1]);
    assert_eq!(killed[3]["uuid"], OURS[1]);
    assert_eq!(cancelled[6]["type"], "queue-operation");
    assert_eq!(cancelled[6]["reason"], "cleared_on_cancel");
}

fn size(dir: &Path) -> u64 {
    entries(dir)
        .iter()
        .map(|path| {
            if path.is_dir() {
                size(path)
            } else {
                fs::metadata(path).expect("fixture size").len()
            }
        })
        .sum()
}

#[test]
fn claude_traces_stay_small() {
    let bytes = size(&claude());
    assert!(bytes < 2_000_000, "{bytes} bytes");
}
