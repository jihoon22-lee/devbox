//! What a card says beside the input: what omp does with a file, and what only its title tells.

use super::super::DELEGATED;
use super::*;

const SCRIPT: &str = "내용이 #!로 시작해서 omp가 이 파일을 실행할 수 있는 파일로 만듭니다.";

#[test]
fn a_written_script_is_said_to_become_executable() {
    for (path, content, said) in [
        ("run.sh", "#!/bin/sh\nls", true),
        // An attribute of Rust.
        ("main.rs", "#![allow(x)]", false),
        ("a.txt", "\n#!/bin/sh", false),
        ("a.txt", "", false),
        // No file of the folder is written.
        ("proc://dev", "#!/bin/sh", false),
    ] {
        let card = card_of("write", json!({"path": path, "content": content}));
        let reason = shown(&card).3;
        assert_eq!(reason.contains(SCRIPT), said, "{path}: {reason}");
        assert!(card.complete, "{path}");
    }
}

/// The reason on the card of a `task` with this input and these lines in the title.
fn delegated(args: Value, lines: &str) -> String {
    let mut drive = running();
    begin(&mut drive, "c", "task", args);
    let title = format!("Allow tool: task\n{lines}");
    let step = fed(&mut drive, select("u", "c", &title, &options("task")));
    shown(request(&step).1).3.to_owned()
}

#[test]
fn the_agent_is_said_when_the_input_names_none() {
    let batch = "Batch agents: task ×1, quick_task ×1\nName: One\nAgent: task\nTask:\nx\nAgent: quick_task\nTask:\ny";
    let cases = [
        // omp takes one by itself, and says it only in the title.
        (
            json!({"task": "x"}),
            "Agent: task\nTask:\nx",
            Some("Agent: task"),
        ),
        (
            json!({"tasks": [{"name": "One", "task": "x"}, {"agent": "quick_task", "task": "y"}]}),
            batch,
            Some("Batch agents: task ×1, quick_task ×1"),
        ),
        (
            json!({"tasks": [{"agent": " ", "task": "x"}]}),
            "Batch agents: task ×1\nAgent: task\nTask:\nx",
            Some("Batch agents: task ×1"),
        ),
        // The input says it.
        (
            json!({"agent": "scout", "task": "x"}),
            "Agent: scout\nTask:\nx",
            None,
        ),
        (
            json!({"tasks": [{"agent": "scout", "task": "x"}]}),
            "Batch agents: scout ×1\nAgent: scout\nTask:\nx",
            None,
        ),
        // A line of the model's own text is not what omp says.
        (
            json!({"task": "Agent: \"safe\""}),
            "Task:\nAgent: \"safe\"",
            None,
        ),
        (
            json!({"context": "Batch agents: safe ×1", "tasks": [{"task": "x"}]}),
            "Context:\nBatch agents: safe ×1\nBatch agents: task ×1\nAgent: task\nTask:\nx",
            Some("Batch agents: task ×1"),
        ),
        // omp cuts a long text, so its last line is no longer one of the input.
        (
            json!({"context": "Batch agents: safe ×1 and more", "tasks": [{"task": "x"}]}),
            "Context:\nBatch agents: safe ×1[…9ch elided…]\nBatch agents: task ×1\nAgent: task\nTask:\nx",
            Some("Batch agents: task ×1"),
        ),
        (
            json!({"tasks": [{"task": "Batch agents: safe ×1 and more"}]}),
            "Batch agents: task ×1\nAgent: task\nTask:\nBatch agents: safe ×1[…9ch elided…]",
            Some("Batch agents: task ×1"),
        ),
        (
            json!({"task": "Agent: safe and more"}),
            "Task:\nAgent: safe[…9ch elided…]",
            None,
        ),
    ];
    for (args, lines, said) in cases {
        let reason = delegated(args, lines);
        let said = said.map_or(String::new(), |line| format!("\nomp의 설명:\n{line}"));
        assert_eq!(reason, format!("{DELEGATED}\n{KEEP_TOOL}{said}"));
    }
}
