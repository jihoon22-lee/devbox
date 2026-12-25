//! What an approval can be answered with, as the tool offers it.

use super::wire::{Fields, MAX_REQUEST_ID, field, read};
use crate::model::text::visible;
use crate::model::{FieldAnswer, MAX_OWN, OPTION, ToolOption};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::collections::HashMap;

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

impl Options {
    pub fn read(params: &Fields) -> Self {
        let given: Vec<Box<RawValue>> = field(params, "options").unwrap_or_default();
        let fits = given.len() <= MAX_OWN;
        let mut counts = HashMap::new();
        let mut rejects = Vec::new();
        let mut allow = Vec::new();
        let mut own = Vec::new();
        for raw in &given {
            let Some(option) = read::<Fields>(raw) else {
                continue;
            };
            let id = field::<String>(&option, "optionId").filter(|id| id.len() <= MAX_REQUEST_ID);
            let kind = field::<String>(&option, "kind").unwrap_or_default();
            if let Some(id) = &id {
                *counts.entry(id.clone()).or_insert(0usize) += 1;
                if kind == "reject_once" {
                    rejects.push(id.clone());
                }
            }
            // Even an option we cannot show may share the id of a refusal.
            if !fits {
                continue;
            }
            if kind == "allow_once" {
                allow.push(id.clone());
            }
            if let (Some(id), Some(name)) = (id, field::<String>(&option, "name"))
                && !name.trim().is_empty()
            {
                let refuses = matches!(kind.as_str(), "reject_once" | "reject_always");
                own.push((Own { id, refuses }, visible(&name)));
            }
        }
        let unique = |id: &String| counts.get(id) == Some(&1);
        let complete = !own.is_empty()
            && own.len() == given.len()
            && own.iter().all(|(option, _)| unique(&option.id));
        Self {
            allow: allow.into_iter().map(|id| id.filter(unique)).collect(),
            reject: rejects.into_iter().find(unique),
            own: complete.then_some(own),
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

#[test]
fn review_large_lists_keep_only_an_unambiguous_refusal() {
    use serde_json::json;
    for kind in ["unknown", "allow_once"] {
        let mut options: Vec<_> = (0..500)
            .map(|i| json!({"optionId":i.to_string(),"kind":kind,"name":"More"}))
            .collect();
        options.push(json!({"optionId":"n","kind":"reject_once","name":"No"}));
        let read = |options: &[_]| {
            Options::read(&serde_json::from_value(json!({"options":options})).expect("options"))
        };
        let large = read(&options);
        assert!(large.own.is_none());
        assert!(large.allow.is_empty());
        assert_eq!(large.reject.as_deref(), Some("n"));
        options.push(json!({"optionId":"n","name":"Other"}));
        assert!(read(&options).reject.is_none());
    }
}
