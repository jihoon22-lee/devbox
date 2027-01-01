use crate::{RunDef, RunOwner};
use devbox_projects::TrustPreviewStatus;
use devbox_protocol::domain_error;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum DefinitionSource {
    ProjectFile,
    ThisPc,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Definition {
    pub source: DefinitionSource,
    pub def: RunDef,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SaveTo {
    Project,
    ThisPc,
}

#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListRuns {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub owner: Option<RunOwner>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub cursor: Option<DefinitionCursor>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct DefinitionCursor {
    pub id: String,
    pub shadowed: bool,
}

#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DefinitionList {
    pub rev: String,
    pub defs: Vec<Definition>,
    pub shadowed: Vec<Definition>,
    pub runs: Vec<crate::Run>,
    pub trust: TrustPreviewStatus,
    pub next_cursor: Option<DefinitionCursor>,
}

#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DefineRun {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub owner: Option<RunOwner>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub project_id: Option<String>,
    pub def: RunDef,
    pub save_to: SaveTo,
    // Older project RPC callers that omit this keep their upsert semantics.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub expect: Option<DefineExpectation>,
    /// Personal only. Omitting this creates a new definition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub expected: Option<Definition>,
}

#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum DefineExpectation {
    Absent,
    Existing(Box<Definition>),
}

#[derive(Debug, Serialize, Deserialize, TS)]
pub struct DefineResult {
    pub rev: String,
    pub definition: Definition,
}

#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UndefineRun {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub owner: Option<RunOwner>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub project_id: Option<String>,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub expected: Option<Definition>,
}

#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeChange {
    pub rev: String,
    pub project_id: Option<String>,
}

domain_error! {
    pub enum RuntimeError {
        DefinitionExists { id: String } = "runtime.definition_exists",
        OutcomeUnknown = "runtime.outcome_unknown",
        StateChanged = "runtime.state_changed",
        DefinitionChanged = "runtime.definition_changed",
        DefInvalid { id: String, reason: String } = "runtime.def_invalid",
        ProjectNotFound { id: String } = "runtime.project_not_found",
        ProjectTrustRequired { id: String } = "projects.trust_required",
        ProjectConfigChanged { id: String } = "projects.trust_preview_stale",
        ProjectConfigInvalid { message: String } = "runtime.project_config_invalid",
        RunNotFound { id: String } = "runtime.run_not_found",
        RunUnreadable { id: String } = "runtime.run_unreadable",
        NotReady { id: String, run_id:String, attempt_id: Option<String> } = "runtime.not_ready",
        DependencyFailed { id: String, run_id:String, attempt_id:Option<String> } = "runtime.dependency_failed",
        DetectParse { file: String, message: String } = "runtime.detect_parse",
        DetectLimit { subject: String, limit: u32 } = "runtime.detect_limit",
        DetectIo { file: String, message: String } = "runtime.detect_io",
        InvalidCursor = "runtime.invalid_cursor",
        OwnerRequired = "runtime.owner_required",
        OwnerConflict = "runtime.owner_conflict",
        WindowsCopyBusy = "runtime.windows_copy_busy",
        WindowsCopyUnavailable = "runtime.windows_copy_unavailable",
        SecretsLocked = "secrets_locked",
        SecretKeyMismatch = "secrets.key_mismatch",
        SecretMissing { names: Vec<String> } = "runtime.secret_missing",
        // `[windows]` did not load: runs that need the Windows copy do not start.
        WindowsConfigInvalid { message: String } = "windows.config_invalid",
        // The Windows job holder was not ready, so the bootstrap ran no command.
        WindowsObserverUnavailable = "windows.observer_unavailable",
        FolderInvalid { path: String } = "runtime.folder_invalid",
        FolderPrivate { path: String } = "runtime.folder_private",
        // `path` is the folder that was stored.
        FolderChanged { id: String, path: String } = "runtime.folder_changed",
        DefinitionLimit { limit: u32 } = "runtime.definition_limit",
        // What the user confirms is no longer what is stored.
        ScheduleChanged { id: String } = "runtime.schedule_changed",
        ScheduleTooLarge = "runtime.schedule_too_large",
    }
}

#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct ExecutionFolder {
    pub path: String,
}
