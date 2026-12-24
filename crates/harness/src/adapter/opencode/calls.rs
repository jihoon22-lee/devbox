//! The tools of OpenCode that have a form of their own.

use crate::adapter::acp::{Call, Change, Child, Holds, News, Remark, StepState};
use crate::adapter::diff::{Sides, fragment, hunk};
use crate::model::ChatFileChange;
use serde_json::value::RawValue;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// `None` without a field it needs, so that the whole input is shown.
pub(super) fn shape(name: &str, input: &Map<String, Value>) -> Option<Call> {
    let text = |field: &str| input.get(field).and_then(Value::as_str);
    let whole = |diff| Sides {
        diff,
        hidden: false,
    };
    let file = |kind, Sides { diff, hidden }| {
        let path = text("path")?.to_owned();
        Some(Call::Files(vec![Change {
            path,
            kind,
            diff,
            hidden,
        }]))
    };
    match name {
        // With a folder of its own for the command, the tool names it `workdir`.
        "shell" => Some(Call::Command {
            line: text("command")?.into(),
            folder: text("workdir").or_else(|| text("cwd")).map(str::to_owned),
        }),
        "write" => file(ChatFileChange::Write, whole(hunk("", text("content")?))),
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

/// The fields a diff can show.
pub(super) fn holds(field: &str) -> Option<Holds> {
    match field {
        "path" => Some(Holds::Path),
        "content" => Some(Holds::Content),
        "oldString" => Some(Holds::Old),
        "newString" => Some(Holds::New),
        "replaceAll" => Some(Holds::Every),
        _ => None,
    }
}

/// What a card says of an input field. `Shown` is what [`shape`] reads of the value.
pub(super) fn remark(name: &str, field: &str, value: &Value) -> Remark {
    let on = *value == Value::Bool(true);
    match (name, field) {
        (_, "background") if on => Remark::Words("답이 끝난 뒤에도 계속 실행됩니다."),
        (_, "replaceAll") if on => Remark::Words("같은 글이 여러 곳에 있으면 모두 바꿉니다."),
        ("shell", "command" | "workdir")
        | ("write", "path" | "content")
        | ("edit", "path" | "oldString" | "newString")
            if value.is_string() =>
        {
            Remark::Shown
        }
        _ => Remark::Listed,
    }
}

/// `opencode/session/child_update`: what a subagent does, for the conversation at its root.
pub(super) fn child(method: &str, params: &RawValue) -> Option<Child> {
    if method != "opencode/session/child_update" {
        return None;
    }
    let mut fields: BTreeMap<String, Box<RawValue>> = serde_json::from_str(params.get()).ok()?;
    let update = fields.remove("update");
    let text = |name: &str| {
        let raw = fields.get(name)?;
        serde_json::from_str::<String>(raw.get()).ok()
    };
    let news = match text("type")?.as_str() {
        // A word that is not known does not end it.
        "status" => match text("status")?.as_str() {
            "created" | "running" => News::Runs {
                title: text("title").unwrap_or_default(),
            },
            "completed" | "interrupted" | "failed" => News::Over,
            _ => return None,
        },
        "update" => News::Update(update?),
        _ => return None,
    };
    Some(Child {
        of: text("rootSessionId")?,
        id: text("childSessionId")?,
        news,
    })
}

/// The subagent the `_meta` of a `toolCall` names.
pub(super) fn child_of(meta: Option<&RawValue>) -> Option<String> {
    let meta: Value = serde_json::from_str(meta?.get()).ok()?;
    let id = meta.get("opencode/child-session")?.get("id")?;
    id.as_str().map(str::to_owned)
}
