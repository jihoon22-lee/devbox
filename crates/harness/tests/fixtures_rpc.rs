//! Guards the recorded Pi and omp traces: no moved lines, a closed line shape, every run started.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use serde_json::{Map, Value};

/// Later tests point at single lines (`T:name:line`), so the counts are fixed.
const PI: [(&str, usize); 40] = [
    ("abort_command", 55),
    ("abort_compact", 83),
    ("abort_output", 49),
    ("abort_question", 56),
    ("abort_queued", 63),
    ("abort_retry", 41),
    ("big_output", 116),
    ("cache", 24),
    ("commands", 19),
    ("compact", 96),
    ("compact_auto_keep", 84),
    ("dialogs", 57),
    ("err_400", 37),
    ("err_500", 62),
    ("err_cut", 52),
    ("err_mid_500", 76),
    ("ext_run", 92),
    ("ext_start", 11),
    ("handled", 46),
    ("model", 123),
    ("named", 39),
    ("named_flags", 62),
    ("nologin", 18),
    ("nomodel", 26),
    ("own_flags", 34),
    ("parallel", 62),
    ("queue", 126),
    ("retry_followup", 54),
    ("sess_create", 139),
    ("sess_restore", 127),
    ("start_note", 26),
    ("start_run", 30),
    ("states", 82),
    ("stats", 79),
    ("steer_changed", 55),
    ("steer_fail", 49),
    ("steer_idle", 46),
    ("stop_batch", 63),
    ("trust_default", 50),
    ("turn", 71),
];

const OMP: [(&str, usize); 72] = [
    ("abort_queued", 129),
    ("approval", 144),
    ("approval_write", 53),
    ("ask", 55),
    ("ask_data", 72),
    ("ask_timeout", 45),
    ("auto", 52),
    ("bg_fail", 64),
    ("bg_kill", 62),
    ("bg_long", 60),
    ("bg_prompt", 127),
    ("bg_race", 77),
    ("big_output", 96),
    ("cache", 30),
    ("commands", 33),
    ("compact", 141),
    ("compact_manual", 145),
    ("compact_prompt", 134),
    ("dialogs", 76),
    ("edit", 85),
    ("edit_long", 52),
    ("edit_patch", 53),
    ("err_400", 43),
    ("err_429_long", 44),
    ("err_cut", 56),
    ("err_cut_tool", 63),
    ("eval_bg", 65),
    ("exit_codes", 116),
    ("ext_run", 92),
    ("ext_start", 32),
    ("fail_after_accept", 42),
    ("form", 209),
    ("handled", 47),
    ("kill_id", 56),
    ("kill_in_turn", 90),
    ("mcp", 80),
    ("mention", 28),
    ("model", 131),
    ("named", 61),
    ("named_two", 37),
    ("nologin", 17),
    ("nomodel", 28),
    ("own_flags", 91),
    ("queue", 138),
    ("retry_followup", 80),
    ("service", 80),
    ("service_ends", 56),
    ("sess_restore", 126),
    ("skill_had", 100),
    ("skill_idle", 32),
    ("skill_own", 81),
    ("skill_steer", 69),
    ("start_run", 53),
    ("states", 74),
    ("stats", 89),
    ("steer_approval", 37),
    ("steer_changed", 78),
    ("steer_fail", 58),
    ("steer_form", 46),
    ("stop_approval", 58),
    ("stop_command", 60),
    ("stop_form", 58),
    ("stop_output", 50),
    ("stop_own", 90),
    ("stop_retry", 46),
    ("stop_silent", 44),
    ("stop_with_job", 96),
    ("task", 72),
    ("task_batch", 79),
    ("titles", 81),
    ("titles_edit", 147),
    ("turn", 79),
];

const FOLDERS: [(&str, &[(&str, usize)]); 2] = [("pi/1.10.0", &PI), ("omp/19.8.0", &OMP)];

/// The traces that hold more than one process, or label their only one.
const LABELLED: [&str; 14] = [
    "pi/1.10.0/named",
    "pi/1.10.0/named_flags",
    "pi/1.10.0/nologin",
    "pi/1.10.0/nomodel",
    "pi/1.10.0/own_flags",
    "pi/1.10.0/start_note",
    "pi/1.10.0/start_run",
    "pi/1.10.0/stats",
    "omp/19.8.0/auto",
    "omp/19.8.0/named",
    "omp/19.8.0/named_two",
    "omp/19.8.0/nomodel",
    "omp/19.8.0/own_flags",
    "omp/19.8.0/stats",
];

fn folder(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name)
}

/// File name (without the extension) and size of every file in a folder.
fn traces(name: &str) -> BTreeMap<String, u64> {
    fs::read_dir(folder(name))
        .unwrap_or_else(|error| panic!("{name}: {error}"))
        .map(|entry| {
            let entry = entry.expect("fixture entry");
            let file = entry.file_name().into_string().expect("fixture name");
            let size = entry.metadata().expect("fixture size").len();
            (file.trim_end_matches(".jsonl").to_owned(), size)
        })
        .collect()
}

fn text(folder_name: &str, trace: &str) -> String {
    let path = folder(folder_name).join(format!("{trace}.jsonl"));
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// Every line of every listed trace as (`folder/trace`, line number, fields).
fn lines() -> Vec<(String, usize, Map<String, Value>)> {
    let mut found = Vec::new();
    for (folder_name, listed) in FOLDERS {
        for &(trace, _) in listed {
            for (number, line) in text(folder_name, trace).lines().enumerate() {
                let at = format!("{folder_name}/{trace}");
                let fields = serde_json::from_str(line)
                    .unwrap_or_else(|error| panic!("{at}:{}: {error}", number + 1));
                found.push((at, number + 1, fields));
            }
        }
    }
    found
}

/// Started, input closed, ended (with what it had complained about), or an emptied note of the recorder.
fn is_signal(msg: &Map<String, Value>) -> bool {
    let keys: Vec<&str> = msg.keys().map(String::as_str).collect();
    match keys.as_slice() {
        [] => true,
        ["spawn"] => msg["spawn"].as_object().is_some_and(|spawn| {
            spawn.len() == 2
                && spawn
                    .get("args")
                    .and_then(Value::as_array)
                    .is_some_and(|args| args.iter().all(Value::is_string))
                && spawn.get("cwd").is_some_and(Value::is_string)
        }),
        ["stdin"] => msg["stdin"] == "EOF",
        ["exit"] => msg["exit"].is_u64(),
        ["exit", "stderr"] => msg["exit"].is_u64() && msg["stderr"].is_string(),
        _ => false,
    }
}

#[test]
fn rpc_traces_keep_their_lines() {
    for (folder_name, listed) in FOLDERS {
        let names: BTreeSet<String> = traces(folder_name).into_keys().collect();
        let wanted = listed.iter().map(|(name, _)| (*name).to_owned()).collect();
        assert_eq!(names, wanted, "{folder_name}");
        for &(trace, count) in listed {
            let found = text(folder_name, trace).lines().count();
            assert_eq!(found, count, "{folder_name}/{trace}");
        }
    }

    let mut labelled = BTreeSet::new();
    for (trace, number, fields) in lines() {
        let at = format!("{trace}:{number}");
        let dir = fields.get("dir").and_then(Value::as_str);
        assert!(matches!(dir, Some("out" | "in" | "signal")), "{at}");
        assert!(fields.get("ms").is_some_and(Value::is_u64), "{at}");
        let msg = fields.get("msg").and_then(Value::as_object);
        let msg = msg.unwrap_or_else(|| panic!("{at}: msg is not an object"));
        if dir == Some("signal") {
            assert!(is_signal(msg), "{at}");
        }
        if let Some(label) = fields.get("proc") {
            let label = label.as_str().unwrap_or_default();
            assert!(
                label.len() == 1 && label.as_bytes()[0].is_ascii_lowercase(),
                "{at}"
            );
            labelled.insert(trace);
        }
        let expected = 3 + usize::from(fields.contains_key("proc"));
        assert_eq!(fields.len(), expected, "{at}");
    }
    assert_eq!(
        labelled,
        LABELLED.iter().map(|name| (*name).to_owned()).collect()
    );
}

#[test]
fn every_rpc_run_starts_with_a_spawn() {
    let mut started = BTreeSet::new();
    for (trace, number, fields) in lines() {
        let at = format!("{trace}:{number}");
        let spawn = fields["msg"].get("spawn");
        if number == 1 {
            assert!(spawn.is_some(), "{at}");
        }
        let process = (
            trace,
            fields
                .get("proc")
                .and_then(Value::as_str)
                .map(str::to_owned),
        );
        if let Some(spawn) = spawn {
            let cwd = spawn["cwd"].as_str();
            assert!(
                matches!(cwd, Some("/fixture/1/a/b/work" | "/fixture/1/other")),
                "{at}: {cwd:?}"
            );
            started.insert(process);
        } else if fields["dir"] != "signal" {
            assert!(started.contains(&process), "{at}");
        }
    }
}

#[test]
fn a_path_written_with_dashes_is_replaced_too() {
    for (folder_name, listed) in FOLDERS {
        let mut seen = 0;
        for &(trace, _) in listed {
            for (number, line) in text(folder_name, trace).lines().enumerate() {
                for after in line.split("/sessions/").skip(1) {
                    seen += 1;
                    assert!(
                        after.starts_with("-fixture-1-") || after.starts_with("--fixture-1-"),
                        "{folder_name}/{trace}:{}",
                        number + 1
                    );
                }
            }
        }
        assert!(seen > 0, "{folder_name}: no session folder in the traces");
    }
}

#[test]
fn rpc_traces_stay_small() {
    let total: u64 = FOLDERS
        .iter()
        .flat_map(|(folder_name, _)| traces(folder_name).into_values())
        .sum();
    assert!(total < 2_200_000, "{total} bytes");
}
