//! Which conversation and folder a terminal command is allowed to open.
use super::{
    launch::{ends_elsewhere, place},
    model::ChatRecord,
    to_terminal::TerminalFolderSettings,
};
use crate::{
    AgentsError,
    profile::{Hooks, ToolProfile, chat_family},
    service::Result,
};
use devbox_harness::adapter::{self, Family, FolderSettings, Open};
use sha2::{Digest, Sha256};
use std::path::Path;

impl crate::AgentProfiles {
    pub(crate) fn for_start(items: Vec<ToolProfile>) -> Self {
        let handover_blocked = items
            .iter()
            .filter(|p| blocked(p))
            .map(|p| p.id.clone())
            .collect();
        let terminal_folder_warning = items
            .iter()
            .filter(|p| policy(p, None) == TerminalFolderSettings::Confirm)
            .map(|p| p.id.clone())
            .collect();
        Self {
            items,
            handover_blocked,
            terminal_folder_warning,
        }
    }
}

/// Reuse the conversation checks even for a terminal receiver. In particular,
/// profile arguments must never select an already existing session.
pub(crate) fn blocked(profile: &ToolProfile) -> bool {
    let family = chat_family(profile).unwrap_or(Family::Registered);
    let Some(words) = crate::command_path::plain_words(&profile.command) else {
        return true;
    };
    let redirects = |args: &[String]| {
        args.iter().skip(1).any(|word| {
            let option = word.split('=').next().unwrap_or_default();
            matches!(
                option,
                "--resume"
                    | "--continue"
                    | "--conversation"
                    | "--session"
                    | "--session-id"
                    | "--fork-session"
                    | "--fork"
                    | "--from-pr"
                    | "--resume-session"
                    | "--cd"
                    | "--cwd"
                    | "--directory"
                    | "--workdir"
                    | "--worktree"
                    | "--project-dir"
                    | "--folder"
                    | "--workspace"
                    | "--workspace-dir"
            ) || matches!(
                family,
                Family::Claude
                    | Family::Pi
                    | Family::Omp
                    | Family::Antigravity
                    | Family::OpenCode
                    | Family::Registered
            ) && matches!(option, "-c" | "-r")
                || family == Family::OpenCode && option.starts_with("-s")
                || family == Family::Codex && matches!(option, "resume" | "fork")
        })
    };
    ends_elsewhere(family, &profile.command)
        || super::command::action(family, &profile.command)
        || redirects(&words)
        || profile.acp.as_deref().is_some_and(redirects)
}

pub(crate) fn profile_hash(profile: &ToolProfile) -> String {
    let text = serde_json::to_vec(profile).expect("serializable profile");
    format!("{:x}", Sha256::digest(text))
}

pub(super) fn asks(record: &ChatRecord) -> bool {
    record.tool == "opencode"
        && [
            record
                .carried
                .as_ref()
                .and_then(|s| s.permission.as_deref()),
            record
                .reported
                .permission
                .as_ref()
                .and_then(|p| p.value.as_deref()),
            record.opening.permission.as_deref(),
        ]
        .contains(&Some(adapter::opencode::ASK))
}

pub(crate) fn policy(profile: &ToolProfile, record: Option<&ChatRecord>) -> TerminalFolderSettings {
    use TerminalFolderSettings::*;
    if profile.hooks != Hooks::Omp
        && record.is_some_and(|r| {
            !asks(r)
                && r.trust
                    .as_ref()
                    .is_some_and(|t| t.settings == FolderSettings::Use)
        })
    {
        return Allow;
    }
    match profile.hooks {
        Hooks::Claude if !profile.command.contains("--setting-sources") => Exclude,
        Hooks::Opencode
            if !profile.command.contains("--server")
                && adapter::opencode::can_exclude(&profile.command) =>
        {
            Exclude
        }
        _ => Confirm,
    }
}

/// Apply the adapter's exclusion to the server check as well as the final launch.
pub(crate) fn configure(
    profile: &ToolProfile,
    record: Option<&ChatRecord>,
    folder: &Path,
    home: &Path,
    command: &mut String,
) -> Result<Vec<(&'static str, String)>> {
    if policy(profile, record) != TerminalFolderSettings::Exclude {
        return Ok(vec![]);
    }
    if profile.hooks == Hooks::Claude {
        command.push_str(" --setting-sources=user");
        return Ok(vec![]);
    }
    let mut open = Open {
        folder: folder.to_owned(),
        trust: FolderSettings::Without,
        ..Default::default()
    };
    if record.is_some_and(asks) {
        open.settings.permission = Some(adapter::opencode::ASK.into());
    }
    let here = place(folder, home, &profile.command);
    adapter::tool(Family::OpenCode)
        .environment(&here, &open)
        .map_err(|_| {
            AgentsError::FolderInvalid {
                path: folder.display().to_string(),
            }
            .into()
        })
}

pub(crate) fn changed() -> AgentsError {
    AgentsError::StateChanged {
        head: String::new(),
        base: String::new(),
        unmerged: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_opencode_handover_excludes_project_settings_even_without_a_chat() {
        let dir = tempfile::tempdir().expect("private");
        let profile = crate::profile::resolve(&[], "opencode").expect("profile");
        let mut command = profile.command.clone();
        let vars = configure(&profile, None, dir.path(), dir.path(), &mut command).expect("policy");
        assert!(vars.contains(&("OPENCODE_DISABLE_PROJECT_CONFIG", "1".to_owned())));
        assert!(vars.contains(&("OPENCODE_CONFIG_PROJECT_DISABLE", "1".to_owned())));
        let mut chat = ChatRecord {
            tool: "opencode".into(),
            ..Default::default()
        };
        chat.opening.permission = Some("ask".into());
        let vars =
            configure(&profile, Some(&chat), dir.path(), dir.path(), &mut command).expect("ask");
        assert!(
            vars.iter()
                .any(|(name, text)| *name == "OPENCODE_CONFIG_CONTENT"
                    && text.contains("permissions"))
        );
    }

    #[test]
    fn a_handover_cannot_redirect_or_resume_the_receivers_session() {
        for (name, command) in [
            ("codex", "codex --cd /other"),
            ("codex", "codex resume"),
            ("claude", "claude --resume=one"),
            ("opencode", "opencode -s=old"),
            ("pi", "pi --continue"),
        ] {
            let mut profile = crate::profile::resolve(&[], name).expect("profile");
            assert!(!blocked(&profile));
            profile.command = command.into();
            assert!(blocked(&profile), "{name}");
        }
    }
}
