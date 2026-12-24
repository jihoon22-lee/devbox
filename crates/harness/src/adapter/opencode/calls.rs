//! The tools of OpenCode that have a form of their own.

use crate::adapter::acp::{Call, Change, StepState};
use crate::adapter::diff::{fragment, hunk};
use crate::model::ChatFileChange;
use serde_json::{Map, Value};

/// `None` without a field it needs, so that the whole input is shown.
pub(super) fn shape(name: &str, input: &Map<String, Value>) -> Option<Call> {
    let text = |field: &str| input.get(field).and_then(Value::as_str);
    let file = |kind, diff| {
        let path = text("path")?.to_owned();
        Some(Call::Files(vec![Change { path, kind, diff }]))
    };
    match name {
        // With a folder of its own for the command, the tool names it `workdir`.
        "shell" => Some(Call::Command {
            line: text("command")?.into(),
            folder: text("workdir").or_else(|| text("cwd")).map(str::to_owned),
        }),
        "write" => file(ChatFileChange::Write, hunk("", text("content")?)),
        "edit" => file(
            ChatFileChange::Edit,
            fragment(text("oldString")?, text("newString")?),
        ),
        "todowrite" => {
            let todos = input.get("todos")?.as_array()?;
            let steps = todos.iter().map(|todo| {
                let status = StepState::of(todo["status"].as_str());
                Some((todo["content"].as_str()?.to_owned(), status))
            });
            steps.collect::<Option<Vec<_>>>().map(Call::Plan)
        }
        _ => None,
    }
}
