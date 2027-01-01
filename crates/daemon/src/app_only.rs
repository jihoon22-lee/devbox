//! Methods only the app's own channel may call, so a shell or an MCP client cannot.
use devbox_core::Instance;
use devbox_protocol::message::ClientKind;

pub(crate) const APP_ONLY: &[&str] = &[
    "workflows.list",
    "workflows.save",
    "workflows.definition",
    "workflows.revision",
    "workflows.preview",
    "workflows.start",
    "workflows.run",
    "workflows.pause",
    "workflows.resume",
    "workflows.cancel",
    "workflows.confirm",
    "workflows.automation_preview",
    "workflows.grant",
    "workflows.grants",
    "workflows.revoke",
    "workflows.automation_status",
    "api.mcp_apps_connect",
    "connections.list",
    "connections.save",
    "connections.remove",
    "connections.probe",
    "connections.history",
    "connections.task",
    "connections.remote",
    "connections.fetch",
    "connections.preview",
    "connections.send",
    "connections.cancel",
    "connections.replay",
    "workspaces.list",
    "workspaces.status",
    "workspaces.save",
    "workspaces.prepare",
    "workspaces.remove",
    "agents.compare",
    "lsp.semantic",
    "observe.task_resources",
    "observe.termination_status",
    "agents.bundles",
    "agents.bundle",
    "agents.save_bundle",
    "agents.delete_bundle",
    "agents.link_task",
    "agents.task_links",
    "agents.plan",
    "agents.set_plan",
    "agents.outline",
    "agents.criteria",
    "agents.set_criteria",
    "runtime.evidence",
    "runtime.lineage",
    "runtime.recheck",
    "agents.pins",
    "agents.pin_detail",
    "agents.change_pin",
    "agents.attention",
    "agents.snooze",
    "agents.mark_read",
    "agents.attach",
    "agents.attachment",
    "agents.attachments",
    "agents.attachment_remove",
    "agents.capabilities",
    "agents.child_result",
    "agents.children",
    "agents.close",
    "agents.compact",
    "agents.configure",
    "agents.conversation",
    "agents.delegation",
    "agents.deleted",
    "agents.folder_workers",
    "agents.history",
    "agents.history_delete",
    "agents.history_keep",
    "agents.history_keep_set",
    "agents.import_candidates",
    "agents.import_session",
    "agents.interrupt",
    "agents.news_taken",
    "agents.past",
    "agents.preset_delete",
    "agents.preset_save",
    "agents.presets",
    "agents.queue",
    "agents.reopen",
    "agents.respond",
    "agents.set_delegation",
    "agents.set_title",
    "agents.start",
    "agents.started",
    "agents.handover_changes",
    "agents.submit",
    "agents.timeline",
    "agents.terminal_plan",
    "agents.to_terminal",
    "agents.turn_changes",
    "folders.changes",
    "folders.find",
    "folders.open",
    "folders.patch",
    "folders.read",
    "folders.tree",
    // A client that may ask for one can try values until its own text comes back masked.
    "logs.quote",
    "notes.capture_status",
    "notes.database_create",
    "notes.database_update",
    "notes.images_current",
    "notes.insert",
    "notes.insert_preview",
    "notes.row_attach",
    "notes.row_create",
    "notes.row_update",
    // What a personal schedule runs is what the user confirmed in the app.
    "runtime.schedule_use",
    "secrets.mask",
];

/// Topics whose events carry the text of a conversation or say which past tasks were deleted.
pub(crate) const APP_ONLY_TOPICS: &[&str] = &[
    "workflows.changed",
    "connections.changed",
    "agents.bundles_changed",
    "agents.history_deleted",
    "agents.timeline_changed",
    "workspaces.changed",
    "agents.pins_changed",
];

/// Every method outside `APP_ONLY` is true. A listed one needs the app: its renderer (channel 0 is
/// the native side), the browser development screen, or a test client.
pub(crate) fn allowed(
    method: &str,
    channel: u32,
    client: Option<ClientKind>,
    instance: &Instance,
) -> bool {
    !APP_ONLY.contains(&method) || is_app(channel, client, instance)
}

/// The same rule for a topic.
pub(crate) fn subscribes(
    topic: &str,
    channel: u32,
    client: Option<ClientKind>,
    instance: &Instance,
) -> bool {
    !APP_ONLY_TOPICS.contains(&topic) || is_app(channel, client, instance)
}

pub(crate) fn is_app(channel: u32, client: Option<ClientKind>, instance: &Instance) -> bool {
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

    /// The agent, folder and personal schedule methods every client may call. A new one goes here
    /// or in `APP_ONLY`.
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
        "runtime.schedule_preview",
    ];

    #[test]
    fn mcp_app_approvals_require_the_private_app_channel() {
        let instance = Instance::parse("prod").expect("instance");
        for kind in [
            ClientKind::Cli,
            ClientKind::Mcp,
            ClientKind::Test,
            ClientKind::Dev,
        ] {
            assert!(!allowed("api.mcp_apps_connect", 1, Some(kind), &instance));
        }
        assert!(!allowed(
            "api.mcp_apps_connect",
            0,
            Some(ClientKind::App),
            &instance
        ));
        assert!(allowed(
            "api.mcp_apps_connect",
            1,
            Some(ClientKind::App),
            &instance
        ));
        assert!(allowed(
            "api.mcp_connect",
            1,
            Some(ClientKind::Cli),
            &instance
        ));
    }

    #[test]
    fn bundles_and_task_links_stay_on_the_app_channel() {
        let names = [
            "agents.bundles",
            "agents.bundle",
            "agents.save_bundle",
            "agents.delete_bundle",
            "agents.link_task",
            "agents.task_links",
        ];
        let instance = Instance::parse("prod").expect("instance");
        for client in [ClientKind::Cli, ClientKind::Mcp] {
            for name in names {
                assert!(!allowed(name, 1, Some(client), &instance));
            }
            assert!(!subscribes(
                "agents.bundles_changed",
                1,
                Some(client),
                &instance
            ));
        }
    }

    #[test]
    fn observation_details_stay_in_the_app() {
        for method in [
            "agents.compare",
            "lsp.semantic",
            "observe.task_resources",
            "observe.termination_status",
        ] {
            assert!(APP_ONLY.contains(&method));
        }
    }

    #[test]
    fn handover_queries_are_private() {
        for name in ["agents.started", "agents.handover_changes"] {
            assert!(APP_ONLY.contains(&name));
        }
    }

    #[test]
    fn every_agent_folder_and_schedule_method_is_listed_once() {
        let declared = crate::routes::declared().methods;
        let areas = [
            "agents.",
            "folders.",
            "runtime.schedule_",
            "workspaces.",
            "workflows.",
            "connections.",
        ];
        let decided = declared.iter().filter(|method| {
            matches!(**method, "api.mcp_apps_connect" | "secrets.mask")
                || areas.iter().any(|area| method.starts_with(area))
        });
        for method in decided {
            let listed = APP_ONLY.iter().chain(SHARED).filter(|m| *m == method);
            assert_eq!(listed.count(), 1, "decide who may call {method}");
        }
        let all = crate::routes::declared().methods;
        for method in APP_ONLY.iter().chain(SHARED) {
            assert!(all.contains(method), "{method} is no longer declared");
        }
    }

    #[test]
    fn every_agent_topic_is_listed_once() {
        /// What every client may subscribe to.
        const SHARED_TOPICS: &[&str] = &["agents.changed", "agents.attention"];
        let declared: Vec<&str> = crate::routes::declared()
            .topics
            .into_iter()
            .filter(|topic| {
                topic.starts_with("agents.")
                    || topic.starts_with("workspaces.")
                    || topic.starts_with("workflows.")
                    || topic.starts_with("connections.")
            })
            .collect();
        for topic in &declared {
            let listed = APP_ONLY_TOPICS
                .iter()
                .chain(SHARED_TOPICS)
                .filter(|t| *t == topic);
            assert_eq!(listed.count(), 1, "decide who may subscribe to {topic}");
        }
        for topic in APP_ONLY_TOPICS.iter().chain(SHARED_TOPICS) {
            assert!(declared.contains(topic), "{topic} is no longer declared");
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
