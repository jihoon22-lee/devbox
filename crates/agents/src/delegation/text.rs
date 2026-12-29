//! Only names chosen for delegation, tool names and fixed explanations reach the parent.
use super::{
    PairPlace, RUNNING, Recheck, STARTS,
    seats::{self, No},
    settings,
    store::delegation,
};
use crate::{
    AgentsService,
    chat::store::{self as chats, ReadChat},
    profile,
};
use devbox_harness::{adapter::Family, delegate::TOOLS, rights::Rights};
use rusqlite::Transaction;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(super) const NOT_STARTED: &str =
    "The task could not be started: Devbox could not complete the request. Nothing was started.";
pub(crate) const OFF: &str =
    "Delegation is switched off for this conversation. Do not try again; tell the user.";
pub(crate) const UNREADABLE: &str = "The call could not be read.";
pub(crate) const STOPPED: &str = "The user stopped this conversation. Nothing was done.";
pub(crate) const NO_TURN: &str = "This conversation has no open turn. Nothing was done.";
pub(crate) const TERMINAL: &str =
    "The user continues this one in the terminal. You cannot instruct or stop it.";

pub(crate) fn agent(family: Option<Family>) -> &'static str {
    match family {
        Some(Family::Codex) => "Codex",
        Some(Family::Claude) => "Claude Code",
        Some(Family::OpenCode) => "OpenCode",
        Some(Family::Antigravity) => "Antigravity",
        Some(Family::Pi) => "Pi",
        Some(Family::Omp) => "omp",
        Some(Family::Synthetic) => "Synthetic",
        _ => "Agent",
    }
}

pub(crate) fn started(number: u32, name: &str, agent: &str) -> String {
    format!("Started child-{number} in \"{name}\" ({agent}). It is preparing. Call child_status.")
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Args {
    pub target: String,
    pub child: String,
    pub instruction: String,
}

pub(crate) fn number(child: &str) -> Option<u32> {
    let n = child.strip_prefix("child-")?.parse::<u32>().ok()?;
    (n != 0 && format!("child-{n}") == child).then_some(n)
}

fn echo(name: &str) -> &str {
    &name[..name.floor_char_boundary(200)]
}

pub(crate) fn parse(name: &str, arguments: &str) -> Result<Args, String> {
    let tool = TOOLS
        .iter()
        .find(|t| t.name == name)
        .ok_or_else(|| "Unknown tool.".to_owned())?;
    let fields: BTreeMap<String, serde::de::IgnoredAny> =
        serde_json::from_str(arguments).map_err(|_| UNREADABLE.to_owned())?;
    if let Some(extra) = fields.keys().find(|f| !tool.fields.contains(&f.as_str())) {
        let extra = echo(extra);
        return Err(format!("Unknown field \"{extra}\"."));
    }
    if let Some(missing) = tool.fields.iter().find(|&&f| !fields.contains_key(f)) {
        return Err(format!("Missing field \"{missing}\"."));
    }
    serde_json::from_str(arguments).map_err(|_| UNREADABLE.into())
}

pub(crate) fn refused(
    tx: &Transaction<'_>,
    parent: &str,
    no: &No,
    args: &Args,
    name: &str,
) -> rusqlite::Result<String> {
    let child = echo(&args.child);
    let name = echo(name);
    let outcome = if child.is_empty() {
        "Nothing was started."
    } else {
        "Nothing was sent."
    };
    let reply: String = match no {
        No::Off | No::Child => OFF.into(),
        No::Version => "Devbox could not confirm the version of this tool. Nothing was done. Do not try again; tell the user.".into(),
        No::Stopping => STOPPED.into(),
        No::NoTurn => NO_TURN.into(),
        No::UnknownTarget => format!("There is no target \"{}\". Call list_targets.", echo(&args.target)),
        No::UnknownChild => format!("There is no child \"{child}\" in this conversation."),
        No::ChildSettings => format!("The tool settings in the folder of {child} changed. Only the user can instruct it now."),
        No::ChildFolder => format!("The work folder of {child} changed. The user must restore the original folder or start a new task. Nothing was sent."),
        No::ChildModel => format!("The model or effort of {child} changed. The user must restore the settings or confirm the target again in Devbox. Nothing was sent."),
        No::NotResting => format!("{child} has not stopped yet. Wait with child_status or stop it first."),
        No::InTerminal => TERMINAL.into(),
        No::Confirm(why) => {
            let reason = match why {
                Recheck::Profile => "the profile changed",
                Recheck::Folder => "the folder is another one now",
                Recheck::Settings => "the tool settings in its folder changed",
                Recheck::Project => "the project or its base branch cannot be used",
                Recheck::Permission => "its permission cannot be used now",
            };
            format!("The user has to confirm \"{name}\" again in Devbox before it can be used: {reason}. {outcome}")
        }
        No::Permission => format!("\"{name}\" may do more than this conversation may now. {outcome}"),
        No::Shared(task) => {
            use rusqlite::OptionalExtension;
            let sql = "SELECT number FROM agents_children WHERE parent=?1 AND task=?2 AND state='bound'";
            let who = if task.id == parent {
                "This conversation".into()
            } else {
                tx.query_row(sql, [parent, &task.id], |r| Ok(format!("child-{}", r.get::<_,u32>(0)?)))
                .optional()?.unwrap_or_else(||"Another task of the user".into())
            };
            format!("{who} is working in that folder and the user has not allowed both to change it. {outcome}")
        }
        No::Used => format!("All {STARTS} starts of this conversation are used. Give further work to an existing child with send_child."),
        No::Busy => format!("{RUNNING} children are running. Wait with child_status until one stops, then try again."),
        No::Failed(reason) => reason.clone(),
    };
    Ok(reply)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct List {
    targets: Vec<Target>,
    starts_left: u32,
    running: usize,
    running_limit: u32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    off: bool,
}

#[derive(Serialize)]
struct Target {
    target: String,
    name: String,
    agent: &'static str,
    may: String,
    #[serde(rename = "where")]
    place: String,
    available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    why: Option<&'static str>,
}

pub(crate) async fn list(svc: &AgentsService, parent: String) -> Option<String> {
    let (mut list, pairs, folder, step) = svc
        .db
        .read(move |tx| {
            let row = delegation(tx, &parent)?;
            let mut list = List {
                targets: vec![],
                starts_left: STARTS,
                running: 0,
                running_limit: RUNNING,
                off: true,
            };
            let mut pairs = vec![];
            if let Some(row) = row {
                let used = match super::ends::preview(tx, &parent, Some(&row.line))? {
                    Ok(Some(used)) => used,
                    Ok(None) => tx.query_row(
                        "SELECT used FROM agents_lines WHERE line=?1",
                        [&row.line],
                        |r| r.get(0),
                    )?,
                    Err(_) => return Err(rusqlite::Error::QueryReturnedNoRows),
                };
                list.starts_left = STARTS.saturating_sub(used);
                list.running = seats::running(tx, &row.line, None)?.len();
                if row.enabled {
                    list.off = false;
                    pairs = row.stored.pairs;
                }
            }
            let ReadChat::Found(chat) = chats::read(tx, &parent)? else {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            };
            Ok((
                list,
                pairs,
                chat.record.folder.clone(),
                seats::parent_step(&chat.record),
            ))
        })
        .await
        .ok()?;
    for stored in pairs {
        let pair = &stored.pair;
        let family =
            profile::resolve(&svc.profiles, &pair.profile).and_then(|p| profile::chat_family(&p));
        let choice = settings::permission_text(svc, &stored);
        let why = if svc.recheck(&stored).await.is_some() || choice.is_none() {
            Some("the user has to confirm it again in Devbox")
        } else if step.is_none_or(|step| pair.step > pair.cap.min(step)) {
            Some("it may do more than this conversation may now")
        } else {
            None
        };
        let step = match pair.step {
            Rights::Reads => "Delegation level: read only",
            Rights::Edits => "Delegation level: folder edits",
            Rights::All => "Delegation level: full access",
        };
        let place = match &pair.place {
            PairPlace::Folder { .. } if folder == stored.seen.folder => {
                "this conversation's folder, as it is now".into()
            }
            PairPlace::Folder { .. } => "another folder the user chose".into(),
            PairPlace::Project { base_branch, .. } => format!(
                "a new copy of the project from branch {base_branch}; uncommitted changes are not in it"
            ),
        };
        list.targets.push(Target {
            target: pair.id.clone(),
            name: pair.name.clone(),
            agent: agent(family),
            may: choice.map_or_else(
                || step.to_owned(),
                |(label, note)| format!("{label} — {note} ({step})"),
            ),
            place,
            available: why.is_none(),
            why,
        });
    }
    serde_json::to_string(&list).ok()
}

pub(crate) fn start_failure(error: &crate::AgentsError) -> String {
    use crate::AgentsError::*;
    let reason = match error {
        FolderInvalid { .. } => "Devbox could not open the folder",
        FolderPrivate { .. } => "the folder is reserved for Devbox",
        ProjectNotFound { .. } => "the project is no longer available",
        ProfileNotFound { .. } | ChatUnsupported { .. } => "the profile is unavailable",
        NotRepo | NoBaseBranch | BaseNotCheckedOut { .. } => "the base branch is unavailable",
        SettingUnknown { .. } => "the tool cannot use the chosen settings",
        _ => "Devbox could not complete the request",
    };
    format!("The task could not be started: {reason}. Nothing was started.")
}
