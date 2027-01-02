pub mod bundles;
pub mod chat;
mod close;
pub mod command_path;
pub mod compare;
pub mod criteria;
pub mod delegation;
pub use delegation::news::{ChildNews, NewsKind, TakeNews};
pub use delegation::result::ChildState;
pub use delegation::settings::*;
pub use delegation::view::{AgentChild, AgentChildren, ChildResult, GetChild, RunningSeat};
mod error;
mod history;
pub mod hooks;
mod import;
mod inbox;
pub mod model;
pub mod opencode_config;
mod past;
pub mod pins;
pub mod plan;
pub mod plans;
pub mod plugin_event;
mod presets;
pub mod profile;
pub mod service;
pub mod shell_lookup;
pub mod start;
mod start_task;
pub mod state;
pub mod store;
pub mod task_info;
mod title;
pub mod tracker;
pub use actions::AgentTestSpec;
pub use chat::idle::ConversationSettings;
pub use chat::images::{
    AttachPiece, AttachState, AttachmentData, GetAttachment, ImageRefusal, WaitingImages,
};
pub use chat::model::*;
pub use chat::to_terminal::{MovedToTerminal, TerminalPlan, ToTerminal};
pub use chat::turn_changes::{GetTurnChanges, TurnChanges, TurnFile, TurnStep};
pub use chat::wire::*;
pub use chat::workflow;
pub use close::CloseAgent;
use devbox_core::Migration;
pub use devbox_harness::model::ItemStatus;
use devbox_protocol::{Exporter, method, topic};
pub use history::{
    DeleteHistory, DeletedHistory, DeletedIds, GetDeleted, GetHistory, GetKeep, HistoryEntry,
    HistoryFound, HistoryKeep, HistoryPage, HistoryPart, HistoryPlace, KeptHistory, KeptReason,
    SetKeep,
};
pub use import::{
    GetImportCandidates, ImportCandidate, ImportCandidates, ImportRefusal, ImportSession,
    ImportedSession,
};
pub use in_use::{FolderUser, FolderUserKind, UsedFolder};
pub use lifecycle::KnownTasks;
pub use limits::{contains_command_line, input as validate_input};
pub use model::*;
pub use past::{CarryOn, PastLeaves, PastReason, PastTask, TaskRef};
pub use presets::{AgentPreset, AgentPresets, DeletePreset, NoParams, SavePreset};
pub use service::{AgentRuntime, AgentsService};
pub use start_task::{StartAgentTask, StartBinding, StartTarget, StartedTask};
pub use title::{SetAgentTitle, TitleExpect};
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        domain: "agents",
        version: 1,
        sql: store::MIGRATION_1,
    },
    Migration {
        domain: "agents",
        version: 2,
        sql: store::MIGRATION_2,
    },
    Migration {
        domain: "agents",
        version: 3,
        sql: store::MIGRATION_3,
    },
    Migration {
        domain: "agents",
        version: 4,
        sql: store::MIGRATION_4,
    },
    Migration {
        domain: "agents",
        version: 5,
        sql: store::MIGRATION_5,
    },
    Migration {
        domain: "agents",
        version: 6,
        sql: store::MIGRATION_6,
    },
    Migration {
        domain: "agents",
        version: 7,
        sql: store::MIGRATION_7,
    },
    Migration {
        domain: "agents",
        version: 8,
        sql: store::MIGRATION_8,
    },
    Migration {
        domain: "agents",
        version: 9,
        sql: include_str!("agents_9.sql"),
    },
];
method!(pub AgentsCompare = "agents.compare", query, compare::CompareTasks => compare::Comparison, AgentsError);
method!(pub AgentsBundles = "agents.bundles", query, NoParams => bundles::BundleList, AgentsError);
method!(pub AgentsBundle = "agents.bundle", query, GetAgent => task_info::ContextBundle, AgentsError);
method!(pub AgentsSaveBundle = "agents.save_bundle", mutation, task_info::ContextBundle => bundles::BundleHeader, AgentsError);
method!(pub AgentsDeleteBundle = "agents.delete_bundle", mutation(always), bundles::DeleteBundle => devbox_protocol::Done, AgentsError);
method!(pub AgentsLinkTask = "agents.link_task", mutation, bundles::TaskLink => devbox_protocol::Done, AgentsError);
method!(pub AgentsTaskLinks = "agents.task_links", query, GetAgent => bundles::TaskLinks, AgentsError);
method!(pub AgentsPlan = "agents.plan", query, plans::GetPlan => plans::PlanView, AgentsError);
method!(pub AgentsSetPlan = "agents.set_plan", mutation, plans::EditPlan => devbox_protocol::Done, AgentsError);
method!(pub AgentsOutline = "agents.outline", query, plans::GetOutline => plans::Outline, AgentsError);
method!(pub AgentsCriteria = "agents.criteria", query, GetAgent => criteria::CriteriaView, AgentsError);
method!(pub AgentsSetCriteria = "agents.set_criteria", mutation, task_info::TaskCriteria => devbox_protocol::Done, AgentsError);
method!(pub AgentsPins = "agents.pins", query, NoParams => pins::PinsPage, AgentsError);
method!(pub AgentsPinDetail = "agents.pin_detail", query, pins::PinTarget => pins::PinRow, AgentsError);
method!(pub AgentsChangePin = "agents.change_pin", mutation, pins::ChangePin => devbox_protocol::Done, AgentsError);
method!(pub TaskAttention = "agents.attention", query, ListAgents => task_info::TaskInbox, AgentsError);
method!(pub AgentsSnooze = "agents.snooze", mutation, task_info::SnoozeTask => devbox_protocol::Done, AgentsError);
method!(pub AgentsMarkRead = "agents.mark_read", mutation, task_info::MarkRead => devbox_protocol::Done, AgentsError);
method!(pub AgentsPresets = "agents.presets", query, NoParams => AgentPresets, AgentsError);
method!(pub AgentsPresetSave = "agents.preset_save", mutation, SavePreset => AgentPreset, AgentsError);
method!(pub AgentsPresetDelete = "agents.preset_delete", mutation(reversible), DeletePreset => devbox_protocol::Done, AgentsError);
method!(pub AgentsHistory = "agents.history", query, GetHistory => HistoryPage, AgentsError);
method!(pub AgentsHistoryDelete = "agents.history_delete", mutation(always), DeleteHistory => DeletedHistory, AgentsError);
method!(pub AgentsDeleted = "agents.deleted", query, GetDeleted => DeletedIds, AgentsError);
method!(pub AgentsHistoryKeep = "agents.history_keep", query, GetKeep => HistoryKeep, AgentsError);
method!(pub AgentsHistoryKeepSet = "agents.history_keep_set", mutation(always), SetKeep => HistoryKeep, AgentsError);
method!(pub AgentsCreate = "agents.create", mutation, CreateAgentTask => AgentTask, AgentsError);
method!(pub AgentsStarted = "agents.started", query, StartAgentTask => Option<StartedTask>, AgentsError);
method!(pub AgentsHandoverChanges = "agents.handover_changes", query, GetAgent => Option<Vec<HandoverFile>>, AgentsError);
method!(pub AgentsChildren = "agents.children", query, GetAgent => AgentChildren, AgentsError);
method!(pub AgentsChildResult = "agents.child_result", query, GetChild => ChildResult, AgentsError);
method!(pub AgentsNewsTaken = "agents.news_taken", mutation, TakeNews => devbox_protocol::Done, AgentsError);
method!(pub AgentsDelegation = "agents.delegation", query, GetAgent => Delegation, AgentsError);
method!(pub AgentsSetDelegation = "agents.set_delegation", mutation, SetDelegation => Delegation, AgentsError);
method!(pub AgentsFolderWorkers = "agents.folder_workers", query, GetFolderWorkers => Vec<TaskRef>, AgentsError);
method!(pub AgentsStart = "agents.start", mutation, StartAgentTask => AgentTask, AgentsError);
method!(pub AgentsPast = "agents.past", query, GetAgent => PastTask, AgentsError);
method!(pub AgentsImportCandidates = "agents.import_candidates", query, GetImportCandidates => ImportCandidates, AgentsError);
method!(pub AgentsImportSession = "agents.import_session", mutation, ImportSession => ImportedSession, AgentsError);
method!(pub AgentsListMethod = "agents.list", query, ListAgents => AgentsList, AgentsError);
method!(pub AgentsGet = "agents.get", query, GetAgent => AgentTask, AgentsError);
method!(pub AgentsProfiles = "agents.profiles", query, devbox_protocol::system::PingParams => AgentProfiles, AgentsError);
method!(pub AgentsEvent = "agents.event", mutation, AgentEventParams => devbox_protocol::Done, AgentsError);
method!(pub AgentsSend = "agents.send", mutation, SendToAgent => AgentTask, AgentsError);
method!(pub AgentsResume = "agents.resume", mutation, ResumeAgent => AgentTask, AgentsError);
method!(pub AgentsRecoverConversation = "agents.recover_conversation", mutation, RecoverConversation => AgentTask, AgentsError);
method!(pub AgentsReview = "agents.review", mutation, GetAgent => AgentTask, AgentsError);
method!(pub AgentsRebase = "agents.rebase", mutation, RebaseAgent => AgentRebase, AgentsError);
method!(pub AgentsRebaseAbort = "agents.rebase_abort", mutation, GetAgent => AgentTask, AgentsError);
method!(pub AgentsRebaseStatus = "agents.rebase_status", query, GetAgent => AgentRebaseStatus, AgentsError);
method!(pub AgentsMerge = "agents.merge", mutation(always), MergeAgent => AgentTask, AgentsError);
method!(pub AgentsPr = "agents.pr", mutation(always), PrAgent => AgentTask, AgentsError);
method!(pub AgentsDiscardCheck = "agents.discard_check", query, GetAgent => DiscardCheck, AgentsError);
method!(pub AgentsDiscard = "agents.discard", mutation(always), DiscardAgent => AgentTask, AgentsError);
method!(pub AgentsTest = "agents.test", mutation, GetAgent => AgentTest, AgentsError);
method!(pub AgentsCleanupCandidates = "agents.cleanup_candidates", query, CleanupCandidates => CleanupOptions, AgentsError);
method!(pub AgentsCleanup = "agents.cleanup", mutation(always), CleanupAgents => devbox_protocol::Done, AgentsError);
method!(pub AgentsChanges = "agents.changes", query, GetAgent => Option<AgentChanges>, AgentsError);
method!(pub AgentsPatch = "agents.patch", query, GetAgentPatch => AgentPatch, AgentsError);
method!(pub AgentsCommits = "agents.commits", query, GetAgent => AgentCommits, AgentsError);
method!(pub AgentsUsage = "agents.usage", query, GetAgent => AgentUsage, AgentsError);
method!(pub AgentsGitStats = "agents.git_stats", query, devbox_protocol::system::PingParams => AgentGitStats, AgentsError);
method!(pub AgentsResources = "agents.resources", query, devbox_protocol::system::PingParams => AgentResources, AgentsError);
method!(pub AgentsSetTitle = "agents.set_title", mutation, SetAgentTitle => AgentTask, AgentsError);
method!(pub AgentsClose = "agents.close", mutation(always), CloseAgent => AgentTask, AgentsError);
method!(pub AgentsTurnChanges = "agents.turn_changes", query, GetTurnChanges => TurnChanges, AgentsError);
method!(pub AgentsTimeline = "agents.timeline", query, GetTimeline => ChatTimeline, AgentsError);
method!(pub AgentsSubmit = "agents.submit", mutation, SubmitInstruction => QueuedInstruction, AgentsError);
method!(pub AgentsQueue = "agents.queue", mutation, ChangeQueue => ChatQueue, AgentsError);
method!(pub AgentsRespond = "agents.respond", mutation, RespondRequest => devbox_protocol::Done, AgentsError);
method!(pub AgentsInterrupt = "agents.interrupt", mutation, InterruptChat => devbox_protocol::Done, AgentsError);
method!(pub AgentsReopen = "agents.reopen", mutation, ReopenChat => AgentTask, AgentsError);
method!(pub AgentsConversation = "agents.conversation", query, GetAgent => ChatConversation, AgentsError);
method!(pub AgentsConfigure = "agents.configure", mutation, ConfigureChat => ChatConversation, AgentsError);
method!(pub AgentsCompact = "agents.compact", mutation, CompactChat => devbox_protocol::Done, AgentsError);
method!(pub AgentsCapabilities = "agents.capabilities", query, GetCapabilities => ChatSupport, AgentsError);
method!(pub AgentsTerminalPlan = "agents.terminal_plan", query, GetAgent => TerminalPlan, AgentsError);
method!(pub AgentsToTerminal = "agents.to_terminal", mutation, ToTerminal => MovedToTerminal, AgentsError);
method!(pub AgentsAttach = "agents.attach", mutation, AttachPiece => AttachState, AgentsError);
method!(pub AgentsAttachment = "agents.attachment", query, GetAttachment => AttachmentData, AgentsError);
method!(pub AgentsAttachments = "agents.attachments", query, GetAgent => WaitingImages, AgentsError);
method!(pub AgentsAttachmentRemove = "agents.attachment_remove", mutation, GetAttachment => devbox_protocol::Done, AgentsError);
topic!(pub BundlesChangedTopic = "agents.bundles_changed", devbox_protocol::Done);
topic!(pub PinsChangedTopic = "agents.pins_changed", devbox_protocol::Done);
topic!(pub AgentsTimelineChangedTopic = "agents.timeline_changed", TimelineChanged);
topic!(pub AgentsHistoryDeletedTopic = "agents.history_deleted", DeletedIds);
topic!(pub AgentsChangedTopic = "agents.changed", AgentsChanged);
topic!(pub AgentsAttentionTopic = "agents.attention", AgentsAttention);
pub fn export<X: Exporter>(e: &mut X) {
    e.method::<AgentsCompare>();
    e.method::<AgentsBundles>();
    e.method::<AgentsBundle>();
    e.method::<AgentsSaveBundle>();
    e.method::<AgentsDeleteBundle>();
    e.method::<AgentsLinkTask>();
    e.method::<AgentsTaskLinks>();
    e.topic::<BundlesChangedTopic>();
    e.method::<AgentsPlan>();
    e.method::<AgentsSetPlan>();
    e.method::<AgentsOutline>();
    e.method::<AgentsCriteria>();
    e.method::<AgentsSetCriteria>();
    e.method::<AgentsPins>();
    e.method::<AgentsPinDetail>();
    e.method::<AgentsChangePin>();
    e.topic::<PinsChangedTopic>();
    e.method::<TaskAttention>();
    e.method::<AgentsSnooze>();
    e.method::<AgentsMarkRead>();
    e.method::<AgentsPresets>();
    e.method::<AgentsPresetSave>();
    e.method::<AgentsPresetDelete>();
    e.method::<AgentsHistory>();
    e.method::<AgentsHistoryDelete>();
    e.method::<AgentsDeleted>();
    e.method::<AgentsHistoryKeep>();
    e.method::<AgentsHistoryKeepSet>();
    e.method::<AgentsCreate>();
    e.method::<AgentsStarted>();
    e.method::<AgentsHandoverChanges>();
    e.method::<AgentsStart>();
    e.method::<AgentsChildren>();
    e.method::<AgentsChildResult>();
    e.method::<AgentsNewsTaken>();
    e.method::<AgentsDelegation>();
    e.method::<AgentsSetDelegation>();
    e.method::<AgentsFolderWorkers>();
    e.method::<AgentsPast>();
    e.method::<AgentsImportCandidates>();
    e.method::<AgentsImportSession>();
    e.method::<AgentsListMethod>();
    e.method::<AgentsGet>();
    e.method::<AgentsProfiles>();
    e.method::<AgentsEvent>();
    e.method::<AgentsSend>();
    e.method::<AgentsResume>();
    e.method::<AgentsRecoverConversation>();
    e.method::<AgentsReview>();
    e.method::<AgentsRebase>();
    e.method::<AgentsRebaseAbort>();
    e.method::<AgentsRebaseStatus>();
    e.method::<AgentsMerge>();
    e.method::<AgentsPr>();
    e.method::<AgentsDiscardCheck>();
    e.method::<AgentsDiscard>();
    e.method::<AgentsTest>();
    e.method::<AgentsCleanupCandidates>();
    e.method::<AgentsCleanup>();
    e.method::<AgentsChanges>();
    e.method::<AgentsPatch>();
    e.method::<AgentsCommits>();
    e.method::<AgentsUsage>();
    e.method::<AgentsGitStats>();
    e.method::<AgentsResources>();
    e.method::<AgentsSetTitle>();
    e.method::<AgentsClose>();
    e.method::<AgentsTimeline>();
    e.method::<AgentsTurnChanges>();
    e.method::<AgentsSubmit>();
    e.method::<AgentsQueue>();
    e.method::<AgentsRespond>();
    e.method::<AgentsInterrupt>();
    e.method::<AgentsReopen>();
    e.method::<AgentsConversation>();
    e.method::<AgentsConfigure>();
    e.method::<AgentsCompact>();
    e.method::<AgentsCapabilities>();
    e.method::<AgentsTerminalPlan>();
    e.method::<AgentsToTerminal>();
    e.method::<AgentsAttach>();
    e.method::<AgentsAttachment>();
    e.method::<AgentsAttachments>();
    e.method::<AgentsAttachmentRemove>();
    e.topic::<AgentsChangedTopic>();
    e.topic::<AgentsAttentionTopic>();
    e.topic::<AgentsTimelineChangedTopic>();
    e.topic::<AgentsHistoryDeletedTopic>();
}

mod antigravity;
mod antigravity_service;
mod approvals;
mod artifacts;
mod claude_recovery;
mod codex_send;
mod copy_error;
mod create;
mod events;
mod first_instruction;
mod folder;
mod in_use;
mod prepare;
mod prompt_arg;
mod ready;
mod reserve;
mod tool_lifecycle;

mod lifecycle;

mod acp_command;
mod action_cleanup;
mod actions;
mod cleanup;
mod cleanup_safety;
mod queries;
mod resume;
pub use resume::ResumeAgent;

mod usage;
mod usage_antigravity;
mod usage_plugins;

mod bounded;

mod closed_review;
mod discard;
mod discard_snapshot;
mod family_patterns;
mod limits;
mod listing;
mod metrics;
mod owner;
mod resources;
pub use resources::AgentResourceTarget;
mod send;
mod watch;

mod run_worktree;

#[cfg(test)]
mod past_tests;
#[cfg(test)]
mod schema_tests;
