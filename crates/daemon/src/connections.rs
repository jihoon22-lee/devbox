//! Every remote request uses an application-only channel. Task linkage is local metadata,
//! never implicit permission to forward the conversation, plan, files or credentials.
mod replay;
use super::state::Services;
use devbox_api::connections::*;
use devbox_protocol::{Fail, Router};

pub(super) fn register(router: Router<Services>) -> Router<Services> {
    router
        .register::<ConnectionsList, _, _>(|s, _, p| async move { s.connections.list(p).await })
        .register::<ConnectionsSave, _, _>(|s, _, p| async move { s.connections.save(p).await })
        .register::<ConnectionsRemove, _, _>(|s, _, p| async move { s.connections.remove(p).await })
        .register::<ConnectionsProbe, _, _>(|s, _, p| async move { s.connections.probe(p).await })
        .register::<ConnectionsHistory, _, _>(
            |s, _, p| async move { s.connections.history(p).await },
        )
        .register::<ConnectionsTask, _, _>(|s, _, p| async move { s.connections.task(p).await })
        .register::<ConnectionsRemote, _, _>(|s, _, p| async move { s.connections.remote(p).await })
        .register::<ConnectionsFetch, _, _>(|s, _, p| async move { s.connections.fetch(p).await })
        .register::<ConnectionsPreview, _, _>(|s, _, p| async move {
            origin(&s, &p).await?;
            s.connections.preview(p).await
        })
        .register::<ConnectionsSend, _, _>(|s, _, p| async move {
            origin(&s, &p.intent).await?;
            s.connections.commit(p, false).await
        })
        .register::<ConnectionsCancel, _, _>(|s, _, p| async move {
            s.connections.commit(p, true).await
        })
        .register::<ConnectionsReplay, _, _>(|s, _, p| async move { replay::read(&s, p).await })
}

async fn origin(s: &Services, p: &ConnectionIntent) -> Result<(), Fail<ConnectionError>> {
    if p.input.is_some()
        && let Some(id) = &p.origin
    {
        let task = s
            .agents
            .get(id)
            .await
            .map_err(|_| ExternalFault::NotFound)?;
        if task.id != *id {
            return Err(ExternalFault::Changed.into());
        }
    }
    Ok(())
}
