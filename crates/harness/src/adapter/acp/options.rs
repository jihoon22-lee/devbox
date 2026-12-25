//! What an approval can be answered with, as the tool offers it.

use super::wire::{Fields, MAX_REQUEST_ID, field, read};
use crate::model::text::visible;
use crate::model::{FieldAnswer, OPTION, ToolOption};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

/// An option that is sent back when the user picks it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Own {
    pub id: String,
    /// The tool says so itself. An option of a kind nobody knows may allow.
    pub refuses: bool,
}

pub(super) struct Options {
    /// The `optionId` of each option that allows once. `None`: one that cannot be sent back.
    pub allow: Vec<Option<String>>,
    pub reject: Option<String>,
    /// All of them, with the tool's names. `None`: one of them cannot be shown or sent back.
    pub own: Option<Vec<(Own, String)>>,
}

fn kind(option: &Fields) -> String {
    field(option, "kind").unwrap_or_default()
}

/// The id, unless it is too long to keep.
fn id(option: &Fields) -> Option<String> {
    field(option, "optionId").filter(|id: &String| id.len() <= MAX_REQUEST_ID)
}

impl Options {
    pub fn read(params: &Fields) -> Self {
        let given: Vec<Box<RawValue>> = field(params, "options").unwrap_or_default();
        let options: Vec<Fields> = given.iter().filter_map(|option| read(option)).collect();
        let ids = |wanted: &'static str| {
            let matching = options.iter().filter(move |option| kind(option) == wanted);
            matching.map(id)
        };
        let named = |option: &Fields, name: &String| {
            field::<String>(option, "optionId").as_ref() == Some(name)
        };
        // An id that means two things may be taken for either.
        let only = |id: &String| options.iter().filter(|option| named(option, id)).count() == 1;
        let allows = |id: &String| {
            let mut allowing = options.iter().filter(|o| kind(o).starts_with("allow"));
            allowing.any(|option| named(option, id))
        };
        let own = |option: &Fields| {
            let id = id(option).filter(only)?;
            let name: String = field(option, "name")?;
            let refuses = matches!(kind(option).as_str(), "reject_once" | "reject_always");
            (!name.trim().is_empty()).then(|| (Own { id, refuses }, visible(&name)))
        };
        let own: Vec<_> = options.iter().filter_map(own).collect();
        Self {
            allow: ids("allow_once").map(|id| id.filter(only)).collect(),
            reject: ids("reject_once").flatten().find(|id| !allows(id)),
            own: (!own.is_empty() && own.len() == given.len()).then_some(own),
        }
    }
}

/// How the card shows them. An answer names one by its place: only the adapter knows the ids.
pub(super) fn shown(own: &[(Own, String)]) -> Vec<ToolOption> {
    let own = own.iter().enumerate();
    own.map(|(at, (own, name))| ToolOption {
        value: at.to_string(),
        label: name.clone(),
        refuses: own.refuses,
    })
    .collect()
}

/// The option this answer picks.
pub(super) fn picked<'a>(own: &'a [Own], fields: &[FieldAnswer]) -> Option<&'a Own> {
    let [FieldAnswer { name, values }] = fields else {
        return None;
    };
    let [value] = values.as_slice() else {
        return None;
    };
    let mut own = own.iter().enumerate();
    let found = own.find(|(at, _)| name == OPTION && at.to_string() == *value);
    found.map(|(_, own)| own)
}
