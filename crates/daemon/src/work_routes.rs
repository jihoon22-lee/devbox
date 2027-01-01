//! Work detail reads and edits use the authenticated app channel.
use super::state::Services;
use devbox_agents as agents;
use devbox_protocol::Router;

pub(super) fn register(router: Router<Services>) -> Router<Services> {
    router
        .register::<agents::AgentsPlan, _, _>(|s, _, p| async move { s.agents.plan(p).await })
        .register::<agents::AgentsSetPlan, _, _>(
            |s, _, p| async move { s.agents.set_plan(p).await },
        )
        .register::<agents::AgentsOutline, _, _>(|s, _, p| async move { s.agents.outline(p).await })
}
