//! The variables OpenCode is started with.

use super::own::{Object, object, says_what_is_asked};
use super::{ASK, CONTENT, DISABLE_PROJECT, overrides};
use crate::adapter::checkout::is_file;
use crate::adapter::{FolderSettings, Open, Place};
use serde_json::json;
use serde_json::value::{RawValue, to_raw_value};
use std::io::{self, ErrorKind};
use std::path::Path;

/// The agents OpenCode comes with: a rule of one of these wins over a top level one.
const AGENTS: [&str; 4] = ["build", "plan", "general", "explore"];

/// Everything but reading and searching is asked. The last rule that matches wins.
fn rules() -> serde_json::Value {
    let rule = |action: &str, resource: &str, effect: &str| json!({"action": action, "resource": resource, "effect": effect});
    json!([
        rule("*", "*", "ask"),
        rule("read", "*", "allow"),
        rule("grep", "*", "allow"),
        rule("glob", "*", "allow"),
        rule("question", "*", "allow"),
        rule("todowrite", "*", "allow"),
        rule("read", "*.env", "ask"),
        rule("read", "*.env.*", "ask"),
    ])
}

pub fn environment(place: &Place<'_>, open: &Open) -> io::Result<Vec<(&'static str, String)>> {
    let permission = open.settings.permission.as_deref();
    let ask = permission == Some(ASK);
    let disable = ask || open.trust == FolderSettings::Without;
    let overridden = overrides(place.command);
    if (overridden && disable) || (ask && open.trust == FolderSettings::Use) {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "OpenCode cannot be held to what was asked for",
        ));
    }
    // Without a rule anywhere OpenCode runs everything unasked, which nobody chose.
    let nobody = permission.is_none() && !overridden && !says_what_is_asked(place, open);
    if !disable && !nobody {
        return Ok(Vec::new());
    }
    let mut content = (place.var)(CONTENT)
        .and_then(|text| object(text.to_str()?))
        .unwrap_or_default();
    if ask || nobody {
        content.insert("permissions".into(), to_raw_value(&rules())?);
    }
    if ask {
        // The old name of `permissions`: what it allows must not stand next to our rules.
        content.remove("permission");
        content.insert("default_agent".into(), to_raw_value("build")?);
        let mut agents = inner(content.get("agents").map(|own| &**own));
        for name in AGENTS {
            let mut agent = inner(agents.get(name).map(|agent| &**agent));
            agent.remove("permission");
            agent.insert("permissions".into(), to_raw_value(&rules())?);
            agents.insert(name.into(), to_raw_value(&agent)?);
        }
        content.insert("agents".into(), to_raw_value(&agents)?);
    }
    let mut variables = Vec::new();
    if disable {
        variables.push((DISABLE_PROJECT, "1".into()));
        add_instructions(&mut content, place.folder)?;
    }
    variables.push((CONTENT, serde_json::to_string(&content)?));
    Ok(variables)
}

/// The object in `value`, or an empty one.
fn inner(value: Option<&RawValue>) -> Object {
    value
        .and_then(|value| serde_json::from_str(value.get()).ok())
        .unwrap_or_default()
}

/// Leaving the folder's settings out drops its instructions too, so they are named again, the
/// nearest first, after the user's own.
fn add_instructions(content: &mut Object, folder: &Path) -> io::Result<()> {
    for name in ["AGENTS.md", "CLAUDE.md"] {
        let mut found = Vec::new();
        for level in folder.ancestors() {
            let file = level.join(name);
            if is_file(&file)? {
                found.push(to_raw_value(&file)?);
            }
        }
        if found.is_empty() {
            continue;
        }
        let mut all: Vec<Box<RawValue>> = content
            .get("instructions")
            .and_then(|own| serde_json::from_str(own.get()).ok())
            .unwrap_or_default();
        all.append(&mut found);
        content.insert("instructions".into(), to_raw_value(&all)?);
        break;
    }
    Ok(())
}
