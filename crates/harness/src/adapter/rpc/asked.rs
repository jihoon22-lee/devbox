//! What a tool or an extension asks, as its line says it.

use super::items::{ELIDED_ITEMS, ELIDED_KEYS};
use super::wire::Line;
use serde::Deserialize;
use serde_json::{Map, Value};

/// `extension_ui_request`, as far as it is read.
#[derive(Debug, Default, Deserialize)]
#[serde(from = "Map<String, Value>")]
pub struct Asked {
    pub id: String,
    pub method: String,
    pub title: String,
    pub message: String,
    pub placeholder: String,
    pub prefill: Option<String>,
    pub options: Vec<Value>,
    pub timeout: Option<u64>,
    pub notify_type: String,
    /// Said by omp of an approval; an extension may say it too.
    pub approval: bool,
    pub tool_call_id: String,
    /// Of a tool that a command or code called.
    pub parent_tool_call_id: String,
    pub plan_file_path: String,
    /// The dialog a `cancel` takes back.
    pub target_id: String,
    pub option_details: Vec<OptionDetail>,
    pub secret: bool,
    /// Of a `form` of omp.
    pub html: String,
    /// A part of the question was left out, or is there in a shape that cannot be read.
    pub unread: bool,
}

impl Asked {
    pub fn of(line: &Line<'_>) -> Self {
        let mut asked: Self = line.read();
        asked.unread |= line.mended();
        asked
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct OptionDetail {
    pub description: String,
}

/// A field that is not there or is null is not one that could not be read.
impl From<Map<String, Value>> for Asked {
    fn from(mut line: Map<String, Value>) -> Self {
        let mut unread = line.contains_key(ELIDED_KEYS);
        let mut text = |line: &mut Map<String, Value>, name: &str| match line.remove(name) {
            Some(Value::String(text)) => Some(text),
            Some(Value::Null) | None => None,
            Some(_) => {
                unread = true;
                None
            }
        };
        let id = text(&mut line, "id");
        let method = text(&mut line, "method");
        let title = text(&mut line, "title");
        let message = text(&mut line, "message");
        let placeholder = text(&mut line, "placeholder");
        let prefill = text(&mut line, "prefill");
        let notify_type = text(&mut line, "notifyType");
        let tool_call_id = text(&mut line, "toolCallId");
        let parent_tool_call_id = text(&mut line, "parentToolCallId");
        let plan_file_path = text(&mut line, "planFilePath");
        let target_id = text(&mut line, "targetId");
        let html = text(&mut line, "html");
        let mut list = |line: &mut Map<String, Value>, name: &str| match line.remove(name) {
            Some(Value::Array(list)) => list,
            Some(Value::Null) | None => Vec::new(),
            Some(_) => {
                unread = true;
                Vec::new()
            }
        };
        let options = list(&mut line, "options");
        let details = list(&mut line, "optionDetails");
        let last = options.last().and_then(Value::as_str);
        unread |= last.is_some_and(|last| last.ends_with(ELIDED_ITEMS));
        let mut flag = |line: &mut Map<String, Value>, name: &str| match line.remove(name) {
            Some(Value::Bool(flag)) => flag,
            Some(Value::Null) | None => false,
            Some(_) => {
                unread = true;
                false
            }
        };
        let approval = flag(&mut line, "approval");
        let secret = flag(&mut line, "secret");
        let option_details = details
            .into_iter()
            .map(|detail| {
                serde_json::from_value(detail).unwrap_or_else(|_| {
                    unread = true;
                    OptionDetail::default()
                })
            })
            .collect();
        Self {
            id: id.unwrap_or_default(),
            method: method.unwrap_or_default(),
            title: title.unwrap_or_default(),
            message: message.unwrap_or_default(),
            placeholder: placeholder.unwrap_or_default(),
            prefill,
            options,
            timeout: line.get("timeout").and_then(Value::as_u64),
            notify_type: notify_type.unwrap_or_default(),
            approval,
            tool_call_id: tool_call_id.unwrap_or_default(),
            parent_tool_call_id: parent_tool_call_id.unwrap_or_default(),
            plan_file_path: plan_file_path.unwrap_or_default(),
            target_id: target_id.unwrap_or_default(),
            option_details,
            secret,
            html: html.unwrap_or_default(),
            unread,
        }
    }
}
