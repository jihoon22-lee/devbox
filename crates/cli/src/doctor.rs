pub use devbox_daemon::doctor::{OsProbe, Probe, Scope, checks, checks_for};

/// Both startup scopes use the caller's environment. A full, hand-run check uses the saved one.
pub async fn run(json: bool, scope: Scope) -> anyhow::Result<()> {
    devbox_daemon::doctor::run_for_paths(crate::paths()?, json, scope).await
}
