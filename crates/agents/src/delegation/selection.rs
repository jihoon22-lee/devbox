//! Confirm new targets outside the write. A rename retains the original
//! confirmation and its cap, even when the parent has changed its permission.
use super::{
    DelegationPair, PAIRS, PairChoice, PairPlace, Recheck,
    settings::PairProblem,
    store::{DelegationRow, Stored, StoredPair},
};
use crate::{
    AgentMode, AgentsError, AgentsService, ChatSupport, GetCapabilities, StartAgentTask,
    StartTarget, chat::trust::Answers, profile, service::Result,
};
use devbox_harness::{
    adapter,
    delegate::DelegateWay,
    rights::{self, Rights},
};
use devbox_protocol::Fail;
use std::{path::Path, sync::Arc};

fn invalid(name: &str, why: PairProblem) -> AgentsError {
    AgentsError::PairInvalid {
        name: name.into(),
        why,
        folder: None,
    }
}

fn problem(name: &str, (reason, error): (Recheck, Fail<AgentsError>)) -> Fail<AgentsError> {
    if matches!(
        error,
        Fail::Domain(AgentsError::FolderTrust { .. } | AgentsError::PairInvalid { .. })
    ) {
        return error;
    }
    let why = match reason {
        Recheck::Profile if matches!(error, Fail::Domain(AgentsError::InvalidInput)) => {
            PairProblem::Launcher
        }
        Recheck::Profile => PairProblem::Profile,
        Recheck::Project => PairProblem::Project,
        Recheck::Folder => PairProblem::Changed,
        Recheck::Settings => PairProblem::Settings,
        Recheck::Permission => PairProblem::Permission,
    };
    invalid(name, why).into()
}

impl Stored {
    /// A live host can still be working where this generation opened, even
    /// when the task's saved path now points to another folder.
    pub(super) fn check_parents(
        &self,
        choices: &[PairChoice],
        task: &crate::AgentTask,
        chat: &crate::chat::store::ChatRow,
    ) -> std::result::Result<(), AgentsError> {
        for (target, choice) in self.pairs.iter().zip(choices) {
            if choice.confirm {
                shared(target, Path::new(&task.workdir), false)?;
                if chat.record.process != crate::ChatProcess::Off && needs_check(target) {
                    shared(target, Path::new(&chat.record.folder), false)?;
                    if !crate::chat::procs::host_in_folder(chat) {
                        return Err(shared_error(target));
                    }
                }
            }
        }
        Ok(())
    }

    pub(crate) fn check_shared(&self, parent: &Path) -> std::result::Result<(), AgentsError> {
        self.pairs
            .iter()
            .try_for_each(|target| shared(target, parent, true))
    }
}

fn needs_check(target: &StoredPair) -> bool {
    let pair = &target.pair;
    matches!(pair.place, PairPlace::Folder { .. }) && pair.step > Rights::Reads && !pair.shared
}

fn shared_error(target: &StoredPair) -> AgentsError {
    AgentsError::PairInvalid {
        name: target.pair.name.clone(),
        why: PairProblem::Shared,
        folder: Some(target.seen.folder.clone()),
    }
}

fn shared(
    target: &StoredPair,
    parent: &Path,
    planned: bool,
) -> std::result::Result<(), AgentsError> {
    let path = Path::new(&target.seen.folder);
    if needs_check(target)
        && (!devbox_harness::settings_hash::same_folder(path, &target.seen.folder_id)
            || super::workers::overlap(path, parent, planned))
    {
        return Err(shared_error(target));
    }
    Ok(())
}

impl AgentsService {
    pub(super) async fn prepare_targets(
        &self,
        choices: &[PairChoice],
        old: Option<&DelegationRow>,
        cap: Rights,
        parent: Option<&Path>,
        trust: Option<&mut Answers>,
        parent_worktree: Option<(&str, &str)>,
    ) -> Result<Stored> {
        if choices.len() > PAIRS {
            return Err(AgentsError::InvalidInput.into());
        }
        let worktrees: Vec<_> = choices
            .iter()
            .filter_map(|choice| match &choice.place {
                PairPlace::Project { project_id, .. } => {
                    Some((choice.profile.as_str(), project_id.as_str()))
                }
                PairPlace::Folder { .. } => None,
            })
            .chain(parent_worktree)
            .collect();
        let mut next = old.map_or(1, |row| row.stored.next);
        let mut pairs = Vec::<StoredPair>::new();
        let mut submitted = std::collections::HashSet::new();
        let mut empty = Answers::default();
        let route = trust.unwrap_or(&mut empty);
        for (slot, choice) in choices.iter().enumerate() {
            let name = &choice.name;
            if name.trim().is_empty()
                || name.chars().count() > 60
                || name
                    .chars()
                    .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
            {
                return Err(AgentsError::InvalidInput.into());
            }
            let changed = || invalid(name, PairProblem::Changed);
            let prior = match &choice.id {
                Some(id) => Some(
                    old.and_then(|row| row.stored.pairs.iter().find(|t| t.pair.id == *id))
                        .ok_or_else(changed)?,
                ),
                None => None,
            };
            if choice.id.as_ref().is_some_and(|id| !submitted.insert(id)) {
                return Err(AgentsError::InvalidInput.into());
            }
            if !choice.confirm {
                let mut kept = prior.ok_or_else(changed)?.clone();
                if kept.pair.profile != choice.profile
                    || kept.pair.settings != choice.settings
                    || kept.pair.place != choice.place
                    || kept.pair.shared != choice.shared
                {
                    return Err(changed().into());
                }
                kept.pair.name = name.clone();
                pairs.push(kept);
                continue;
            }
            let plain = crate::chat::settings::plain;
            if !plain(choice.settings.model.as_deref()) || !plain(choice.settings.effort.as_deref())
            {
                return Err(AgentsError::InvalidInput.into());
            }
            route.target = Some((slot, name.clone()));
            let inspected = self
                .look_with_worktrees(choice, Some(route), &worktrees)
                .await;
            route.target = None;
            let (step, seen) = inspected.map_err(|error| problem(name, error))?;
            if choice.step != Some(step) {
                return Err(changed().into());
            }
            if step > cap {
                return Err(invalid(name, PairProblem::Wider).into());
            }
            let id = match prior {
                Some(saved)
                    if !saved.unknown()
                        && saved.seen == seen
                        && saved.pair.profile == choice.profile
                        && saved.pair.settings == choice.settings
                        && saved.pair.place == choice.place
                        && saved.pair.shared == choice.shared
                        && saved.pair.step == step
                        && saved.pair.cap == cap =>
                {
                    saved.pair.id.clone()
                }
                _ => {
                    let id = format!("t{next}");
                    next = next.checked_add(1).ok_or(AgentsError::InvalidInput)?;
                    id
                }
            };
            let pair = DelegationPair {
                id,
                name: name.clone(),
                profile: choice.profile.clone(),
                settings: choice.settings.clone(),
                place: choice.place.clone(),
                shared: choice.shared,
                step,
                cap,
            };
            let target = StoredPair::new(pair, seen);
            if let Some(parent) = parent {
                shared(&target, parent, false)?;
            }
            pairs.push(target);
        }
        Ok(Stored {
            next,
            pairs,
            refused: None,
        })
    }

    /// A new parent has no reported permission yet. Probe through the same
    /// cache as the app before reserving any task or work folder.
    pub(crate) async fn initial_delegation(
        self: &Arc<Self>,
        p: &StartAgentTask,
        trust: Option<&mut Answers>,
    ) -> Result<Option<Stored>> {
        let Some(choices) = p.delegation.as_deref() else {
            return Ok(None);
        };
        let permission = p
            .settings
            .as_ref()
            .filter(|_| p.mode == AgentMode::Chat)
            .and_then(|s| s.permission.as_deref())
            .ok_or(AgentsError::DelegationStep {})?;
        let profile = profile::resolve(&self.profiles, &p.profile).ok_or_else(|| {
            AgentsError::ProfileNotFound {
                id: p.profile.clone(),
            }
        })?;
        let unavailable = || AgentsError::DelegationUnavailable {
            tool: profile.label.clone(),
        };
        let family = profile::chat_family(&profile).ok_or_else(unavailable)?;
        if !self.delegation_available || adapter::tool(family).delegates() == DelegateWay::No {
            return Err(unavailable().into());
        }
        if let StartTarget::Past { task, .. } = &p.target {
            let earlier = self.get(task).await?;
            if earlier.imported {
                return Err(unavailable().into());
            }
            if earlier.delegated_by.is_some() {
                return Err(AgentsError::DelegationChild {}.into());
            }
        }
        let support = self
            .capabilities(GetCapabilities {
                profile: p.profile.clone(),
                fresh: false,
            })
            .await?;
        let ChatSupport::Ready {
            version,
            permissions,
            ..
        } = support
        else {
            return Err(unavailable().into());
        };
        if !super::supported(family, version.as_deref(), self.delegation_available) {
            return Err(unavailable().into());
        }
        if choices.is_empty() {
            return Err(AgentsError::DelegationEmpty {}.into());
        }
        let step = rights::reach(family, permission)
            .filter(|_| permissions.iter().any(|choice| choice.value == permission))
            .ok_or(AgentsError::DelegationStep {})?
            .parent;
        let worktree = match &p.target {
            StartTarget::Worktree { project_id, .. } => {
                Some((p.profile.as_str(), project_id.as_str()))
            }
            _ => None,
        };
        self.prepare_targets(choices, None, step, None, trust, worktree)
            .await
            .map(Some)
    }
}
