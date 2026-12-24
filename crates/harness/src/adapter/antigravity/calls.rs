//! The tools of Antigravity that have a form of their own, and what it puts around output.

use crate::adapter::acp::{Call, Change, StepState};
use crate::adapter::diff::{fragment, hunk};
use crate::model::ChatFileChange;
use serde_json::{Map, Value};

/// `None` without a field it needs, so that the whole input is shown.
pub(super) fn shape(name: &str, input: &Map<String, Value>) -> Option<Call> {
    let text = |field: &str| input.get(field).and_then(Value::as_str);
    let flag = |field: &str| input.get(field) == Some(&Value::Bool(true));
    let file = |kind, diff| {
        let path = text("Path")?.to_owned();
        Some(Call::Files(vec![Change { path, kind, diff }]))
    };
    match name {
        // No field says the folder.
        "run_command" => Some(Call::Command {
            line: text("CommandLine")?.into(),
            folder: None,
        }),
        "write_file" => {
            let content = text("Content")?;
            // Where it is appended to is not known.
            if flag("Append") {
                return file(ChatFileChange::Edit, fragment("", content));
            }
            let kind = if flag("Overwrite") {
                ChatFileChange::Write
            } else {
                ChatFileChange::Add
            };
            file(kind, hunk("", content))
        }
        "edit_file" => {
            let piece = |edit: &Value| {
                let old = edit["Target"].as_str()?;
                Some(fragment(old, edit["Replacement"].as_str()?))
            };
            let diff = match input.get("Edits") {
                Some(edits) => {
                    let pieces = edits.as_array()?.iter().map(piece);
                    pieces.collect::<Option<String>>()?
                }
                None => fragment(text("Target")?, text("Replacement")?),
            };
            file(ChatFileChange::Edit, diff)
        }
        "call_mcp_tool" => Some(Call::Tool {
            name: text("ToolName")?.into(),
            server: text("ServerName").map(str::to_owned),
            input: input.get("Arguments").cloned().unwrap_or_default(),
        }),
        "update_steps" => {
            let steps = input.get("steps")?.as_array()?;
            let steps = steps.iter().map(|step| {
                let status = StepState::of(step["status"].as_str());
                Some((step["title"].as_str()?.to_owned(), status))
            });
            steps.collect::<Option<Vec<_>>>().map(Call::Plan)
        }
        _ => None,
    }
}

/// What stands before the output stays, without the two lines that every command has.
pub(super) fn output(text: String) -> String {
    const HEAD: &str = "\n\nCommand output:\n";
    const NONE: &str = "\n\nNo output from the command.";
    let split = text.split_once(HEAD);
    let Some((head, tail)) = split.or_else(|| Some((text.strip_suffix(NONE)?, ""))) else {
        return text;
    };
    let told = |line: &&str| {
        !line.is_empty()
            && !line.starts_with("Duration: ")
            && !line.starts_with("Command exited with code ")
    };
    let mut out: String = head
        .lines()
        .filter(told)
        .map(|line| format!("{line}\n"))
        .collect();
    out.push_str(tail);
    out
}
