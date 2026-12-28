//! Which conversation and folder a terminal command is allowed to open.
use super::{
    launch::{ends_elsewhere, place},
    model::ChatRecord,
    store::ChatRow,
    to_terminal::{TerminalFolderSettings, preview},
};
use crate::{
    AgentsError,
    limits::identity,
    model::AgentTask,
    past::cli_id,
    profile::{Hooks, ToolProfile, chat_family},
    service::Result,
    tracker::Binding,
};
use devbox_harness::adapter::{self, Family, FolderSettings, Open};
use devbox_protocol::Internal;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TerminalPlan {
    #[serde(skip)]
    #[ts(skip)]
    pub(crate) base: String,
    #[serde(skip)]
    #[ts(skip)]
    pub(crate) ask_each_time: bool,
    // Only the permission flags assembled by the adapter. The profile itself stays private.
    #[serde(skip)]
    #[ts(skip)]
    pub(crate) permission_flags: String,
    /// Confirm requires separate consent before submitting this plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub folder_settings: Option<TerminalFolderSettings>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub needs_confirmation: bool,
    // The current CLI conversation when the terminal is being resumed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<String>>", optional)]
    pub folder_files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub more_folder_files: Option<u32>,
    pub generation: u32,
    pub settings_version: u32,
    pub used: bool,
    pub plan: String,
    pub rights: Vec<String>,
    pub rights_known: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub chosen_permission: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub current_permission: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub current_detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub carried_permission: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub uncarried_permission: Option<String>,
}

/// The same calculation at preview, at the final move and immediately before a launch.
/// A switch attested by the new launch starts with the profile's rights, never the old chat's.
pub(crate) fn checked_plan(
    chat: &ChatRow,
    profile: &ToolProfile,
    family: Family,
    task: &AgentTask,
    home: &Path,
    binding: Option<&Binding>,
) -> Result<TerminalPlan> {
    let fresh = binding.is_some()
        && family == Family::Claude
        && task.reason.as_deref() == Some(crate::claude_recovery::REASON);
    let mut replacement = None;
    if let Some(binding) = binding {
        let talk = chat
            .record
            .conversation
            .as_ref()
            .filter(|talk| talk.used)
            .ok_or_else(changed)?;
        let session = task.session_id.as_deref();
        if session.is_none() && !fresh {
            return Err(changed().into());
        }
        if session.is_some() && cli_id(&chat.record.tool, &talk.id).as_deref() != session {
            if binding.switched_session.as_deref() != session || blocked(profile) {
                return Err(changed().into());
            }
            let mut conversation = talk.clone();
            let session = session.ok_or_else(changed)?;
            identity(session)?;
            conversation.id = session.to_owned();
            let mut row = chat.clone();
            row.record = ChatRecord {
                tool: chat.record.tool.clone(),
                conversation: Some(conversation),
                ..Default::default()
            };
            replacement = Some(row);
        }
    }
    let current = replacement.as_ref().unwrap_or(chat);
    let mut plan = preview(current, profile, family)?;
    if replacement.is_none()
        && binding
            .and_then(|b| b.terminal_base.as_ref())
            .is_some_and(|base| *base != plan.base)
    {
        return Err(changed().into());
    }
    if fresh {
        // Check the original command before removing the missing conversation from the launch.
        let mut empty = current.clone();
        empty.record.conversation = None;
        plan = preview(&empty, profile, family)?;
    }
    let (files, allowed, ask_each_time) =
        super::trust::terminal_files(task, home, family, profile, &current.record)?;
    use TerminalFolderSettings::*;
    if matches!(plan.folder_settings, Some(Allow)) && !allowed
        || matches!(plan.folder_settings, Some(Exclude)) && !files.without
    {
        plan.folder_settings = Some(Confirm);
    }
    if family == Family::OpenCode {
        let ask = asks(&current.record);
        if ask && plan.folder_settings != Some(Exclude) {
            return Err(changed().into());
        }
        if plan.folder_settings == Some(Exclude) {
            // Refuse before withdrawing instructions if the adapter cannot keep these rights.
            opencode_environment(profile, Path::new(&task.workdir), home, ask)?;
        }
    }
    plan.ask_each_time = ask_each_time;
    if binding.is_some() && !fresh {
        plan.session = task.session_id.clone();
    }
    let data = serde_json::to_vec(&(
        &plan.base,
        &files.digest,
        plan.ask_each_time,
        plan.folder_settings,
        profile_hash(profile),
    ))
    .internal("describe the terminal folder")?;
    plan.plan = format!("{:x}", Sha256::digest(data));
    plan.needs_confirmation = binding.is_some_and(|b| {
        fresh || plan.ask_each_time || b.terminal_plan.as_ref() != Some(&plan.plan)
    });
    if plan.folder_settings == Some(Confirm) {
        plan.folder_files = files.files;
        plan.more_folder_files = (files.more > 0).then_some(files.more);
    }
    Ok(plan)
}

impl crate::AgentsService {
    /// Verify the window's plan both before asking about work and after flushing the host.
    pub(super) fn confirmed_move_profile(
        &self,
        task: &AgentTask,
        chat: &ChatRow,
        expected: &str,
    ) -> Result<(ToolProfile, Family)> {
        let (profile, family) = self.chat_profile(task, &chat.record.tool)?;
        let checked = checked_plan(chat, &profile, family, task, &self.paths.home, None)?;
        if expected != checked.plan {
            return Err(AgentsError::StateChanged {
                head: checked.plan,
                base: String::new(),
                unmerged: 0,
            }
            .into());
        }
        Ok((profile, family))
    }
}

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
    if profile.hooks == Hooks::Claude && !adapter::claude::can_exclude(&profile.command) {
        return Confirm;
    }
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
        Hooks::Claude => Exclude,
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
    apply(
        profile,
        policy(profile, record),
        record.is_some_and(asks),
        folder,
        home,
        command,
    )
}

/// A moved task uses the decision made after inspecting the folder and home settings.
pub(crate) fn apply(
    profile: &ToolProfile,
    decision: TerminalFolderSettings,
    ask: bool,
    folder: &Path,
    home: &Path,
    command: &mut String,
) -> Result<Vec<(&'static str, String)>> {
    if decision != TerminalFolderSettings::Exclude {
        return Ok(vec![]);
    }
    if profile.hooks == Hooks::Claude {
        let here = place(folder, home, &profile.command);
        if !adapter::tool(Family::Claude)
            .trust_files(&here)
            .is_ok_and(|files| files.without)
        {
            return Err(changed().into());
        }
        command.push_str(" --setting-sources=user");
        return Ok(vec![]);
    }
    opencode_environment(profile, folder, home, ask)
}

fn opencode_environment(
    profile: &ToolProfile,
    folder: &Path,
    home: &Path,
    ask: bool,
) -> Result<Vec<(&'static str, String)>> {
    let mut open = Open {
        folder: folder.to_owned(),
        trust: FolderSettings::Without,
        ..Default::default()
    };
    if ask {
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

#[path = "codex_switch.rs"]
mod codex_switch;

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_stale_terminal_plan_is_rejected_before_asking_about_new_work() {
        use crate::chat::terminal_fixture::{CODEX, Place, asked, domain};

        let id = uuid::Uuid::new_v4().simple().to_string();
        let place = Place::new().await;
        place.chat(&id, &CODEX).await;
        let svc = &place.f.svc;
        let job = async || {
            // Wait until the process has finished exec before reading its identity.
            let mut child = tokio::process::Command::new("/usr/bin/python3")
                .args([
                    "-IS",
                    "-c",
                    "import time; print(flush=True); time.sleep(60)",
                ])
                .stdout(std::process::Stdio::piped())
                .env("DEVBOX_AGENT_ID", &id)
                .env("DEVBOX_INSTANCE", svc.paths.instance.as_str())
                .kill_on_drop(true)
                .spawn()
                .expect("owned job");
            let mut ready = child.stdout.take().expect("owned pipe");
            tokio::io::AsyncReadExt::read_u8(&mut ready)
                .await
                .expect("ready");
            child
        };
        let mut first = job().await;
        let mut request = asked(svc, &id).await.expect("plan");
        let AgentsError::WorkRunning {
            state, total: 1, ..
        } = domain(svc.leave_chat(&request).await)
        else {
            panic!("the first job needs consent");
        };
        request.stop_running = true;
        request.confirmed = Some(state);

        // Both approvals lapse while the work dialog is open, in the same generation.
        let mut second = job().await;
        place
            .f
            .write(&id, |_, chat, _| {
                chat.record.settings_version += 1;
                Ok(())
            })
            .await;
        let current = asked(svc, &id).await.expect("updated plan");
        assert_eq!(current.generation, request.generation);
        assert_ne!(current.plan, request.plan);
        assert!(matches!(
            domain(svc.leave_chat(&request).await),
            AgentsError::StateChanged { head, .. } if head == current.plan
        ));
        request.plan = current.plan;
        assert!(matches!(
            domain(svc.leave_chat(&request).await),
            AgentsError::WorkRunning { total: 2, .. }
        ));
        for child in [&mut first, &mut second] {
            assert!(child.try_wait().expect("job").is_none());
            child.kill().await.expect("cleanup");
        }
        assert!(place.starts(&CODEX).is_empty());
    }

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
