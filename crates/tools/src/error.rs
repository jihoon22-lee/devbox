devbox_protocol::domain_error! {
    pub enum ToolsError {
        InvalidInput = "tools.invalid_input",
        SupportFailed = "tools.support_failed",
        SupportTooLarge = "tools.support_too_large",
        DaemonRestarting = "daemon_restarting",
    }
}
