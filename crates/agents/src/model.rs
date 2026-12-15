// crates/agents/src/model.rs
use crate::state::{AgentState, CloseHow};
use devbox_protocol::domain_error;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Attention {
    pub kind: String,
    pub message: String,
    pub at_ms: i64,
    // Snapshot of the activity epoch at creation. Unrelated later task updates keep it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub seq: Option<u64>,
    // A pane dialog can temporarily cover an idle task. Keep the notice it should return to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub previous_idle: Option<PreviousIdleAttention>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum PreviousIdleAttention {
    Absent,
    Notice {
        message: String,
        at_ms: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        seq: Option<u64>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FollowUp {
    pub at_ms: i64,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub instruction_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub delivery: Option<InstructionDelivery>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum InstructionDelivery {
    Pending,
    Delivered,
    Unknown,
    /// A first instruction devbox sends itself once the tool shows its prompt (`first_instruction`).
    Queued,
    /// A queued first instruction that will not be sent: the tool got another one first, or ended.
    NotSent,
}

/// How the task's prompt reaches a tool that takes no prompt argument (see `first_instruction`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FirstInstruction {
    pub delivery: InstructionDelivery,
    /// When `delivery` last changed.
    pub at_ms: i64,
    /// Why it was not sent, where the task's own record does not show it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reason: Option<FirstInstructionReason>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum FirstInstructionReason {
    /// The daemon was not running for part of the launch, and came back to a pane that may
    /// already have had a prompt typed into it.
    Unobserved,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentTask {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub profile: String,
    pub base_branch: String,
    pub branch: Option<String>,
    pub worktree_path: Option<String>,
    pub workdir: String,
    pub session_id: Option<String>,
    pub terminal_id: Option<String>,
    // The owned terminal can outlive the tool. Review alone does not imply exit.
    #[serde(default)]
    pub tool_exited: bool,
    pub state: AgentState,
    pub reason: Option<String>,
    pub attention: Option<Attention>,
    pub port: u16,
    pub prompt: String,
    pub follow_ups: Vec<FollowUp>,
    pub tokens: Option<Tokens>,
    #[serde(default)]
    pub tokens_truncated: bool,
    // Monotonic activity epoch rejects terminal observations captured before hooks/input.
    #[serde(default)]
    pub activity_seq: u64,
    pub pr_url: Option<String>,
    pub closed_how: Option<CloseHow>,
    pub created_ms: i64,
    pub updated_ms: i64,
    pub closed_ms: Option<i64>,
    #[serde(default)]
    pub closed_commits: Option<u32>,
    #[serde(default)]
    pub closed_head_oid: Option<String>,
    /// The commit a merge close made on the base branch: the merge or squash commit, or the rebased
    /// head. Recorded with the close itself; tasks merged before it was recorded have none.
    #[serde(default)]
    pub closed_merge_oid: Option<String>,
    #[serde(default)]
    pub cleanup_error: Option<String>,
    /// When the current launch started, until its tool says it reads its input. Only pi says so,
    /// through devbox's extension, so other tools never have it.
    #[serde(default)]
    pub starting_since_ms: Option<i64>,
    /// The delivery of the task's prompt as its first instruction, for a tool that takes no
    /// prompt argument (Antigravity). Tasks of the other tools, and ones started without a
    /// prompt, have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub first_instruction: Option<FirstInstruction>,
}

impl AgentTask {
    pub(crate) fn waiting_from_idle_output(&self) -> bool {
        self.state == AgentState::Waiting
            && self.attention.as_ref().is_some_and(|attention| {
                attention.kind == "output" && attention.previous_idle.is_some()
            })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateAgentTask {
    pub project_id: String,
    pub title: String,
    pub profile: String,
    pub base_branch: Option<String>,
    pub worktree: bool,
    pub prompt: String,
    /// The name of the new branch without its `agent/` prefix. Left out, the name comes from the
    /// title and gets a number when it is taken. Given, it is used exactly or refused with
    /// `agents.branch_exists`; only a task with a work folder has a branch to name.
    #[serde(default)]
    #[ts(optional)]
    pub branch: Option<String>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListAgents {
    pub include_closed_hours: Option<u32>,
    #[serde(default)]
    #[ts(optional)]
    pub after_id: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct GetAgent {
    pub id: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ConversationAction {
    StartNew,
    Archive,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecoverConversation {
    pub id: String,
    pub updated_ms: i64,
    pub action: ConversationAction,
}
#[derive(Debug, Serialize, Deserialize, TS)]
pub struct AgentsList {
    pub rev: String,
    pub items: Vec<AgentTask>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "nextAfterId"
    )]
    #[ts(optional)]
    pub next_after_id: Option<String>,
}
#[derive(Debug, Serialize, Deserialize, TS)]
pub struct AgentProfiles {
    pub items: Vec<crate::profile::ToolProfile>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentEventParams {
    pub agent_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub launch_id: Option<String>,
    pub source: crate::hooks::HookSource,
    pub payload: String,
    pub code: Option<i32>,
}
#[derive(Debug, Serialize, Deserialize, TS)]
pub struct AgentsChanged {
    pub rev: String,
    pub id: String,
}
#[derive(Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentsAttention {
    pub id: String,
    pub state: AgentState,
    pub message: String,
    // Same occurrence as agents.list, including when that snapshot arrives first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub at_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub project_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SendToAgent {
    pub id: String,
    pub text: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReviewExpect {
    pub head_oid: String,
    #[ts(optional)]
    pub base_oid: Option<String>,
    #[ts(optional)]
    pub unmerged_commits: Option<u32>,
    #[serde(default)]
    #[ts(optional)]
    pub discard_fingerprint: Option<String>,
}
fn merge_expect<'de, D: serde::Deserializer<'de>>(d: D) -> Result<ReviewExpect, D::Error> {
    let expect = ReviewExpect::deserialize(d)?;
    if expect.head_oid.is_empty() || expect.base_oid.as_ref().is_none_or(String::is_empty) {
        return Err(serde::de::Error::custom(
            "expect.headOid and expect.baseOid are required",
        ));
    }
    Ok(expect)
}
fn discard_expect<'de, D: serde::Deserializer<'de>>(d: D) -> Result<ReviewExpect, D::Error> {
    let expect = ReviewExpect::deserialize(d)?;
    if expect.head_oid.is_empty() || expect.unmerged_commits.is_none() {
        return Err(serde::de::Error::custom(
            "expect.headOid and expect.unmergedCommits are required",
        ));
    }
    Ok(expect)
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum MergeKind {
    Merge,
    Squash,
    Rebase,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MergeAgent {
    pub id: String,
    pub strategy: MergeKind,
    pub message: Option<String>,
    #[serde(deserialize_with = "merge_expect")]
    #[ts(type = "ReviewExpect & { baseOid: string }")]
    pub expect: ReviewExpect,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PrAgent {
    pub id: String,
    pub title: Option<String>,
    pub body: Option<String>,
    #[serde(deserialize_with = "merge_expect")]
    #[ts(type = "ReviewExpect & { baseOid: string }")]
    pub expect: ReviewExpect,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiscardAgent {
    pub id: String,
    #[serde(deserialize_with = "discard_expect")]
    #[ts(type = "ReviewExpect & { unmergedCommits: number }")]
    pub expect: ReviewExpect,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CleanupCandidates {
    pub project_id: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CleanupAgents {
    pub project_id: String,
    pub worktrees: Vec<String>,
    pub branches: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CleanupOptions {
    pub worktrees: Vec<String>,
    pub branches: Vec<String>,
    /// The listed work folders and branches of tasks that closed by squash or PR and whose
    /// automatic cleanup failed: the branch's own commits are not on the base branch, though what
    /// they changed is there or in the PR. Listed only while the rest of the rule holds (Ruling 60).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub off_base: Vec<String>,
    /// Work folders of closed tasks that pass every other check but hold initialized submodules.
    /// Git removes such a folder only with force, which devbox never uses, so neither it nor its
    /// branch is offered: the list names it with how to remove it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub submodules: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentChanges {
    pub base: String,
    pub ahead: u32,
    pub behind: u32,
    pub head_oid: String,
    pub base_oid: String,
    pub files: Vec<devbox_git::FileChange>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct AgentPatch {
    pub patch: String,
    pub truncated: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct AgentCommits {
    pub items: Vec<devbox_git::Commit>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SubmoduleState {
    None,
    Present,
    Unknown,
}

impl SubmoduleState {
    pub(crate) fn blocks_discard(self) -> bool {
        !matches!(self, Self::None)
    }
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Present => "present",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DiscardCheck {
    pub unmerged_commits: u32,
    pub dirty_files: u32,
    pub head_oid: String,
    pub fingerprint: Option<String>,
    /// True when `submodules != SubmoduleState::None`; kept for callers that only check the gate.
    pub has_submodules: bool,
    /// Three-state submodule check: initialized submodules (`present`), check failed (`unknown`),
    /// or clear (`none`). Both `present` and `unknown` block discard; part of the fingerprint.
    pub submodules: SubmoduleState,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
pub struct GetAgentPatch {
    pub id: String,
    pub path: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum RebaseResult {
    Done,
    Conflict,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct AgentRebase {
    pub result: RebaseResult,
    pub files: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct AgentRebaseStatus {
    pub owned: bool,
    pub files: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentTest {
    pub run_id: String,
}

domain_error! {
    pub enum AgentsError {
        TitleInvalid = "agents.title_invalid",
        SlugExhausted = "agents.slug_exhausted",
        NotFound { id: String } = "agents.not_found",
        ProjectNotFound { id: String } = "agents.project_not_found",
        ProfileNotFound { id: String } = "agents.profile_not_found",
        BadState { state: String } = "agents.bad_state",
        WorktreeDirty { files: Vec<String> } = "agents.worktree_dirty",
        WorktreeChangesHidden = "agents.worktree_changes_hidden",
        BaseDirty { files: Vec<String> } = "agents.base_dirty",
        BaseNotCheckedOut { branch: String } = "agents.base_not_checked_out",
        Conflict { files: Vec<String> } = "agents.conflict",
        UnmergedCommits { count: u32 } = "agents.unmerged_commits",
        GhMissing = "agents.gh_missing",
        NotRepo = "agents.not_repo",
        StateChanged { head: String, base: String, unmerged: u32 } = "agents.state_changed",
        OperationInProgress = "agents.operation_in_progress",
        UnsafeWorktree = "agents.unsafe_worktree",
        BranchExists { branch: String } = "agents.branch_exists",
        WorktreeAddPartial { branch: String, path: String, path_exists: bool, branch_exists: Option<bool>, worktree_registered: Option<bool> } = "agents.worktree_add_partial",
        InvalidInput = "agents.invalid_input",
        SessionMissing = "agents.session_missing",
        SessionMetadata { diagnostic: crate::tracker::Diagnostic } = "agents.session_metadata",
        InputTooLarge { limit_bytes: u32 } = "agents.input_too_large",
        ControlCharacters = "agents.control_characters",
        PrTitleTooLong { limit_bytes: u32 } = "agents.pr_title_too_long",
        SquashMessageTooLong { limit_bytes: u32 } = "agents.squash_message_too_long",
        TeardownCommandTooLong { limit_bytes: u32 } = "agents.teardown_command_too_long",
        TeardownCommandInvalid = "agents.teardown_command_invalid",
        // Which `[agent] teardown` command failed (1-based) and its exit code, `None` when it was
        // killed or timed out. Its text stays out; the user reads it in the file.
        TeardownFailed { index: u32, exit_code: Option<i32> } = "agents.teardown_failed",
        // A work folder with initialized submodules: Git removes it only with force, which devbox
        // never uses. `path` is the folder, for the command that removes it.
        WorktreeHasSubmodules { path: String } = "agents.worktree_has_submodules",
        DeliveryUnknown = "agents.delivery_unknown",
        AwaitingInput = "agents.awaiting_input",
        ToolStarting = "agents.tool_starting",
        ClaudeConversationUnavailable = "agents.claude_conversation_unavailable",
        ResumeUnavailable = "agents.resume_unavailable",
        ReviewUnavailable = "agents.review_unavailable",
        DiscardSnapshotUnavailable { reason: String } = "agents.discard_snapshot_unavailable",
        ListChanged = "agents.list_changed",
        ProjectTrustRequired { id: String } = "agents.project_trust_required",
        ToolMissing { command: String } = "agents.tool_missing",
        // The profile's tool family keeps its connection beside the task's work folder, so a task
        // without one is refused before anything starts. `tool` is the profile's label.
        WorkFolderRequired { tool: String } = "agents.work_folder_required",
        // A folder of the hooks folder's name is beside the work folder and is not this task's.
        // `path` is that folder, for the user to remove or rename.
        HooksFolderExists { path: String } = "agents.hooks_folder_exists",
        // The prompt of a task whose tool gets it pasted starts with `!` or `/`, which the tool
        // would run as a shell or tool command. `tool` is the profile's label.
        FirstInstructionCommand { tool: String } = "agents.first_instruction_command",
        // The prompt of a `promptArg` profile that gets it as an argument of its own (`""` or a
        // separate flag) starts with `-`, which the tool could read as an option. `tool` is the
        // profile's label.
        PromptOption { tool: String } = "agents.prompt_option",
        // `[agent] copy` failed while copying a project file into the new work folder.
        CopyFailed { path: Option<String>, reason: String } = "agents.copy_failed",
        // Pre-send tmux session lookup or pane capture failed before any input left devbox.
        PaneCaptureUnavailable = "agents.pane_capture_unavailable",
        // Exact exit command (`exit`, `quit`, `:q`) blocked on opencode sends so the session is
        // not terminated unexpectedly.
        ExitCommandBlocked { command: String } = "agents.exit_command_blocked",
    }
}

pub(crate) fn project_trust_failure(
    error: devbox_protocol::Fail<devbox_projects::ProjectsError>,
) -> devbox_protocol::Fail<AgentsError> {
    match error {
        devbox_protocol::Fail::Domain(devbox_projects::ProjectsError::TrustRequired { id }) => {
            AgentsError::ProjectTrustRequired { id }.into()
        }
        devbox_protocol::Fail::Domain(devbox_projects::ProjectsError::NotFound { id }) => {
            AgentsError::ProjectNotFound { id }.into()
        }
        other => devbox_protocol::Fail::Internal(format!(
            "project configuration authorization: {other:?}"
        )),
    }
}

pub fn git_failure(error: devbox_git::GitError) -> devbox_protocol::Fail<AgentsError> {
    use devbox_git::GitError as G;
    use devbox_protocol::Fail;
    let domain = match error {
        G::BaseDirty { files } => AgentsError::BaseDirty { files },
        G::WorktreeDirty { files } => AgentsError::WorktreeDirty { files },
        G::WorktreeChangesHidden => AgentsError::WorktreeChangesHidden,
        G::BaseNotCheckedOut { branch } => AgentsError::BaseNotCheckedOut { branch },
        G::Conflict { files } => AgentsError::Conflict { files },
        G::GhMissing => AgentsError::GhMissing,
        G::NotRepo => AgentsError::NotRepo,
        G::InvalidInput => AgentsError::InvalidInput,
        G::OperationInProgress => AgentsError::OperationInProgress,
        G::UnsafeWorktree => AgentsError::UnsafeWorktree,
        G::BranchExists { branch } => AgentsError::BranchExists { branch },
        G::WorktreeAddPartial {
            branch,
            path,
            path_exists,
            branch_exists,
            worktree_registered,
            cause,
        } => {
            // Keep remaining resources actionable; the underlying process/IO cause stays in logs.
            tracing::error!(?cause, "partial agent worktree creation");
            AgentsError::WorktreeAddPartial {
                branch,
                path,
                path_exists,
                branch_exists,
                worktree_registered,
            }
        }
        other => return Fail::Internal(format!("agent git operation: {other:?}")),
    };
    Fail::Domain(domain)
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod tests;

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
pub struct AgentUsage {
    pub tokens: Option<Tokens>,
    pub truncated: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentGitStat {
    pub id: String,
    pub changed_files: u32,
    #[serde(default)]
    pub added: u32,
    #[serde(default)]
    pub removed: u32,
    pub ahead: u32,
    pub behind: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct AgentGitStats {
    pub items: Vec<AgentGitStat>,
    #[serde(default)]
    pub failures: Vec<AgentGitFailure>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct AgentGitFailure {
    pub id: String,
    pub code: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentResource {
    pub id: String,
    pub cpu_percent: Option<f64>,
    pub memory_bytes: Option<u64>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct AgentResources {
    pub items: Vec<AgentResource>,
}
