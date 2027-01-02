//! Work detail reads and edits use the authenticated app channel.
use super::{secret_routes::mask_plain, state::Services};
use devbox_agents as agents;
use devbox_protocol::Router;

pub(super) fn register(router: Router<Services>) -> Router<Services> {
    super::workspaces::register(router)
        .register::<agents::AgentsCompare, _, _>(|s, _, p| async move { s.agents.compare(p).await })
        .register::<devbox_lsp::LspSemantic, _, _>(|s, _, p| async move {
            super::semantic::read(s, p).await
        })
        .register::<agents::AgentsBundles, _, _>(|s, _, _| async move {
            s.agents.bundles(&s.secrets, mask_plain).await
        })
        .register::<agents::AgentsBundle, _, _>(|s, _, p| async move {
            s.agents.bundle(p, &s.secrets, mask_plain).await
        })
        .register::<agents::AgentsSaveBundle, _, _>(|s, _, p| async move {
            s.agents.save_bundle(p, &s.secrets, mask_plain).await
        })
        .register::<agents::AgentsDeleteBundle, _, _>(|s, _, p| async move {
            s.agents.delete_bundle(p).await
        })
        .register::<agents::AgentsLinkTask, _, _>(
            |s, _, p| async move { s.agents.link_task(p).await },
        )
        .register::<agents::AgentsTaskLinks, _, _>(
            |s, _, p| async move { s.agents.task_links(p).await },
        )
        .register::<agents::AgentsPlan, _, _>(|s, _, p| async move { s.agents.plan(p).await })
        .register::<agents::AgentsSetPlan, _, _>(
            |s, _, p| async move { s.agents.set_plan(p).await },
        )
        .register::<agents::AgentsOutline, _, _>(|s, _, p| async move {
            let known = s.secrets.known().await.ok();
            s.agents
                .outline(p, move |text| {
                    known
                        .as_ref()
                        .map(|k| mask_plain(k, text).text)
                        .unwrap_or_default()
                })
                .await
        })
}
