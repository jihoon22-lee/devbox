use super::{Result, TerminalService, changed};
use crate::{SessionKind, SessionOrigin, SetSessionProject, TerminalError, store};
use devbox_protocol::{Done, Internal};

impl TerminalService {
    /// Changes only which project a shell is listed under; tmux is not touched.
    pub async fn set_project(&self, params: SetSessionProject) -> Result<Done> {
        let _guard = self.mutations.lock().await;
        let hub = self.hub.clone();
        let (_, rev) = self
            .db
            // One transaction, so a concurrent project removal cannot slip between check and write.
            .write_checked_with_commit(
                move |tx| {
                    let Some(session) = store::get(tx, &params.id)? else {
                        return Ok(Err(TerminalError::NotFound { id: params.id }));
                    };
                    if session.kind == SessionKind::Agent {
                        return Ok(Err(TerminalError::AgentOwned));
                    }
                    if session.origin == Some(SessionOrigin::Launch) {
                        return Ok(Err(TerminalError::LaunchOwned));
                    }
                    if session.project_id != params.expect.project_id {
                        return Ok(Err(TerminalError::StateChanged {
                            project_id: session.project_id,
                        }));
                    }
                    if session.origin.is_none() && !params.confirmed {
                        return Ok(Err(TerminalError::OriginUnconfirmed));
                    }
                    if let Some(id) = &params.project_id
                        && !store::project_exists(tx, id)?
                    {
                        return Ok(Err(TerminalError::ProjectNotFound { id: id.clone() }));
                    }
                    store::set_project(tx, &params.id, params.project_id.as_deref())?;
                    Ok(Ok(()))
                },
                move |_, rev| changed(&hub, rev),
            )
            .await
            .internal("change terminal project")??;
        Ok(Done {
            rev: rev.to_string(),
        })
    }
}
