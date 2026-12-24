//! The variables OpenCode is started with.

use super::denials::{AGENTS, Rules, is_denial};
use super::own::{self, Object, object, says_what_is_asked};
use super::{
    ASK, CONTENT, DISABLE_PROJECT, PROJECT_DISABLE, SYSTEM, moves_settings, overrides,
    system_decides,
};
use crate::adapter::checkout::is_file;
use crate::adapter::{FolderSettings, Open, Place};
use serde_json::value::{RawValue, to_raw_value};
use serde_json::{Value, json};
use std::io::{self, ErrorKind};
use std::path::Path;

/// Everything but reading and searching is asked, then what `forbidden` says. The last rule that
/// matches wins.
fn rules(forbidden: &[&[Value]]) -> Vec<Value> {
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
    rules
}

/// Asked even where a saved "always" or an agent of the user allows it. The name is experimental,
/// so the rules stand beside it.
fn policies() -> [Value; 6] {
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

/// The rules of the user's files and, last, of the variable. With `strict` a file that cannot be
/// read is an error: what it forbids is not known.
fn users_rules(
    place: &Place<'_>,
    open: &Open,
    content: &Object,
    strict: bool,
) -> io::Result<Rules> {
    let mut rules = Rules::default();
    for file in own::files(place, open, true) {
        match own::read(&file) {
            Ok(Some(config)) => rules.add(&config),
            Ok(None) => {}
            Err(_) if !strict => {}
            Err(_) => return Err(cannot_hold()),
        }
    }
    rules.add(content);
    Ok(rules)
}

/// The rules that leaving the project out drops with the files below home.
fn rules_below_home(place: &Place<'_>) -> Rules {
    let mut dropped = Rules::default();
    for file in own::below_home(place) {
        if let Ok(Some(config)) = own::read(&file) {
            dropped.add(&config);
        }
    }
    dropped
}

fn add_policies(content: &mut Object) -> io::Result<()> {
    let mut all: Vec<Box<RawValue>> = content
        .get("policies")
        .and_then(|own| serde_json::from_str(own.get()).ok())
        .unwrap_or_default();
    for policy in policies() {
        all.push(to_raw_value(&policy)?);
    }
    content.insert("policies".into(), to_raw_value(&all)?);
    Ok(())
}

/// Says `rules` at the top level, behind the variable's own. Those stay, in the new form, which
/// wins over the old one.
fn say_again(content: &mut Object, rules: Vec<Value>) -> io::Result<()> {
    let mut own = Rules::default();
    own.add(content);
    let mut all = own.listed().to_vec();
    all.extend(rules);
    content.remove("permission");
    content.insert("permissions".into(), to_raw_value(&all)?);
    Ok(())
}

/// For a command whose settings are elsewhere. What they forbid or ask is not known, and only a
/// denial cannot lift any of it, so no other rule is given.
fn repeat_denials(content: &mut Object, dropped: &Rules) -> io::Result<()> {
    let denials = |mut rules: Vec<Value>| {
        rules.retain(is_denial);
        rules
    };
    let top = denials(dropped.top());
    if !top.is_empty() {
        say_again(content, top)?;
    }
    for (index, name) in AGENTS.iter().enumerate() {
        let own = denials(dropped.agent(index));
        if dropped.stricter_agent(index) && !own.is_empty() {
            append(content, name, &own)?;
        }
    }
    Ok(())
}

/// The plan agent refuses to edit anything but its plans. Our `*` comes after that and would turn
/// the refusal into a question, so it is said again, then what the user forbade.
fn plan(home: &Path, forbidden: &[Value]) -> io::Result<Vec<Value>> {
    // `json!` would panic on a path that is not UTF-8.
    let plans = home.join(".opencode/plan/*");
    let plans = plans.to_str().ok_or_else(cannot_hold)?;
    let mut rules = vec![
        json!({"action": "edit", "resource": "*", "effect": "deny"}),
        json!({"action": "edit", "resource": plans, "effect": "ask"}),
    ];
    rules.extend(forbidden.iter().filter(|rule| is_denial(rule)).cloned());
    Ok(rules)
}

/// Adds `rules` behind those of the agent's entry. OpenCode puts them behind the files' too.
fn append(content: &mut Object, agent: &str, rules: &[Value]) -> io::Result<()> {
    let mut agents = inner(content.get("agents").map(|own| &**own));
    let mut own = inner(agents.get(agent).map(|own| &**own));
    let mut list: Vec<Box<RawValue>> = own
        .get("permissions")
        .and_then(|list| serde_json::from_str(list.get()).ok())
        .unwrap_or_default();
    for rule in rules {
        list.push(to_raw_value(rule)?);
    }
    own.insert("permissions".into(), to_raw_value(&list)?);
    agents.insert(agent.into(), to_raw_value(&own)?);
    content.insert("agents".into(), to_raw_value(&agents)?);
    Ok(())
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
    // Files the command points at are not looked at here.
    let moved = moves_settings(place.command);
    // Any other value would look chosen while nothing is asked.
    if permission.is_some() && !ask
        || disable && overrides(place.command)
        || ask && (open.trust == FolderSettings::Use || moved || system_decides(system))
    {
        return Err(cannot_hold());
    }
    // Where the settings are elsewhere only the policies are given: they ask without lifting a
    // denial or an `ask` that was not read.
    let elsewhere = !ask && moved && !place.command.contains(CONTENT);
    // Without a rule anywhere OpenCode runs everything unasked, which nobody chose.
    let nobody = !ask
        && !moved
        && !place.command.contains(CONTENT)
        && !says_what_is_asked(system, place, open);
    if !disable && !nobody && !elsewhere {
        return Ok(Vec::new());
    }
    let mut content = (place.var)(CONTENT)
        .and_then(|text| object(text.to_str()?))
        .unwrap_or_default();
    if ask {
        let users = users_rules(place, open, &content, true)?;
        let forbidden = users.top();
        content.insert("permissions".into(), to_raw_value(&rules(&[&forbidden]))?);
        // The old name of `permissions`: what it allows must not stand next to our rules.
        content.remove("permission");
        content.insert("default_agent".into(), to_raw_value("build")?);
        let mut agents = inner(content.get("agents").map(|own| &**own));
        for (index, name) in AGENTS.iter().enumerate() {
            let forbidden = users.agent(index);
            let mut own = rules(&[&forbidden]);
            if *name == "plan" {
                own.extend(plan(place.home, &forbidden)?);
            }
            // The user's entry goes whole: one field of a wrong type and OpenCode drops the
            // entry, our rules with it.
            agents.insert((*name).into(), to_raw_value(&json!({"permissions": own}))?);
        }
        content.insert("agents".into(), to_raw_value(&agents)?);
        add_policies(&mut content)?;
    } else if elsewhere {
        if disable {
            repeat_denials(&mut content, &rules_below_home(place))?;
        }
        add_policies(&mut content)?;
    } else {
        let dropped = disable && rules_below_home(place).stricter();
        if nobody || dropped {
            let users = users_rules(place, open, &content, false)?;
            let top = users.top();
            if nobody {
                content.insert("permissions".into(), to_raw_value(&rules(&[&top]))?);
            } else {
                say_again(&mut content, top)?;
            }
            for (index, name) in AGENTS.iter().enumerate() {
                let mut own = Vec::new();
                if dropped && users.stricter_agent(index) {
                    own = users.agent(index);
                }
                if nobody && *name == "plan" {
                    own.extend(plan(place.home, &users.agent(index))?);
                }
                if !own.is_empty() {
                    append(&mut content, name, &own)?;
                }
            }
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
