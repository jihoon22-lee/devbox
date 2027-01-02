//! Internal workflow commands. Queries do not create an actor, start a tool,
//! answer permission questions or reserve a place in a conversation.
mod automatic;
mod guard;
pub use automatic::news_cause;
pub(super) use automatic::{admit, clear, observe};
mod status;
pub(super) use guard::Guard;
pub(super) use status::{delivery_state, ended};

use super::{actor::ActorMessage, locked, reads_as_command};
use crate::{
    AgentMode, AgentTask, AgentsError, AgentsService, TaskLocation, limits, service::Result,
};
use devbox_protocol::Fail;
use tokio::sync::oneshot;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkStatus {
    Running,
    Success,
    Failure,
    /// A known cancellation or withdrawal, not the success of a later turn.
    Unknown,
    /// No reliable evidence of the outcome or of delivery.
    Unconfirmed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkTarget {
    pub marker: String,
    pub project_id: String,
    pub path: String,
    pub branch: String,
    pub profile: String,
    pub model: Option<String>,
    pub permission: Option<String>,
    pub generation: u32,
}

pub(crate) struct Delivery {
    pub marker: String,
    pub request_id: String,
    pub text: String,
    pub permit: devbox_workflows::DeliveryPermit,
}

pub(crate) struct Request {
    pub delivery: Option<Delivery>,
    pub reply: oneshot::Sender<Result<WorkTarget>>,
}

fn eligible(task: &AgentTask) -> bool {
    task.mode == AgentMode::Chat
        && !task.imported
        && !task.was_chat
        && task.delegated_by.is_none()
        && task.owner_project().is_ok_and(|id| !id.is_empty())
        && matches!(
            task.location,
            TaskLocation::Project | TaskLocation::Worktree
        )
}

fn plain_text(text: &str) -> bool {
    !text.trim().is_empty()
        && text.len() <= limits::INPUT_BYTES
        && !text.chars().any(|c| c.is_control() && c != '\n')
        && !reads_as_command(text)
}

impl AgentsService {
    /// Only the current daemon's recovered scheduler may defer idle stops.
    /// This identity cannot issue or restore a grant.
    pub fn connect_workflow_daemon(&self, daemon: &str) -> bool {
        !daemon.is_empty() && self.chats.workflow_daemon.get_or_init(|| daemon.to_owned()) == daemon
    }

    async fn workflow_request(&self, id: &str, delivery: Option<Delivery>) -> Result<WorkTarget> {
        limits::identity(id)?;
        let (reply, received) = oneshot::channel();
        let message = ActorMessage::Workflow(Box::new(Request { delivery, reply }));
        // Unlike a normal user send, there is no recovery, launch or reopen path.
        if self.stop.is_cancelled()
            || !locked(&self.chats.actors)
                .get(id)
                .is_some_and(|sender| sender.send(message).is_ok())
        {
            return Err(AgentsError::ChatOff {}.into());
        }
        received
            .await
            // The actor may already have committed the delivery. Only a failed
            // mailbox send (above) is a definitive refusal.
            .map_err(|_| Fail::Internal("workflow actor reply lost".into()))?
    }

    pub async fn workflow_target(&self, task_id: &str) -> Result<WorkTarget> {
        self.workflow_request(task_id, None).await
    }

    pub async fn workflow_submit(
        &self,
        task_id: &str,
        marker: &str,
        request_id: &str,
        text: &str,
        permit: devbox_workflows::DeliveryPermit,
    ) -> Result<()> {
        limits::identity(request_id)?;
        if request_id != permit.request().to_string()
            || !plain_text(text)
            || marker.len() != 64
            || !marker.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(AgentsError::InvalidInput.into());
        }
        let delivery = Delivery {
            marker: marker.into(),
            request_id: request_id.into(),
            text: text.into(),
            permit,
        };
        self.workflow_request(task_id, Some(delivery))
            .await
            .map(|_| ())
    }
}
