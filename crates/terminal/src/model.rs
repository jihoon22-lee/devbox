pub use devbox_core::config::TerminalProfile;
use devbox_protocol::domain_error;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Maximum Unicode scalar values stored in a terminal title.
pub const MAX_TITLE_CHARS: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SessionKind {
    Shell,
    Agent,
}
devbox_core::sql_text_enum!(SessionKind { Shell = "shell", Agent = "agent" });
/// How a shell was opened. Sessions from older versions and agent terminals have none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SessionOrigin {
    Direct,
    Launch,
}
devbox_core::sql_text_enum!(SessionOrigin { Direct = "direct", Launch = "launch" });
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TerminalSession {
    pub id: String,
    pub project_id: Option<String>,
    pub title: String,
    pub cwd: String,
    pub kind: SessionKind,
    pub alive: bool,
    pub command: String,
    pub created_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub origin: Option<SessionOrigin>,
    /// Where a live shell is now, for display; `cwd` stays where it started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub current_path: Option<String>,
}
#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SessionList {
    pub rev: String,
    pub items: Vec<TerminalSession>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub next_after_id: Option<String>,
}
#[derive(Debug, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ListSessions {
    pub project_id: Option<String>,
    #[serde(default)]
    #[ts(optional)]
    pub after_id: Option<String>,
}
#[derive(Debug, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CreateSession {
    pub project_id: Option<String>,
    pub cwd: Option<String>,
    pub title: Option<String>,
    pub command: Option<String>,
    pub attach_zellij: Option<String>,
}
#[derive(Debug, Deserialize, Serialize, TS)]
pub struct RenameSession {
    pub id: String,
    pub title: String,
}
#[derive(Debug, Deserialize, Serialize, TS)]
pub struct SessionDirectory {
    pub id: String,
}
#[derive(Debug, Deserialize, Serialize, TS)]
pub struct CurrentDirectory {
    /// Absolute, with symbolic links resolved.
    pub path: String,
}
#[derive(Debug, Deserialize, Serialize, TS)]
pub struct CloseSession {
    pub id: String,
}
#[derive(Debug, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SessionLink {
    pub project_id: Option<String>,
}
#[derive(Debug, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SetSessionProject {
    pub id: String,
    /// `null` removes the link.
    pub project_id: Option<String>,
    /// The link the caller was looking at.
    pub expect: SessionLink,
    /// The user confirmed a shell whose origin is unknown.
    #[serde(default)]
    pub confirmed: bool,
}
#[derive(Debug, Serialize, Deserialize, TS)]
pub struct ZellijSessions {
    pub items: Vec<String>,
}
#[derive(Debug, Serialize, Deserialize, TS)]
pub struct TerminalProfiles {
    pub items: Vec<TerminalProfile>,
}
#[derive(Debug, Serialize, Deserialize, TS)]
pub struct TerminalChanged {
    pub rev: String,
}
#[derive(Debug, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AttachSession {
    pub id: String,
    pub cols: u16,
    pub rows: u16,
    pub read_only: bool,
}
#[derive(Debug, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TerminalAttached {
    pub stream_id: u32,
    pub cols: u16,
    pub rows: u16,
    /// This attachment accepts input and its tmux server is 3.5 or newer, so the app may
    /// send Shift+Enter as an extended key: a program that did not ask for extended keys still
    /// gets Enter. Older tmux drops it there, so the app then leaves Shift+Enter as plain Enter.
    pub extended_keys: bool,
    // Only writable attachments supporting terminal.wait_input advertise this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub input_drain: Option<bool>,
}
#[derive(Debug, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WaitTerminalInput {
    pub stream_id: u32,
}
#[derive(Debug, Deserialize, Serialize, TS)]
pub struct TerminalInputDrained {
    // The PTY peer queue was empty after FIN. This does not confirm command execution.
    pub drained: bool,
}
#[derive(Debug, Deserialize, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ResizeStream {
    pub stream_id: u32,
    pub cols: u16,
    pub rows: u16,
}
domain_error! {
    pub enum TerminalError {
        CommandTooLong { limit_bytes: u32 } = "terminal.command_too_long",
        CommandInvalid = "terminal.command_invalid",
        InvalidCursor = "terminal.invalid_cursor",
        ListChanged = "terminal.list_changed",
        TitleTooLong { limit: u16 } = "terminal.title_too_long",
        InvalidSize { cols: u16, rows: u16 } = "terminal.invalid_size",
        StreamUnavailable {} = "terminal.stream_unavailable",
        NotFound { id: String } = "terminal.not_found",
        ProjectNotFound { id: String } = "terminal.project_not_found",
        CwdInvalid { path: String } = "terminal.cwd_invalid",
        AgentOwned = "terminal.agent_owned",
        LaunchOwned = "terminal.launch_owned",
        OriginUnconfirmed = "terminal.origin_unconfirmed",
        StateChanged { project_id: Option<String> } = "terminal.state_changed",
    }
}
#[cfg(test)]
mod tests {
    use super::TerminalAttached;
    use ts_rs::TS;
    #[test]
    fn attach_result_names_extended_keys_the_way_the_app_reads_it() {
        let attached = TerminalAttached {
            stream_id: 3,
            cols: 80,
            rows: 24,
            extended_keys: true,
            input_drain: None,
        };
        assert_eq!(
            serde_json::to_value(&attached).expect("attach JSON"),
            serde_json::json!({"streamId": 3, "cols": 80, "rows": 24, "extendedKeys": true})
        );
        let decl = TerminalAttached::decl(&ts_rs::Config::new());
        assert!(decl.contains("extendedKeys: boolean"), "{decl}");
        assert!(decl.contains("inputDrain?: boolean"), "{decl}");
        let old = serde_json::to_string(&attached).expect("older reply");
        let mut writer: TerminalAttached = serde_json::from_str(&old).expect("older daemon");
        assert_eq!(writer.input_drain, None);
        writer.input_drain = Some(true);
        let json = serde_json::to_value(&writer).expect("writable attach");
        assert_eq!(json["inputDrain"], true);
    }
}
