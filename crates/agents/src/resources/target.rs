//! One launch's scope, resolved from current task state, for the resource detail screen.
use crate::{
    AgentTask, AgentsError, AgentsService, ChatProcess,
    service::Result,
    state::AgentState,
    store,
    tracker::{Binding, Resources},
};
use devbox_core::agent_scope::AgentScope;
use devbox_protocol::Internal;
use devbox_terminal::SessionKind;

pub enum AgentResourceTarget {
    Inactive,
    Unavailable,
    Scope {
        unit: String,
        control_group: String,
        invocation: String,
        cpu_ns: Option<u64>,
        memory_bytes: Option<u64>,
    },
}

pub(super) fn eligible(instance: &str, task: &AgentTask, binding: &Binding) -> Option<String> {
    if task.tool_exited
        || !matches!(
            task.state,
            AgentState::Running | AgentState::Waiting | AgentState::Idle | AgentState::Review
        )
        || (task.worktree_path.is_some() || task.branch.is_some())
            && binding.resources != Resources::Owned
    {
        return None;
    }
    let generation = match task.chat {
        Some(chat) if chat.process == ChatProcess::On => chat.generation,
        Some(_) => return None,
        None => {
            task.terminal_id.as_ref()?;
            binding.generation
        }
    };
    let unit = if generation == 0 {
        format!("devbox-{instance}-agent-{}.scope", task.id)
    } else {
        AgentScope::unit(instance, &task.id, generation)
    };
    let parsed = AgentScope::parse(&unit)?;
    (parsed.id == task.id
        && parsed.instance == instance
        && parsed.generation.unwrap_or(0) == generation)
        .then_some(unit)
}

impl AgentsService {
    pub async fn resource_target(&self, id: &str) -> Result<AgentResourceTarget> {
        use AgentResourceTarget::{Inactive, Scope, Unavailable};
        let key = id.to_owned();
        let (task, binding) = self
            .db
            .read(move |tx| Ok((store::get(tx, &key)?, store::binding(tx, &key)?)))
            .await
            .internal("read agent resource owner")?;
        let task = task.ok_or_else(|| AgentsError::NotFound { id: id.into() })?;
        if task.tool_exited
            || task.state == AgentState::Closed
            || task.chat.is_some_and(|c| c.process == ChatProcess::Off)
        {
            return Ok(Inactive);
        }
        if !self.use_scope {
            return Ok(Unavailable);
        }
        let Some(unit) = binding
            .as_ref()
            .and_then(|b| eligible(self.paths.instance.as_str(), &task, b))
        else {
            return Ok(Unavailable);
        };
        if task.chat.is_none()
            && let Some(id) = task.terminal_id.as_deref()
            && !matches!(
                self.terminal.resource_pane(id, SessionKind::Agent).await,
                Ok(Some(_))
            )
        {
            return Ok(Unavailable);
        }
        // Keep the detail's CPU baseline independent of the existing all-agent poll.
        let sampler = self.resource_samples.lock().await;
        let Ok((accounting, Some(control_group))) = sampler.accounting(&unit, true).await else {
            return Ok(Unavailable);
        };
        let Some(invocation) = accounting.invocation else {
            return Ok(Unavailable);
        };
        Ok(Scope {
            unit,
            control_group,
            invocation,
            cpu_ns: accounting.cpu_ns,
            memory_bytes: accounting.memory,
        })
    }
}
