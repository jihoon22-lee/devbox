use devbox_protocol::domain_error;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum LogSource {
    Run {
        run_id: String,
        // Present on output lines. A subscription names the whole run.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        attempt_id: Option<String>,
    },
    File {
        path: String,
    },
    Container {
        id: String,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum LogStream {
    Stdout,
    Stderr,
    System,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct LogLine {
    pub src: LogSource,
    pub ts: String,
    pub stream: LogStream,
    pub text: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(untagged)]
pub enum LogFrom {
    Tail(Tail),
    Offset { offset: u64 },
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Tail {
    Tail,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct LogFilter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub regex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub streams: Option<Vec<LogStream>>,
}
#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct OpenLogs {
    pub sources: Vec<LogSource>,
    pub from: LogFrom,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub filter: Option<LogFilter>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceCursor {
    pub source: LogSource,
    pub identity: String,
    pub stream: LogStream,
    pub offset: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SearchCursor {
    pub sources: Vec<SourceCursor>,
}
#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct SearchLogs {
    pub sources: Vec<LogSource>,
    pub query: String,
    #[serde(default)]
    pub regex: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub before: Option<SearchCursor>,
    pub limit: u32,
}
#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub items: Vec<LogLine>,
    pub next_cursor: Option<SearchCursor>,
}
// The types of a quote deliberately have no Debug implementation: they hold log lines that are not
// masked yet.
#[derive(Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct QuoteLogs {
    /// As on the screen: at most 200 lines and 256 KiB of text.
    pub lines: Vec<QuoteLine>,
    /// One for each source of the lines, at most 8.
    pub titles: Vec<QuoteTitle>,
    /// How many lines the app left out in front for those limits.
    pub skipped: u32,
}
#[derive(Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct QuoteLine {
    pub source: LogSource,
    /// The time as the screen shows it.
    pub at: String,
    pub stream: LogStream,
    pub text: String,
}
#[derive(Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct QuoteTitle {
    pub source: LogSource,
    pub title: String,
}
#[derive(Serialize, Deserialize, TS)]
pub struct LogQuote {
    pub text: String,
    /// The lines in `text`.
    pub lines: u32,
    /// `skipped` and the lines left out here because the text would be too long.
    pub omitted: u32,
    /// The masked places in `text`.
    pub masked: u32,
}
domain_error! {
    pub enum ObserveError {
        InvalidInput = "observe.invalid_input",
        StateChanged = "observe.state_changed",
        PermissionDenied = "observe.permission_denied",
        ProjectNotFound = "observe.project_not_found",
        SourceWithoutProject = "observe.source_without_project",
        InvalidRegex = "observe.invalid_regex",
        FileOutsideRoots = "observe.file_outside_roots",
        SourceUnavailable = "observe.source_unavailable",
        RunNotFound = "observe.run_not_found",
        InvalidCursor = "observe.invalid_cursor",
        LimitExceeded = "observe.limit_exceeded",
        StreamUnsupported = "observe.stream_unsupported",
        SecretsLocked = "secrets_locked",
        SecretKeyMismatch = "secrets.key_mismatch",
    }
}

#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResolveFileLocation {
    pub source: LogSource,
    pub path: String,
    pub line: u32,
    pub column: Option<u32>,
}
#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FileLocation {
    pub path: String,
    pub line: u32,
    pub column: u32,
}
