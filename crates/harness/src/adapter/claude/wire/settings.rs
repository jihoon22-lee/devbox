//! The answers about the settings, and what tells one folder's settings from another's.

use super::{each, loose};
use crate::model::text::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::value::RawValue;
use std::collections::BTreeMap;

/// Levels of a settings file whose keys are put in order; what is deeper is taken as written.
const MAX_DEPTH: u32 = 64;

#[derive(Deserialize)]
struct RawSettings {
    #[serde(default, deserialize_with = "each")]
    sources: Option<Vec<RawSource>>,
}

#[derive(Deserialize)]
struct RawSource {
    #[serde(default, deserialize_with = "loose")]
    source: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    settings: Option<Box<RawValue>>,
}

/// Tells whether the folder's settings in a `get_settings` answer are those of another one,
/// without keeping anything of them: they hold variables and secrets.
pub(in super::super) fn folder_digest(body: &str) -> String {
    let answer: Option<RawSettings> = serde_json::from_str(body).ok();
    let mut text = String::new();
    for source in answer
        .and_then(|answer| answer.sources)
        .into_iter()
        .flatten()
    {
        let Some(name @ ("projectSettings" | "localSettings")) = source.source.as_deref() else {
            continue;
        };
        text.push_str(name);
        match &source.settings {
            Some(settings) => ordered(settings.get(), MAX_DEPTH, &mut text),
            None => text.push_str("null"),
        }
        text.push('\n');
    }
    sha256_hex(text.as_bytes())
}

/// `json` with the keys of its objects in order: the tool may write the same ones differently.
fn ordered(json: &str, depth: u32, out: &mut String) {
    let Some(depth) = depth.checked_sub(1) else {
        return out.push_str(json);
    };
    if let Ok(object) = serde_json::from_str::<BTreeMap<String, Box<RawValue>>>(json) {
        out.push('{');
        for (key, value) in object {
            out.push_str(&Value::from(key).to_string());
            out.push(':');
            ordered(value.get(), depth, out);
            out.push(',');
        }
        out.push('}');
    } else if let Ok(list) = serde_json::from_str::<Vec<Box<RawValue>>>(json) {
        out.push('[');
        for value in list {
            ordered(value.get(), depth, out);
            out.push(',');
        }
        out.push(']');
    } else {
        out.push_str(json);
    }
}

/// The answer to `get_settings`. Also kept in the adapter's state while it opens.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(in super::super) struct Settings {
    #[serde(default, deserialize_with = "loose")]
    pub applied: Option<Applied>,
    #[serde(default, deserialize_with = "loose")]
    pub effective: Option<Effective>,
    #[serde(default, deserialize_with = "each")]
    pub sources: Option<Vec<Source>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(in super::super) struct Applied {
    #[serde(default, deserialize_with = "loose")]
    pub model: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub effort: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(in super::super) struct Effective {
    #[serde(default, deserialize_with = "loose")]
    pub model: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(in super::super) struct Source {
    #[serde(default, deserialize_with = "loose")]
    pub source: Option<String>,
    #[serde(default, deserialize_with = "loose")]
    pub settings: Option<SourceSettings>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in super::super) struct SourceSettings {
    #[serde(default, deserialize_with = "loose")]
    pub permissions: Option<Permissions>,
    #[serde(default, deserialize_with = "loose")]
    pub use_auto_mode_during_plan: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in super::super) struct Permissions {
    #[serde(default, deserialize_with = "loose")]
    pub default_mode: Option<String>,
}

/// The answer to `set_model`.
#[derive(Default, Deserialize)]
pub(in super::super) struct ModelSet {
    #[serde(default, deserialize_with = "loose")]
    pub model: Option<String>,
}

/// The answer to `set_permission_mode`.
#[derive(Default, Deserialize)]
pub(in super::super) struct ModeSet {
    #[serde(default, deserialize_with = "loose")]
    pub mode: Option<String>,
}

/// What `system` `init` and `status` say of the settings.
#[derive(Deserialize)]
pub(in super::super) struct Changed {
    #[serde(default, deserialize_with = "loose")]
    pub model: Option<String>,
    #[serde(default, rename = "permissionMode", deserialize_with = "loose")]
    pub permission_mode: Option<String>,
}
