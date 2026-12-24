//! The tools of Antigravity that have a form of their own, and what it puts around output.

use crate::adapter::acp::{Call, Change, Holds, Remark, StepState};
use crate::adapter::diff::{Sides, fragment, hunk};
use crate::model::ChatFileChange;
use serde_json::{Map, Value};

/// `None` without a field it needs, so that the whole input is shown.
pub(super) fn shape(name: &str, input: &Map<String, Value>) -> Option<Call> {
    let text = |field: &str| input.get(field).and_then(Value::as_str);
    let flag = |field: &str| input.get(field) == Some(&Value::Bool(true));
    let whole = |diff| Sides {
        diff,
        hidden: false,
    };
    let file = |kind, Sides { diff, hidden }| {
        let path = text("Path")?.to_owned();
        Some(Call::Files(vec![Change {
            path,
            kind,
            diff,
            hidden,
        }]))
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
            file(kind, whole(hunk("", content)))
        }
        "edit_file" => {
            let piece = |edit: &Value| {
                let old = edit["Target"].as_str()?;
                Some(fragment(old, edit["Replacement"].as_str()?))
            };
            let joined = |mut all: Sides, piece: Sides| {
                all.diff.push_str(&piece.diff);
                all.hidden |= piece.hidden;
                all
            };
            let diff = match input.get("Edits") {
                // Beside `Edits` they are not used, so the whole input has to be shown.
                Some(_) if input.contains_key("Target") || input.contains_key("Replacement") => {
                    return None;
                }
                Some(edits) => {
                    let mut pieces = edits.as_array()?.iter().map(piece);
                    pieces.try_fold(whole(String::new()), |all, piece| Some(joined(all, piece?)))?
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

/// The fields a diff can show.
pub(super) fn holds(field: &str) -> Option<Holds> {
    match field {
        "Path" => Some(Holds::Path),
        "Content" => Some(Holds::Content),
        "Target" => Some(Holds::Old),
        "Replacement" => Some(Holds::New),
        _ => None,
    }
}

/// What a card says of an input field. `Shown` is what [`shape`] reads of the value.
pub(super) fn remark(name: &str, field: &str, value: &Value) -> Remark {
    let on = *value == Value::Bool(true);
    // A piece that says more than what it replaces and with what.
    let plain = |piece: &Value| {
        let mut fields = piece.as_object().into_iter().flat_map(Map::keys);
        fields.all(|field| field == "Target" || field == "Replacement")
    };
    match (name, field) {
        (_, "Overwrite") if on => Remark::Words("같은 이름의 파일이 있으면 통째로 바꿉니다."),
        (_, "Append") if on => Remark::Words("파일 끝에 덧붙입니다."),
        (_, "IsDaemon") if on => Remark::Words("답이 끝난 뒤에도 계속 실행됩니다."),
        (_, "BypassSandbox") if on => Remark::Words("샌드박스 밖에서 실행합니다."),
        // It replaces every match, which the request does not say.
        ("edit_file", "Path") => Remark::Words("같은 글이 여러 곳에 있으면 모두 바꿉니다."),
        ("edit_file", "Edits") if value.as_array().is_some_and(|all| all.iter().all(plain)) => {
            Remark::Shown
        }
        ("call_mcp_tool", "Arguments") => Remark::Shown,
        ("run_command", "CommandLine")
        | ("write_file", "Path" | "Content")
        | ("edit_file", "Target" | "Replacement")
        | ("call_mcp_tool", "ServerName" | "ToolName")
            if value.is_string() =>
        {
            Remark::Shown
        }
        _ => Remark::Listed,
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

/// A call of `schedule` goes on after its turn.
pub(super) fn lasting(name: &str, input: &Map<String, Value>) -> Option<String> {
    if name != "schedule" {
        return None;
    }
    let text = |field: &str| {
        input.get(field).map(|value| match value.as_str() {
            Some(text) => text.to_owned(),
            None => value.to_string(),
        })
    };
    let when = text("CronExpression").or_else(|| text("DurationSeconds"));
    let prompt = text("Prompt").unwrap_or_default();
    Some(format!("schedule: {} {prompt}", when.unwrap_or_default()))
}
