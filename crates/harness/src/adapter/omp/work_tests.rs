//! Background work, against the recorded runs.

use super::open_tests::{Drive, written};
use super::turn_tests::read::{chat, command, fed, reads, recorded, told};
use crate::adapter::rpc::replay::{Play, replay};
use crate::adapter::*;
use crate::model::*;
use serde_json::{Value, json};
use std::collections::HashMap;

/// Feeds what omp wrote in these lines of a run, and gives the events of each.
fn feed(
    drive: &mut Drive,
    name: &str,
    lines: impl IntoIterator<Item = usize>,
) -> Vec<(usize, Vec<Event>)> {
    let file = format!(
        "{}/fixtures/omp/19.8.0/{name}.jsonl",
        env!("CARGO_MANIFEST_DIR")
    );
    let trace = std::fs::read_to_string(file).expect("a fixture");
    let trace: Vec<Value> = trace
        .lines()
        .map(|line| serde_json::from_str(line).expect("a trace line"))
        .collect();
    let mut events = Vec::new();
    for at in lines {
        let line = &trace[at - 1];
        if line["dir"] == "in" {
            events.push((at, fed(drive, line["msg"].clone()).events));
        }
    }
    events
}

fn said(events: &[Event]) -> Vec<String> {
    let mut keys = HashMap::new();
    events.iter().filter_map(|e| told(e, &mut keys)).collect()
}

fn works(events: &[Event]) -> Vec<Vec<String>> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Work(Some(work)) => Some(work.iter().map(|w| w.id.clone()).collect()),
            _ => None,
        })
        .collect()
}

/// A conversation in which omp has listed its builtin `jobs`.
fn listed() -> Drive {
    let mut drive = chat();
    let jobs = json!({"type": "available_commands_update",
        "commands": [{"name": "jobs", "source": "builtin"}]});
    fed(&mut drive, jobs);
    drive
}

fn end_work(drive: &mut Drive, work: &str) -> Step {
    command(drive, Command::EndWork { work: work.into() })
}

/// A call that goes on as the work `id`.
fn backgrounded(drive: &mut Drive, tool: &str, id: &str, state: &str) -> Vec<Event> {
    let start = json!({"type": "tool_execution_start", "toolCallId": id, "toolName": tool,
        "args": {"command": "sleep 9"}});
    fed(drive, start);
    let end = json!({"type": "tool_execution_end", "toolCallId": id, "toolName": tool,
        "result": {"content": [{"type": "text", "text": "backgrounded"}],
            "details": {"async": {"state": state, "jobId": id}}},
        "isError": false});
    fed(drive, end).events
}

#[test]
fn only_background_tasks_are_subagents() {
    for (tool, expected) in [("task", true), ("bash", false)] {
        let mut drive = listed();
        let events = backgrounded(&mut drive, tool, "one", "running");
        assert!(
            events
                .iter()
                .any(|event| matches!(event, Event::Work(Some(work))
            if work.iter().any(|item| item.id == "one" && item.subagent == expected)))
        );
    }
}

#[test]
fn each_run_keeps_its_work_as_recorded() {
    let long = "python3 -c 'import time; time.sleep(75)'; echo finally";
    let long_work = format!("work [python3-1 {long:?} true]");
    reads(
        "bg_long",
        false,
        &[
            (18, &[&format!("a open command {long:?} \"\" None Running")]),
            (21, &[&long_work]),
            (34, &["end Completed"]),
            (38, &["a += \"finally\\n\""]),
            (
                40,
                &[
                    "a closed command … \"finally\\n\\n\\n[took 75.30s]\" Some(0) Done",
                    "work []",
                ],
            ),
            (41, &["turn Tool"]),
            (43, &[]),
            (51, &["end Completed"]),
        ],
    );
    reads(
        "bg_fail",
        false,
        &[
            (20, &["a += \"line 1\\n\""]),
            (25, &["work [echo-line … true]"]),
            (44, &["a += \"line 2\\n\""]),
            (
                46,
                &[
                    "a closed command … \"line 1\\nline 2\\n\\n\\n[took 4.54s]\\n[ended by exit/errexit]\\n\\n[exit code 3]\" Some(3) Failed",
                    "work []",
                ],
            ),
            (47, &["turn Tool"]),
        ],
    );
    reads(
        "queue",
        false,
        &[
            (
                55,
                &["a open command \"sleep 2; echo ok\" \"\" None Running"],
            ),
            (56, &["work [sleep-1 \"sleep 2; echo ok\" true]"]),
            (87, &["a += \"ok\\n\""]),
            (89, &["a closed command … Done", "work []"]),
        ],
    );
    reads(
        "bg_race",
        false,
        &[
            (24, &["work [python3-1 … true]"]),
            (41, &["end Completed"]),
            (42, &["a += …"]),
            (44, &["a closed command … Done", "work []"]),
            (45, &["turn Tool"]),
            (57, &["end Completed"]),
            (59, &["turn User"]),
            (61, &["accepted i46"]),
        ],
    );
    reads(
        "bg_prompt",
        false,
        &[
            (25, &["work [python3-1 … true]"]),
            (47, &["turn User"]),
            (74, &["a += \"finished\\n\""]),
            (77, &["a closed command … Done", "work []"]),
            (119, &["end Completed"]),
        ],
    );
    let none = "a closed (no turn) tool /jobs  \"No running background job with id \\\"python3\\\".\" Done";
    reads(
        "bg_kill",
        false,
        &[
            (
                43,
                &[
                    "accepted i42",
                    "a closed (no turn) tool /jobs  \"Background Jobs\\nRunning: 1\\n…\" Done",
                ],
            ),
            (44, &["finished i42"]),
            (46, &["accepted i45", &none.replacen('a', "b", 1)]),
            (
                49,
                &[
                    "accepted i48",
                    "c closed (no turn) tool /jobs  \"Cancelled 1 background job.\" Done",
                ],
            ),
            (
                51,
                &[
                    "d closed command … \"[cancelled]\\n\" None Stopped",
                    "work []",
                ],
            ),
            (52, &[]),
        ],
    );
    reads(
        "kill_in_turn",
        false,
        &[
            (23, &["work [python3-1 … true]"]),
            (
                56,
                &["accepted i55", "a closed (no turn) tool /jobs … Done"],
            ),
            (57, &["finished i55"]),
            (59, &["b closed command … Stopped", "work []"]),
            (60, &["accepted s58", "c closed … tool /jobs … Done"]),
            (61, &[]),
            (82, &["end Completed"]),
        ],
    );
    reads(
        "exit_codes",
        false,
        &[
            (65, &["a open command \"sleep 5\" \"\" None Running"]),
            (66, &["work [sleep-1 \"sleep 5\" true]"]),
            (108, &["end Completed"]),
            (
                112,
                &[
                    "a closed command \"sleep 5\" \"[cancelled]\\n\" None Stopped",
                    "work []",
                ],
            ),
        ],
    );
    let replay = reads(
        "task",
        false,
        &[
            (18, &["a open tool task … Running"]),
            (21, &["a += …"]),
            (22, &["a open tool task … Running"]),
            (
                23,
                &[
                    "a closed tool task … Done",
                    "work [One \"task · One\" false]",
                ],
            ),
            (36, &["end Completed"]),
            (
                51,
                &[
                    "a closed tool task … \"Spawned agent `One`…\\nBackground task One complete.\" Done",
                    "work []",
                ],
            ),
            (52, &["turn Tool"]),
        ],
    );
    for line in 39..=50 {
        assert!(said(replay.at(line)).is_empty(), "{line}");
    }
    let [Event::Item(item), Event::Work(Some(work))] = replay.at(23) else {
        panic!("{:?}", replay.at(23));
    };
    assert_eq!(work[0].turn, item.turn);
    reads(
        "task_batch",
        false,
        &[
            (
                22,
                &[
                    "a closed tool task … Done",
                    "work [One \"task · One\" false, Two \"task · Two\" false]",
                ],
            ),
            (45, &["work [Two \"task · Two\" false]"]),
            (46, &["turn Tool"]),
            (
                63,
                &[
                    "accepted i62",
                    "b closed (no turn) tool /jobs  \"Cancelled background job Two.\" Done",
                ],
            ),
            (67, &[]),
            (
                71,
                &[
                    "a closed tool task … \"Spawned…\\nBackground task Two failed.\" Failed",
                    "work []",
                ],
            ),
        ],
    );
    reads(
        "eval_bg",
        false,
        &[
            (
                23,
                &[
                    "a closed tool eval … \"[backgrounded as eval-py …\" Done",
                    "work [eval-py \"eval · eval-py\" false]",
                ],
            ),
            (40, &[]),
            (41, &["end Completed"]),
            (44, &["a closed tool eval … \"one\\ntwo\" Done", "work []"]),
        ],
    );
    let echo = "mcp__tsrv_echo_it --text viabash";
    reads(
        "mcp",
        false,
        &[
            (34, &[&format!("a open command {echo:?} \"\" None Running")]),
            (36, &[&format!("work [mcp-tsrv {echo:?} true]")]),
            (43, &["a += \"echo: viabash\\n\""]),
            (52, &["a closed command … Done", "work []"]),
            (55, &["work [mcp-tsrv-2 … true]"]),
            (60, &[]),
            (73, &["b closed command … Done", "work []"]),
            (74, &["end Completed"]),
        ],
    );
}

#[test]
fn work_is_ended_by_its_own_name() {
    let mut drive = listed();
    feed(&mut drive, "kill_id", 7..=41);
    let sent = end_work(&mut drive, "python3-1");
    let lines = written(&sent);
    let kill = json!({"id": lines[0]["id"], "message": "/jobs kill python3-1", "type": "prompt"});
    assert_eq!(lines, [kill]);
    assert!(sent.events.is_empty());
    assert!(fed(&mut drive, recorded("kill_id", 43)).events.is_empty());
    let mut response = recorded("kill_id", 44);
    response["id"] = lines[0]["id"].clone();
    assert!(fed(&mut drive, response).events.is_empty());
    let events = fed(&mut drive, recorded("kill_id", 45)).events;
    assert_eq!(
        said(&events),
        [
            "a closed command \"python3 -c 'import time; time.sleep(60)'; echo finished\" \"[cancelled]\\n\" None Stopped",
            "work []"
        ]
    );
}

#[test]
fn work_that_is_gone_already_leaves_the_list() {
    let mut drive = listed();
    feed(&mut drive, "kill_id", 7..=41);
    end_work(&mut drive, "python3-1");
    let gone = json!({"type": "command_output",
        "text": "No running background job with id \"python3-1\"."});
    let events = fed(&mut drive, gone).events;
    assert_eq!(said(&events), ["a ends Stopped", "work []"]);
}

#[test]
fn only_one_listed_work_is_ended() {
    let mut drive = listed();
    backgrounded(&mut drive, "bash", "real", "running");
    assert_eq!(end_work(&mut drive, "nope"), Step::default());

    let notice = |step: &Step, name: &str| {
        assert!(step.writes.is_empty(), "{name}");
        assert_eq!(
            said(&step.events),
            [format!(
                "a closed notice Warning Tool 이 작업은 여기서 끝낼 수 없습니다: {name}"
            )]
        );
    };
    for name in ["all", "All", "a b"] {
        let mut drive = listed();
        backgrounded(&mut drive, "task", name, "running");
        notice(&end_work(&mut drive, name), name);
    }
    let mut drive = chat();
    backgrounded(&mut drive, "bash", "real", "running");
    notice(&end_work(&mut drive, "real"), "real");
}

#[test]
fn work_whose_last_line_was_lost_ends_with_its_report() {
    let mut drive = listed();
    let events = feed(&mut drive, "bg_fail", (7..=43).chain(47..=49));
    let (at, last) = events.last().expect("lines");
    assert_eq!(*at, 49);
    assert_eq!(said(last), ["a ends Failed", "work []"]);
}

#[test]
fn work_of_an_unknown_state_stays() {
    let mut drive = listed();
    let events = backgrounded(&mut drive, "bash", "real", "running");
    assert_eq!(works(&events), [["real"]]);
    let update = json!({"type": "tool_execution_update", "toolCallId": "real", "toolName": "bash",
        "partialResult": {"content": [],
            "details": {"async": {"state": "paused", "jobId": "real"}}}});
    assert!(fed(&mut drive, update).events.is_empty());
    assert!(!written(&end_work(&mut drive, "real")).is_empty());
}

#[test]
fn a_backgrounded_command_is_not_closed_by_its_message() {
    let mut drive = listed();
    let events = feed(&mut drive, "bg_long", (7..=20).chain(22..=23));
    let (at, last) = events.last().expect("lines");
    assert_eq!(*at, 23);
    assert_eq!(works(last), [["python3-1"]]);
    let closed = |e: &Event| matches!(e, Event::Item(i) if !i.open && matches!(i.body, ChatItemBody::Command { .. }));
    assert!(!events.iter().flat_map(|(_, e)| e).any(closed));
}

#[test]
fn a_named_service_is_no_work() {
    for name in ["service", "service_ends"] {
        let replay = replay(Family::Omp, name, &Play::default());
        assert!(!replay.all().any(|e| matches!(e, Event::Work(_))), "{name}");
    }
}

/// The item as it is told when a call of `tool` goes on, and as it is told when its work ends.
fn inline(tool: &str, failed: bool, state: &str) -> (Vec<String>, Vec<String>) {
    let mut drive = chat();
    let result = |text: &str, state: &str| {
        json!({"content": [{"type": "text", "text": text}],
            "details": {"async": {"state": state, "jobId": "Sub"}}})
    };
    let start = json!({"type": "tool_execution_start", "toolCallId": "c", "toolName": tool,
        "args": {}});
    fed(&mut drive, json!({"type": "agent_start"}));
    fed(&mut drive, start);
    let end = json!({"type": "tool_execution_end", "toolCallId": "c", "toolName": tool,
        "result": result("first", "running"), "isError": failed});
    let went_on = said(&fed(&mut drive, end).events);
    let update = json!({"type": "tool_execution_update", "toolCallId": "c", "toolName": tool,
        "partialResult": result("then", state)});
    (went_on, said(&fed(&mut drive, update).events))
}

#[test]
fn a_task_that_failed_stays_failed_and_keeps_its_result() {
    let item = |tool: &str, text: &str, status: &str| {
        format!("a closed tool {tool} {{}} {text:?} {status}")
    };
    let cases = [
        ("task", true, "completed", "Failed", "first\nthen", "Failed"),
        (
            "task",
            true,
            "cancelled",
            "Failed",
            "first\nthen",
            "Stopped",
        ),
        ("task", false, "completed", "Done", "first\nthen", "Done"),
        ("task", false, "failed", "Done", "first\nthen", "Failed"),
        ("eval", true, "completed", "Failed", "then", "Failed"),
        ("eval", false, "completed", "Done", "then", "Done"),
    ];
    for (tool, failed, state, first, text, last) in cases {
        let (went_on, ended) = inline(tool, failed, state);
        let case = format!("{tool} {failed} {state}");
        assert_eq!(went_on[0], item(tool, "first", first), "{case}");
        assert_eq!(ended[0], item(tool, text, last), "{case}");
    }
}
