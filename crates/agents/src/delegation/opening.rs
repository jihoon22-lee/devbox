//! What can be offered, what the generation starts with and what it confirmed.
use super::{pairs::own_arguments, settings::disable, store::delegation};
use crate::{
    AgentTask, AgentsService, PermissionSteps, chat::store::ChatRow, command_path::plain_launch,
    profile::ToolProfile, reserve::named_family,
};
use devbox_harness::{
    adapter::{self, Family, Support, SupportItem, older},
    delegate::{Delegate, DelegateWay, new_server_name},
    model::{NoticeCode, PermissionChoice},
    rights::{self, delegates_from},
};
use rusqlite::Transaction;

pub(super) fn supported(family: Family, version: Option<&str>, available: bool) -> bool {
    available
        && adapter::tool(family).delegates() != DelegateWay::No
        && version.and_then(|v| older(v, delegates_from(family))) == Some(false)
}

impl AgentsService {
    pub(crate) fn delegation_support(
        &self,
        profile: &ToolProfile,
        family: Family,
        version: Option<&str>,
        support: &mut Vec<(SupportItem, Support)>,
        permissions: &[PermissionChoice],
    ) -> Vec<PermissionSteps> {
        let answer =
            if !self.delegation_available || adapter::tool(family).delegates() == DelegateWay::No {
                Support::No
            } else if supported(family, version, self.delegation_available) {
                Support::Yes
            } else {
                Support::Unknown
            };
        support.retain(|(item, _)| *item != SupportItem::Delegation);
        support.push((SupportItem::Delegation, answer));
        let line = plain_launch(&profile.command, Some(&self.paths.home));
        let arguments = line.as_ref().and_then(|l| own_arguments(family, &l.words));
        permissions
            .iter()
            .filter_map(|p| {
                Some(PermissionSteps {
                    value: p.value.clone(),
                    parent: rights::reach(family, &p.value)?.parent,
                    child: rights::child(family, &p.value, arguments)?,
                })
            })
            .collect()
    }

    /// Read the switch in the very write that fixes the arguments for this opening.
    pub(crate) fn for_opening(
        &self,
        family: Family,
        id: &str,
        generation: u32,
    ) -> impl FnOnce(&Transaction<'_>, &AgentTask) -> rusqlite::Result<Option<Delegate>> + use<>
    {
        let way = adapter::tool(family).delegates();
        let socket = self.paths.agent_ask_socket(id, generation);
        let program = self.devbox_bin.clone();
        let available = self.delegation_available;
        move |tx, task| {
            if !available
                || way == DelegateWay::No
                || task.imported
                || task.was_chat
                || !delegation(tx, &task.id)?.is_some_and(|row| row.enabled)
                || super::is_child(tx, task)?
            {
                return Ok(None);
            }
            let (program, arguments) = match way {
                DelegateWay::No => return Ok(None),
                DelegateWay::Server { .. } => (
                    program,
                    vec![
                        "agent-tools".to_owned(),
                        socket
                            .to_str()
                            .ok_or_else(|| rusqlite::Error::InvalidPath(socket.clone()))?
                            .to_owned(),
                    ],
                ),
                DelegateWay::OwnLine => (String::new(), vec![]),
            };
            Ok(Some(Delegate {
                server: new_server_name(),
                program,
                arguments,
            }))
        }
    }
}

/// Before replacing the earlier conversation ID. An unused session may be
/// replaced by the tool on every opening.
pub(crate) fn opened(
    tx: &Transaction<'_>,
    chat: &mut ChatRow,
    id: &str,
    version: Option<&str>,
) -> rusqlite::Result<Option<(NoticeCode, &'static str)>> {
    if !delegation(tx, &chat.id)?.is_some_and(|row| row.enabled) {
        return Ok(None);
    }
    let record = &chat.record;
    let family = named_family(&record.tool);
    let warning = if record
        .conversation
        .as_ref()
        .is_some_and(|old| old.used && old.id != id)
    {
        (
            NoticeCode::DelegationOff,
            "새 대화로 열려 작업 위임을 껐습니다",
        )
    } else if family.is_some_and(|f| {
        supported(f, version, true) || (version.is_none() && matches!(f, Family::Pi | Family::Omp))
    }) {
        return Ok(None);
    } else {
        (
            NoticeCode::DelegationVersion,
            "이 도구 버전에서는 작업 위임을 확인하지 못해 껐습니다",
        )
    };
    disable(tx, chat)?;
    Ok(Some(warning))
}
