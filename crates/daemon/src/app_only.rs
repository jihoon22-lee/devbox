//! Methods only the app's own channel may call, so a shell or an MCP client cannot.
use devbox_core::Instance;
use devbox_protocol::message::ClientKind;

pub(crate) const APP_ONLY: &[&str] = &[
    "agents.close",
    "agents.set_title",
    "agents.start",
    "folders.changes",
    "folders.find",
    "folders.open",
    "folders.patch",
    "folders.read",
    "folders.tree",
];

/// Every method outside `APP_ONLY` is true. A listed one needs the app: its renderer (channel 0 is
/// the native side), the browser development screen, or a test client.
pub(crate) fn allowed(
    method: &str,
    channel: u32,
    client: Option<ClientKind>,
    instance: &Instance,
) -> bool {
    if !APP_ONLY.contains(&method) {
        return true;
    }
    match client {
        Some(ClientKind::App) => channel != 0,
        Some(ClientKind::Dev) => instance.as_str() == "dev" || instance.is_test(),
        Some(ClientKind::Test) => instance.is_test(),
        Some(ClientKind::Cli | ClientKind::Mcp) | None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The agent and folder methods every client may call. A new one goes here or in `APP_ONLY`.
    const SHARED: &[&str] = &[
        "agents.changes",
        "agents.cleanup",
        "agents.cleanup_candidates",
        "agents.commits",
        "agents.create",
        "agents.discard",
        "agents.discard_check",
        "agents.event",
        "agents.get",
        "agents.git_stats",
        "agents.list",
        "agents.merge",
        "agents.patch",
        "agents.pr",
        "agents.profiles",
        "agents.rebase",
        "agents.rebase_abort",
        "agents.rebase_status",
        "agents.recover_conversation",
        "agents.resources",
        "agents.resume",
        "agents.review",
        "agents.send",
        "agents.test",
        "agents.usage",
    ];

    #[test]
    fn every_agent_and_folder_method_is_listed_once() {
        let declared: Vec<&str> = crate::routes::declared()
            .methods
            .into_iter()
            .filter(|method| method.starts_with("agents.") || method.starts_with("folders."))
            .collect();
        for method in &declared {
            let listed = APP_ONLY.iter().chain(SHARED).filter(|m| *m == method);
            assert_eq!(listed.count(), 1, "decide who may call {method}");
        }
        for method in APP_ONLY.iter().chain(SHARED) {
            assert!(declared.contains(method), "{method} is no longer declared");
        }
    }

    #[test]
    fn only_the_app_channel_is_allowed() {
        use ClientKind::{App, Cli, Dev, Mcp, Test};
        let instances = ["prod", "accept", "dev", "test-x"];
        // Which of the instances above allow each client on channel 0 and on channel 1.
        let table = [
            (App, [[false; 4], [true; 4]]),
            (Cli, [[false; 4]; 2]),
            (Mcp, [[false; 4]; 2]),
            (Dev, [[false, false, true, true]; 2]),
            (Test, [[false, false, false, true]; 2]),
        ];
        for (client, channels) in table {
            for (channel, expected) in channels.iter().enumerate() {
                for (name, expected) in instances.iter().zip(expected) {
                    let instance = Instance::parse(name).expect("instance");
                    let channel = channel as u32;
                    assert_eq!(
                        allowed("agents.set_title", channel, Some(client), &instance),
                        *expected,
                        "{client:?} channel {channel} {name}"
                    );
                    assert!(allowed("agents.get", channel, Some(client), &instance));
                }
            }
        }
        let instance = Instance::parse("test-x").expect("instance");
        assert!(!allowed("agents.set_title", 1, None, &instance));
    }
}
