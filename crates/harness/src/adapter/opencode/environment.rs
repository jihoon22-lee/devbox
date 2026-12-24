//! The variables OpenCode is started with.

use super::denials::{AGENTS, Denials};
use super::own::{self, Object, object, says_what_is_asked};
use super::{ASK, CONTENT, DISABLE_PROJECT, PROJECT_DISABLE, SYSTEM, overrides, system_decides};
use crate::adapter::checkout::is_file;
use crate::adapter::{FolderSettings, Open, Place};
use serde_json::json;
use serde_json::value::{RawValue, to_raw_value};
use std::io::{self, ErrorKind};
use std::path::Path;

/// Everything but reading and searching is asked, then what `forbidden` says. The last rule that
/// matches wins.
fn rules(forbidden: &[&[serde_json::Value]]) -> serde_json::Value {
    let rule = |action: &str, resource: &str, effect: &str| json!({"action": action, "resource": resource, "effect": effect});
    let mut rules = vec![
        rule("*", "*", "ask"),
        rule("read", "*", "allow"),
        rule("grep", "*", "allow"),
        rule("glob", "*", "allow"),
        rule("question", "*", "allow"),
        rule("todowrite", "*", "allow"),
        rule("read", "*.env", "ask"),
        rule("read", "*.env.*", "ask"),
    ];
    rules.extend(forbidden.concat());
    rules.into()
}

/// Asked even where a saved "always" or an agent of the user allows it. The name is experimental,
/// so the rules stand beside it.
fn policies() -> [serde_json::Value; 6] {
    [
        ("*", "deny"),
        ("read:*", "allow"),
        ("grep:*", "allow"),
        ("glob:*", "allow"),
        ("question:*", "allow"),
        ("todowrite:*", "allow"),
    ]
    .map(|(resource, effect)| {
        json!({"action": "experimental.tool.auto", "resource": resource, "effect": effect})
    })
}

/// What the variable and the user's files forbid. With `strict` a file that cannot be read is an
/// error: what it forbids is not known.
fn denials(place: &Place<'_>, open: &Open, content: &Object, strict: bool) -> io::Result<Denials> {
    let mut denials = Denials::default();
    denials.add(content);
    for file in own::files(place, open, true) {
        match own::read(&file) {
            Ok(Some(config)) => denials.add(&config),
            Ok(None) => {}
            Err(_) if !strict => {}
            Err(_) => return Err(cannot_hold()),
        }
    }
    Ok(denials)
}

fn cannot_hold() -> io::Error {
    io::Error::new(
        ErrorKind::InvalidInput,
        "OpenCode cannot be held to what was asked for",
    )
}

pub fn environment(place: &Place<'_>, open: &Open) -> io::Result<Vec<(&'static str, String)>> {
    environment_in(Path::new(SYSTEM), place, open)
}

pub(super) fn environment_in(
    system: &Path,
    place: &Place<'_>,
    open: &Open,
) -> io::Result<Vec<(&'static str, String)>> {
    let permission = open.settings.permission.as_deref();
    let ask = permission == Some(ASK);
    let disable = ask || open.trust == FolderSettings::Without;
    // Any other value would look chosen while nothing is asked.
    if permission.is_some() && !ask
        || disable && overrides(place.command)
        || ask && (open.trust == FolderSettings::Use || system_decides(system))
    {
        return Err(cannot_hold());
    }
    // Without a rule anywhere OpenCode runs everything unasked, which nobody chose.
    let nobody =
        !ask && !place.command.contains(CONTENT) && !says_what_is_asked(system, place, open);
    if !disable && !nobody {
        return Ok(Vec::new());
    }
    let mut content = (place.var)(CONTENT)
        .and_then(|text| object(text.to_str()?))
        .unwrap_or_default();
    if ask || nobody {
        let denials = denials(place, open, &content, ask)?;
        content.insert("permissions".into(), to_raw_value(&rules(&[&denials.all]))?);
        if ask {
            // The old name of `permissions`: what it allows must not stand next to our rules.
            content.remove("permission");
            content.insert("default_agent".into(), to_raw_value("build")?);
            let mut agents = inner(content.get("agents").map(|own| &**own));
            for (name, forbidden) in AGENTS.iter().zip(&denials.agents) {
                // The user's entry goes whole: one field of a wrong type and OpenCode drops the
                // entry, our rules with it.
                let own = json!({"permissions": rules(&[&denials.all, forbidden])});
                agents.insert((*name).into(), to_raw_value(&own)?);
            }
            content.insert("agents".into(), to_raw_value(&agents)?);
            let mut all: Vec<Box<RawValue>> = content
                .get("policies")
                .and_then(|own| serde_json::from_str(own.get()).ok())
                .unwrap_or_default();
            for policy in policies() {
                all.push(to_raw_value(&policy)?);
            }
            content.insert("policies".into(), to_raw_value(&all)?);
        }
    }
    let mut variables = Vec::new();
    if disable {
        variables.push((DISABLE_PROJECT, "1".into()));
        variables.push((PROJECT_DISABLE, "1".into()));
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
