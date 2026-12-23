//! What each request puts on its card, and whether that is all of it.

use super::{Reply, Shape, Slot};
use crate::adapter::codex::items::whole;
use crate::model::text::visible;
use crate::model::{
    ChatAsk, ChatChoice, ChatField, ChatFile, ChatFileChange, ChatItemBody, FieldKind, FieldOption,
    ItemStatus, PermissionAction,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// The changes of an open file item as a request shows them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(in crate::adapter::codex) struct Changes {
    pub(super) files: Vec<ChatFile>,
    /// Nothing of them was missing, cut or unknown.
    pub(in crate::adapter::codex) whole: bool,
}

pub(super) struct Card {
    pub(super) about: Option<String>,
    pub(super) ask: ChatAsk,
    pub(super) answers: Vec<ChatChoice>,
    pub(super) complete: bool,
    pub(super) reply: Reply,
}

pub(in crate::adapter::codex) fn shown_changes(list: &Value) -> Changes {
    let Some(list) = list.as_array() else {
        return Changes::default();
    };
    let mut known = !list.is_empty();
    let mut files = Vec::new();
    for change in list {
        let (Some(path), Some(diff), Some(kind)) = (
            change["path"].as_str(),
            change["diff"].as_str(),
            change["kind"]["type"].as_str(),
        ) else {
            known = false;
            continue;
        };
        let diff = visible(diff);
        let moved = &change["kind"]["move_path"];
        let (change, diff) = match kind {
            "add" => (ChatFileChange::Add, whole(&diff, '+')),
            "delete" => (ChatFileChange::Delete, whole(&diff, '-')),
            _ => {
                known &= kind == "update" && (moved.is_null() || moved.is_string());
                let change = match moved.as_str() {
                    Some(to) => ChatFileChange::Move { to: visible(to) },
                    None => ChatFileChange::Edit,
                };
                (change, diff)
            }
        };
        files.push(ChatFile {
            path: visible(path),
            change,
            diff,
            left_out: 0,
        });
    }
    let asked = ChatItemBody::Files {
        files,
        more: 0,
        status: ItemStatus::Running,
    };
    let mut bounded = asked.clone();
    bounded.bound();
    let fits = bounded == asked;
    let ChatItemBody::Files { files, .. } = bounded else {
        return Changes::default();
    };
    Changes {
        files,
        whole: known && fits,
    }
}

/// A text that may be left out. `Err` for something else in its place.
pub(super) fn optional(value: &Value) -> Result<Option<String>, ()> {
    match value {
        Value::Null => Ok(None),
        Value::String(text) => Ok(Some(visible(text))),
        _ => Err(()),
    }
}

fn indented(value: &Value) -> String {
    visible(&format!("{value:#}"))
}

/// Whether it runs on this machine: a card says nothing of another environment.
fn here(environment: &Value) -> bool {
    environment.is_null() || environment == "local"
}

pub(super) fn command(params: &Value, about: Option<String>) -> Card {
    let command = params["command"].as_str().filter(|text| !text.is_empty());
    let folder = optional(&params["cwd"]);
    let reason = optional(&params["reason"]);
    let network = &params["networkApprovalContext"];
    let host = network["protocol"].as_str().zip(network["host"].as_str());
    let kind = &params["kind"];
    let complete = command.is_some()
        && (kind.is_null() || kind == "command")
        && here(&params["environmentId"])
        && matches!(&folder, Ok(Some(folder)) if !folder.is_empty())
        && reason.is_ok()
        && (network.is_null() || host.is_some())
        // Experimental: what an approval would grant on top of the command.
        && params["additionalPermissions"].is_null();
    let mut subject = visible(command.unwrap_or_default());
    if let Some((protocol, host)) = host {
        subject = visible(&format!("{protocol} {host}\n")) + &subject;
    }
    let decisions = &params["availableDecisions"];
    let offered = |word: &str| {
        decisions.is_null()
            || decisions
                .as_array()
                .is_some_and(|list| list.iter().any(|one| one == word))
    };
    let mut answers = Vec::new();
    if offered("accept") {
        answers.push(ChatChoice::AllowOnce);
    }
    // What it covers for a network request was never tried.
    if offered("acceptForSession") && network.is_null() {
        answers.push(ChatChoice::AllowChat);
    }
    answers.extend([ChatChoice::Refuse, ChatChoice::RefuseAndStop]);
    let action = if network.is_null() {
        PermissionAction::Command
    } else {
        PermissionAction::Access
    };
    Card {
        about,
        ask: ChatAsk::Permission {
            action,
            subject,
            folder: folder.unwrap_or_default(),
            files: Vec::new(),
            reason: reason.unwrap_or_default(),
        },
        answers,
        complete,
        reply: Reply::Command,
    }
}

pub(super) fn access(params: &Value) -> Card {
    let permissions = &params["permissions"];
    let folder = optional(&params["cwd"]);
    let reason = optional(&params["reason"]);
    let complete = permissions.is_object()
        && here(&params["environmentId"])
        && matches!(&folder, Ok(Some(folder)) if !folder.is_empty())
        && reason.is_ok();
    Card {
        about: None,
        ask: ChatAsk::Permission {
            action: PermissionAction::Access,
            subject: indented(permissions),
            folder: folder.unwrap_or_default(),
            files: Vec::new(),
            reason: reason.unwrap_or_default(),
        },
        answers: vec![ChatChoice::AllowOnce, ChatChoice::Refuse],
        complete,
        reply: Reply::Permissions(permissions.to_string()),
    }
}

/// A question without fields that can be confirmed or refused.
fn confirm(asker: Option<String>, text: String, complete: bool, reply: Reply) -> Card {
    Card {
        about: None,
        ask: ChatAsk::Question {
            asker,
            text,
            fields: Vec::new(),
        },
        answers: vec![ChatChoice::Accept, ChatChoice::Refuse],
        complete,
        reply,
    }
}

fn form_card(
    asker: Option<String>,
    text: String,
    complete: bool,
    fields: Vec<ChatField>,
    slots: Vec<Slot>,
) -> Card {
    if fields.is_empty() {
        return confirm(asker, text, complete, Reply::Form(slots));
    }
    Card {
        about: None,
        ask: ChatAsk::Question {
            asker,
            text,
            fields,
        },
        answers: vec![ChatChoice::Refuse],
        complete,
        reply: Reply::Form(slots),
    }
}

pub(super) fn elicitation(params: &Value) -> Card {
    let server = params["serverName"]
        .as_str()
        .filter(|name| !name.is_empty());
    let said = params["message"].as_str();
    let mode = params["mode"].as_str();
    let meta = &params["_meta"];
    let kind = &meta["codex_approval_kind"];
    if !kind.is_null() {
        let tool = meta["tool_name"].as_str();
        let arguments = meta.get("tool_params");
        let asks = &params["requestedSchema"]["properties"];
        let complete = kind == "mcp_tool_call"
            && mode == Some("form")
            && server.is_some()
            && said.is_some()
            && tool.is_some()
            && arguments.is_some()
            && asks.as_object().is_some_and(Map::is_empty);
        let mut subject = visible(&format!(
            "{} · {}",
            server.unwrap_or_default(),
            tool.unwrap_or_default()
        ));
        if let Some(arguments) = arguments {
            subject.push('\n');
            subject.push_str(&indented(arguments));
        }
        return Card {
            about: None,
            ask: ChatAsk::Permission {
                action: PermissionAction::Tool,
                subject,
                folder: None,
                files: Vec::new(),
                reason: said.map(visible),
            },
            answers: vec![ChatChoice::AllowOnce, ChatChoice::Refuse],
            complete,
            reply: Reply::Tool,
        };
    }
    let text = visible(said.unwrap_or_default());
    // Never `None`: that would say Codex itself asks.
    let asker = Some(visible(server.unwrap_or_default()));
    let named = server.is_some() && said.is_some();
    match mode {
        Some("form") => match form(&params["requestedSchema"]) {
            Some((fields, slots)) => form_card(asker, text, named, fields, slots),
            None => confirm(asker, text, false, Reply::Form(Vec::new())),
        },
        Some("url") => {
            let url = params["url"].as_str().filter(|url| !url.is_empty());
            // First, so that no line of the server's own text can pass for it.
            let text = format!("주소: {}\n{text}", visible(url.unwrap_or_default()));
            confirm(asker, text, named && url.is_some(), Reply::Url)
        }
        _ => confirm(asker, text, false, Reply::Unknown),
    }
}

/// The options of `values`, labelled by `labels` where there is one.
fn listed(values: &Value, labels: &Value) -> Option<Vec<FieldOption>> {
    let values = values.as_array()?.iter().enumerate();
    values
        .map(|(at, value)| {
            let value = value.as_str()?;
            Some(FieldOption {
                label: visible(labels[at].as_str().unwrap_or(value)),
                value: value.to_owned(),
                description: None,
            })
        })
        .collect()
}

/// The options of a list of `{const, title}`.
fn titled(list: &Value) -> Option<Vec<FieldOption>> {
    let list = list.as_array()?.iter();
    list.map(|one| {
        let value = one["const"].as_str()?;
        Some(FieldOption {
            label: visible(one["title"].as_str().unwrap_or(value)),
            value: value.to_owned(),
            description: None,
        })
    })
    .collect()
}

fn yes_or_no() -> Vec<FieldOption> {
    [("true", "예"), ("false", "아니요")]
        .into_iter()
        .map(|(value, label)| FieldOption {
            value: value.into(),
            label: label.into(),
            description: None,
        })
        .collect()
}

fn field(name: &str, property: &Value) -> Option<(ChatField, Shape)> {
    let (kind, shape, options) = match property["type"].as_str()? {
        "string" if !property["enum"].is_null() => {
            let options = listed(&property["enum"], &property["enumNames"])?;
            (FieldKind::One, Shape::Text, options)
        }
        "string" if !property["oneOf"].is_null() => {
            (FieldKind::One, Shape::Text, titled(&property["oneOf"])?)
        }
        "string" if property["format"] == "date" => (FieldKind::Date, Shape::Text, Vec::new()),
        "string" => (FieldKind::Text, Shape::Text, Vec::new()),
        "number" | "integer" => (FieldKind::Number, Shape::Number, Vec::new()),
        "boolean" => (FieldKind::One, Shape::Flag, yes_or_no()),
        "array" => {
            let items = &property["items"];
            let options = if items["enum"].is_null() {
                titled(&items["anyOf"])?
            } else {
                listed(&items["enum"], &Value::Null)?
            };
            (FieldKind::Many, Shape::Many, options)
        }
        _ => return None,
    };
    let text = |value: &Value| match value {
        Value::String(text) => Some(text.clone()),
        Value::Bool(_) | Value::Number(_) => Some(value.to_string()),
        _ => None,
    };
    let preset = match &property["default"] {
        Value::Array(many) => many.iter().filter_map(text).collect(),
        one => text(one).into_iter().collect(),
    };
    let title = property["title"].as_str().filter(|title| !title.is_empty());
    let mut label = title.unwrap_or(name).to_owned();
    if let Some(description) = property["description"].as_str() {
        label.push('\n');
        label.push_str(description);
    }
    let field = ChatField {
        name: name.to_owned(),
        label: visible(&label),
        kind,
        options,
        preset,
        ..ChatField::default()
    };
    Some((field, shape))
}

/// `None` when a part of the form cannot be read.
fn form(schema: &Value) -> Option<(Vec<ChatField>, Vec<Slot>)> {
    let required = match &schema["required"] {
        Value::Null => Vec::new(),
        list => list.as_array()?.clone(),
    };
    let mut fields = Vec::new();
    let mut slots = Vec::new();
    for (name, property) in schema["properties"].as_object()? {
        let (mut field, shape) = field(name, property)?;
        field.required = required.iter().any(|one| one == name.as_str());
        slots.push(Slot {
            name: name.clone(),
            shape,
            blank: field.options.iter().any(|option| option.value.is_empty()),
        });
        fields.push(field);
    }
    Some((fields, slots))
}

fn question(asked: &Value) -> Option<ChatField> {
    let options = match &asked["options"] {
        Value::Null => Vec::new(),
        list => list
            .as_array()?
            .iter()
            .map(|option| {
                let label = option["label"].as_str()?;
                Some(FieldOption {
                    label: visible(label),
                    value: label.to_owned(),
                    description: optional(&option["description"]).ok()?,
                })
            })
            .collect::<Option<Vec<_>>>()?,
    };
    let kind = if options.is_empty() {
        FieldKind::Text
    } else {
        FieldKind::One
    };
    let mut label = asked["question"].as_str()?.to_owned();
    match &asked["header"] {
        Value::Null => {}
        Value::String(header) if header.is_empty() => {}
        Value::String(header) => label = format!("{header}\n{label}"),
        _ => return None,
    }
    Some(ChatField {
        name: asked["id"].as_str()?.to_owned(),
        label: visible(&label),
        kind,
        other: kind == FieldKind::One && asked["isOther"] == true,
        secret: asked["isSecret"] == true,
        options,
        ..ChatField::default()
    })
}

pub(super) fn questions(params: &Value) -> Card {
    let asked = params["questions"].as_array();
    let fields: Option<Vec<ChatField>> = asked.and_then(|list| list.iter().map(question).collect());
    // An answer goes back by the question's id, so two may not share one.
    let fields = fields.filter(|fields| {
        let names: BTreeSet<&str> = fields.iter().map(|field| field.name.as_str()).collect();
        !fields.is_empty() && names.len() == fields.len()
    });
    let complete = fields.is_some();
    let fields = fields.unwrap_or_default();
    let names = fields.iter().map(|field| field.name.clone()).collect();
    Card {
        about: None,
        ask: ChatAsk::Question {
            asker: None,
            text: String::new(),
            fields,
        },
        answers: vec![ChatChoice::Refuse],
        complete,
        reply: Reply::Questions(names),
    }
}
