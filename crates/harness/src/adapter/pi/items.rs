//! What Pi says about a finished tool call.

use crate::adapter::rpc::items::ToolResult;
use crate::adapter::rpc::wire::odd;
use crate::adapter::{Event, Open, Step};
use crate::model::text::{clean, patch};
use crate::model::{ChatFileChange, ChatItemBody, ChatOutput};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;

/// Pi reports one name even for a failed call with no server metadata.
pub(super) fn delegation(step: &mut Step, open: &Open) {
    for event in &mut step.events {
        if let Event::Item(item) = event
            && let ChatItemBody::Tool { name, server, .. } = &mut item.body
            && let Some((prefix, tool)) =
                name.strip_prefix("mcp__").and_then(|s| s.split_once("__"))
            && let Some(known) = crate::delegate::own_tool(Some(prefix), tool, open)
        {
            *server = Some(prefix.into());
            *name = known.into();
        }
    }
}

/// `structuredContent` of a command.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Ran {
    #[serde(deserialize_with = "odd")]
    output: Option<String>,
    #[serde(deserialize_with = "odd")]
    exit_code: Option<i32>,
    #[serde(deserialize_with = "odd")]
    truncated: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Details {
    #[serde(deserialize_with = "odd")]
    truncation: Truncation,
    #[serde(deserialize_with = "odd")]
    patch: String,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Truncation {
    #[serde(deserialize_with = "odd")]
    total_bytes: u64,
}

fn read<T: DeserializeOwned + Default>(raw: Option<&RawValue>) -> T {
    let object = raw.map(RawValue::get).filter(|raw| raw.starts_with('{'));
    object
        .and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_default()
}

fn output(text: &str, left_out: u64) -> ChatOutput {
    ChatOutput {
        text: clean(text),
        left_out,
    }
}

/// Pi's `Fill`.
pub(super) fn fill(body: &mut ChatItemBody, result: &ToolResult) {
    let details = || read::<Details>(result.details.as_deref());
    match body {
        ChatItemBody::Command {
            output: shown,
            exit_code,
            ..
        } => {
            let ran: Ran = read(result.structured_content.as_deref());
            // A command that ran out of time has only the text of its result.
            let Some(said) = ran.output else {
                *shown = output(&result.text, 0);
                return;
            };
            let total = if ran.truncated {
                details().truncation.total_bytes
            } else {
                0
            };
            *shown = output(&said, total.saturating_sub(said.len() as u64));
            *exit_code = ran.exit_code;
        }
        // A written file keeps what it was started with.
        ChatItemBody::Files { files, .. } => {
            for file in files
                .iter_mut()
                .filter(|f| f.change == ChatFileChange::Edit)
            {
                let said = details().patch;
                if let Some(at) = said.find("@@") {
                    file.diff = patch(&said[at..]);
                }
            }
        }
        ChatItemBody::Tool { output: shown, .. } => *shown = output(&result.text, 0),
        _ => {}
    }
}
