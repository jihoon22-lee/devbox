use crate::state::{AgentState, CloseHow};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub use crate::{chat::model::ChatSummary, error::*};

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
    /// The position of the conversation's request that this `input` notice asks for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub request: Option<u64>,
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
        kind: Option<String>,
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
    /// Total reported by the tool for this session, in billionths of a US dollar.
    /// A tool can provide a catalog estimate. No local rate or billing assumption.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reported_cost_nano_usd: Option<u64>,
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

/// Where a task works. `project_id` only groups it in lists and gives it no rights by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TaskLocation {
    /// A folder of its own that devbox made for the task.
    Managed,
    /// A folder the user picked.
    Directory,
    /// The registered project's own folder.
    Project,
    /// A work folder and branch devbox made from the project.
    Worktree,
}

/// How a task's tool is run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum AgentMode {
    /// A command-line tool in a terminal.
    #[default]
    Cli,
    /// A conversation the daemon holds with the tool.
    Chat,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentTask {
    pub id: String,
    /// The project the task is listed under. Ask `owner_project` for rights.
    pub project_id: Option<String>,
    pub title: String,
    pub profile: String,
    pub base_branch: Option<String>,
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
    #[serde(default)]
    pub mode: AgentMode,
    /// What the conversation of a `chat` task is doing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub chat: Option<ChatSummary>,
    /// The task whose conversation this one carries on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub continues: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub delegated_by: Option<String>,
    /// The task was a conversation and moved to a terminal. What was said before is still stored.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub was_chat: bool,
    /// The conversation began outside of Devbox. A task that carries it on has this too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub imported: bool,
    /// Where the task works.
    // No default: a record the upgrade missed is a read error, not a guess. Kept last, so a
    // record written again keeps the key where the upgrade put it.
    pub location: TaskLocation,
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
/// `agents.rebase`.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RebaseAgent {
    pub id: String,
    /// The user confirmed ending what still runs (`agents.work_running`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub stop_running: bool,
    /// `state` of the `agents.work_running` the user confirmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub confirmed: Option<String>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub plan: Option<String>,
}
pub use crate::task_info::AgentsList;
#[derive(Default, Debug, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentProfiles {
    pub items: Vec<crate::profile::ToolProfile>,
    /// Profile IDs whose command can change the destination or resume another conversation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<String>>", optional)]
    pub handover_blocked: Vec<String>,
    /// CLI handover needs separate confirmation of folder settings for these profile IDs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<String>>", optional)]
    pub terminal_folder_warning: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, TS)]
pub struct HandoverFile {
    pub path: String,
    pub status: devbox_git::ChangeStatus,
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
    // An idle conversation can have a failed turn. Do not infer it from the text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub kind: Option<String>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub request: Option<u64>,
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
    /// The user confirmed ending what still runs (`agents.work_running`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub stop_running: bool,
    /// `state` of the `agents.work_running` the user confirmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub confirmed: Option<String>,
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
    /// The user confirmed ending what still runs (`agents.work_running`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub stop_running: bool,
    /// `state` of the `agents.work_running` the user confirmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub confirmed: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiscardAgent {
    pub id: String,
    #[serde(deserialize_with = "discard_expect")]
    #[ts(type = "ReviewExpect & { unmergedCommits: number }")]
    pub expect: ReviewExpect,
    /// The user confirmed ending what still runs (`agents.work_running`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(as = "Option<bool>", optional)]
    pub stop_running: bool,
    /// `state` of the `agents.work_running` the user confirmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub confirmed: Option<String>,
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
    /// Work folders that would be offered but something is inside; neither they nor their
    /// branches are.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub in_use: Vec<crate::in_use::UsedFolder>,
}
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentChanges {
    pub base: String,
    pub ahead: u32,
    pub behind: u32,
    pub head_oid: String,
    pub base_oid: String,
    /// Where the task's work folder lies in its repository, without the last `/`; "" at the root.
    /// The paths of `files` are relative to the repository's root. A path relative to the work
    /// folder, as a conversation has it, is found among them behind this one.
    // A review that was frozen before this field has none.
    #[serde(default)]
    pub prefix: String,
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
