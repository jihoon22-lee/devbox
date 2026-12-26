use std::sync::Arc;

pub type Mask =
    Arc<dyn Fn(String) -> futures::future::BoxFuture<'static, Option<String>> + Send + Sync>;
pub struct AgentRuntime {
    pub mask: Mask,
    pub devbox_bin: String,
    pub use_scope: bool,
    pub cleanup_after_close: bool,
    /// Finds agent CLIs the way the user's terminal does.
    pub shell: Arc<dyn crate::command_path::ShellProbe>,
    /// Where those lookups are kept. The daemon passes the shared cache, which its environment
    /// check refreshes.
    pub lookups: Arc<crate::command_path::LookupCache>,
    pub conversations: crate::ConversationSettings,
}
