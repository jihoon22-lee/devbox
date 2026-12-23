//! The model, reasoning and rights of an instruction, and what Codex says holds.

use super::config::{Access, Rights, Workspace, rights};
use super::open::{SANDBOXES, default_effort, permission};
use super::wire::{self, ThreadReply};
use super::{Pending, Phase, Session, message};
use crate::adapter::{Event, Step};
use crate::model::{ChosenSettings, ReportedSettings};
use serde_json::value::RawValue;
use serde_json::{Value, json};

/// What one instruction asked Codex to change.
pub(super) struct Asked {
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
    pub(super) rights: Option<Rights>,
}

/// The sandbox of a turn, which is an object where a thread takes a mode.
fn policy(mode: &str, write: &Workspace) -> Option<Value> {
    Some(match mode {
        "read-only" => json!({"type": "readOnly", "networkAccess": false}),
        "workspace-write" => json!({
            "type": "workspaceWrite",
            "writableRoots": write.writable_roots,
            "networkAccess": write.network_access,
            "excludeTmpdirEnvVar": write.exclude_tmpdir_env_var,
            "excludeSlashTmp": write.exclude_slash_tmp,
        }),
        "danger-full-access" => json!({"type": "dangerFullAccess"}),
        _ => return None,
    })
}

impl Session {
    /// The model to ask for: the one chosen, else the user's, else the default of the list.
    pub(super) fn model_for(&self, chosen: Option<&String>) -> Option<String> {
        let user = self.0.config.as_ref().and_then(|user| user.model.as_ref());
        let models = self.0.models.as_deref().unwrap_or_default();
        let usual = models.iter().find(|known| known.is_default);
        chosen.or(user).or(usual.map(|known| &known.model)).cloned()
    }

    /// The reasoning to ask for with `model`, in the same order.
    pub(super) fn effort_for(
        &self,
        chosen: Option<&String>,
        model: Option<&str>,
    ) -> Option<String> {
        let user = self.0.config.as_ref().and_then(|user| user.effort.as_ref());
        let models = self.0.models.as_deref().unwrap_or_default();
        chosen
            .or(user)
            .cloned()
            .or_else(|| model.and_then(|model| default_effort(models, model)))
    }

    /// Whether an instruction is on its way, so that what holds may be about to change.
    pub(super) fn turn_unanswered(&self) -> bool {
        let mut pending = self.0.pending.values();
        pending.any(|pending| matches!(pending, Pending::Turn { .. }))
    }

    /// What holds is not known, so the next instruction says all of it.
    pub(super) fn forget_settings(&mut self) {
        self.0.rights = None;
        self.0.model = None;
        self.0.effort = None;
    }

    /// Codex may say otherwise than the pending turns asked, so their replies set nothing.
    /// Returns the rights they asked for.
    pub(super) fn disown_turns(&mut self) -> Vec<Rights> {
        let mut rights_asked = Vec::new();
        for pending in self.0.pending.values_mut() {
            if let Pending::Turn {
                rights, disowned, ..
            } = pending
            {
                *disowned = true;
                rights_asked.extend(rights.clone());
            }
        }
        rights_asked
    }

    /// The turn was taken. After a disowned one only what already agrees is still trusted.
    pub(super) fn taken(&mut self, asked: Asked, disowned: bool) {
        if !disowned {
            self.0.model = asked.model.or(self.0.model.take());
            self.0.effort = asked.effort.or(self.0.effort.take());
            self.0.rights = asked.rights.or(self.0.rights.take());
            return;
        }
        if asked.model.is_some() && asked.model != self.0.model {
            self.0.model = None;
        }
        if asked.effort.is_some() && asked.effort != self.0.effort {
            self.0.effort = None;
        }
        let differs = |rights: &Rights| {
            let held = self.0.rights.as_ref();
            !held.is_some_and(|held| held.same(rights))
        };
        if asked.rights.as_ref().is_some_and(differs) {
            self.0.rights = None;
        }
    }

    /// Puts into `params` the rights this instruction needs and Codex may not have now, and
    /// returns them. `Err` when they cannot be asked for.
    pub(super) fn turn_rights(
        &self,
        settings: &ChosenSettings,
        params: &mut Value,
    ) -> Result<Option<Rights>, &'static str> {
        const UNKNOWN: &str = "이 버전이 모르는 권한이라 보내지 않았습니다.";
        const PROFILES: &str = "다른 설정이 권한 프로필을 정하고 있어 \"도구 설정대로\"를 \
                                적용할 수 없습니다.";
        let Some(user) = &self.0.config else {
            return Err(UNKNOWN);
        };
        let chosen = settings.permission.as_deref();
        let wanted = rights(self.0.open.trust, chosen, user).ok_or(UNKNOWN)?;
        let held = self.0.rights.as_ref().filter(|_| !self.turn_unanswered());
        if held.is_some_and(|held| held.same(&wanted)) {
            return Ok(None);
        }
        match &wanted.access {
            Access::Profile(_) if user.other_profiles => return Err(PROFILES),
            Access::Profile(name) => params["permissions"] = json!(name),
            Access::Mode(mode) => {
                params["sandboxPolicy"] = policy(mode, &user.workspace).ok_or(UNKNOWN)?;
            }
        }
        params["approvalPolicy"] = json!(wanted.approval);
        params["approvalsReviewer"] = json!(wanted.reviewer);
        Ok(Some(wanted))
    }

    /// Whether a thread that says `said` has these rights.
    pub(super) fn holds(&self, rights: &Rights, said: &ThreadReply) -> bool {
        let Some(user) = &self.0.config else {
            return false;
        };
        if !said.approval_policy.same(&rights.approval)
            || said.approvals_reviewer != rights.reviewer
        {
            return false;
        }
        match &rights.access {
            Access::Profile(name) => said
                .active_permission_profile
                .as_ref()
                .is_some_and(|profile| profile.id == *name),
            Access::Mode(mode) => {
                let sandbox = &said.sandbox;
                let kind = SANDBOXES.iter().find(|(sent, _)| sent == mode);
                if kind.is_none_or(|(_, kind)| sandbox.kind != *kind) {
                    return false;
                }
                sandbox.kind != "workspaceWrite"
                    || sandbox.network() == user.workspace.network_access
                        && sandbox
                            .writable_roots
                            .iter()
                            .all(|root| user.workspace.writable_roots.contains(root))
            }
        }
    }

    /// `thread/settings/updated`: what holds is what Codex says, whatever the reply to the
    /// instruction that asked says after it.
    pub(super) fn settings_updated(&mut self, step: &mut Step, params: &RawValue) {
        if self.0.phase != Phase::Opened {
            return;
        }
        let Some(notice) = wire::read::<wire::SettingsNotice>(params) else {
            // Something holds that was not understood.
            self.disown_turns();
            self.forget_settings();
            return;
        };
        let said = notice.thread_settings;
        let mut asked = self.disown_turns();
        asked.extend(self.0.rights.take());
        self.0.rights = asked.into_iter().find(|rights| self.holds(rights, &said));
        self.0.effort = said
            .reasoning_effort
            .clone()
            .or_else(|| default_effort(self.0.models.as_deref().unwrap_or_default(), &said.model));
        self.0.model = Some(said.model.clone());
        step.events.push(Event::Reported(ReportedSettings {
            model: self.0.model.as_deref().map(message),
            effort: self.0.effort.as_deref().map(message),
            permission: Some(permission(&said)),
        }));
    }
}
