//! Renaming a task. Only the title changes: the branch, folder and terminal keep their names.
use crate::{AgentTask, AgentsError, AgentsService, service::changed, store};
use devbox_protocol::{Fail, Internal};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The title the user was looking at, so a rename does not overwrite one they have not seen.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct TitleExpect {
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SetAgentTitle {
    pub id: String,
    pub title: String,
    pub expect: TitleExpect,
}

impl AgentsService {
    /// Closed tasks can be renamed too. `updated_ms` stays: a rename is not activity, so the lists
    /// keep their order.
    pub async fn set_title(&self, p: SetAgentTitle) -> Result<AgentTask, Fail<AgentsError>> {
        let title = crate::plan::checked_title(&p.title)?.to_owned();
        let SetAgentTitle { id, expect, .. } = p;
        let hub = self.hub.clone();
        let (task, _) = self
            .db
            .write_checked_with_commit(
                move |tx| {
                    let Some(mut task) = store::get(tx, &id)? else {
                        return Ok(Err(AgentsError::NotFound { id }));
                    };
                    if task.title != expect.title {
                        return Ok(Err(AgentsError::TitleChanged { title: task.title }));
                    }
                    task.title = title;
                    store::put(tx, &task)?;
                    Ok(Ok(task))
                },
                move |task, rev| changed(&hub, task, rev, false),
            )
            .await
            .internal("rename agent")?
            .map_err(Fail::Domain)?;
        Ok(task)
    }
}
