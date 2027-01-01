//! The domain errors of agent tasks, and how errors of other domains map to them.
use devbox_protocol::domain_error;

domain_error! {
    pub enum AgentsError {
        // Another start profile has the name, without regard to case.
        PresetNameTaken {} = "agents.preset_name_taken",
        // The start profile was changed or removed since the window read it.
        PresetChanged {} = "agents.preset_changed",
        PinLimit { limit:u32 } = "agents.pin_limit",
        PresetLimit { limit: u32 } = "agents.preset_limit",
        TitleInvalid = "agents.title_invalid",
        // A rename started from another title. `title` is the current one.
        TitleChanged { title: String } = "agents.title_changed",
        // The request ID already made a task from other content. `title` is that task's now.
        RequestReused { title: String } = "agents.request_reused",
        // The record of the task that the request ID made was deleted.
        TaskDeleted {} = "agents.task_deleted",
        // The conversation of an ended task cannot be carried on in a new one.
        PastUnavailable { reason: crate::past::PastReason } = "agents.past_unavailable",
        // `task` is open and has the conversation. `title` is that task's now.
        ConversationHeld { task: String, title: String } = "agents.conversation_held",
        // The conversation began outside of Devbox, so the user has to say that no other program
        // has it open.
        ConfirmAlone {} = "agents.confirm_alone",
        // A conversation that began outside of Devbox is not taken over.
        ImportRefused { reason: crate::import::ImportRefusal } = "agents.import_refused",
        SlugExhausted = "agents.slug_exhausted",
        // The folder cannot be opened and entered. `path` is as it was given.
        FolderInvalid { path: String } = "agents.folder_invalid",
        // The folder is one Devbox keeps for itself.
        FolderPrivate { path: String } = "agents.folder_private",
        NotFound { id: String } = "agents.not_found",
        // A conversation was asked of a command-line task.
        NotChat {} = "agents.not_chat",
        // The conversation is stored in a shape this version cannot read.
        ChatUnreadable {} = "agents.chat_unreadable",
        DelegationUnavailable { tool: String } = "agents.delegation_unavailable",
        DelegationChanged { version: u32 } = "agents.delegation_changed",
        DelegationEmpty {} = "agents.delegation_empty",
        DelegationChild {} = "agents.delegation_child",
        DelegationStep {} = "agents.delegation_step",
        PairInvalid { name: String, why: crate::PairProblem, folder: Option<String> } = "agents.pair_invalid",
        // A command-line action was asked of a conversation.
        ChatTask {} = "agents.chat_task",
        // The profile cannot be started as a conversation. `tool` is its label.
        ChatUnsupported { tool: String } = "agents.chat_unsupported",
        ChatSettingsPath {} = "agents.chat_settings_path",
        ChatToolChanged { original: String, current: String } = "agents.chat_tool_changed",
        // The conversation was opened again since the window read it.
        ChatChanged { generation: u32 } = "agents.chat_changed",
        // The tool ended and is not connected.
        ChatOff {} = "agents.chat_off",
        // A reopening of a conversation that is connected or opening.
        ChatOpen {} = "agents.chat_open",
        // A process of before is still there and cannot be spoken to.
        OldProcess {} = "agents.old_process",
        MoveRefused {} = "agents.move_refused",
        HandoverBlocked {} = "agents.handover_blocked",
        ConfirmFolderSettings {} = "agents.confirm_folder_settings",
        // A send while the tool is answering or about to.
        TurnRunning {} = "agents.turn_running",
        ChildrenChanged { running: Vec<crate::TaskRef> } = "agents.children_changed",
        SeatsFull { running: Vec<crate::RunningSeat>, limit: u32 } = "agents.seats_full",
        FolderShared { task: crate::TaskRef } = "agents.folder_shared",
        // The answer to steer is over.
        TurnOver {} = "agents.turn_over",
        SteerUnavailable {} = "agents.steer_unavailable",
        // The request number stands for another instruction.
        InstructionReused {} = "agents.instruction_reused",
        // Edited, removed or sent meanwhile.
        InstructionChanged {} = "agents.instruction_changed",
        // The tool reads text that starts with "/" as a command.
        TextMayBeCommand {} = "agents.text_may_be_command",
        CommandUnknown { name: String } = "agents.command_unknown",
        // The request was answered, or became void.
        RequestClosed {} = "agents.request_closed",
        // Other content than the answer was given to.
        RequestChanged {} = "agents.request_changed",
        // `field` is what is wrong: `choice`, `fields` or the name of a field.
        AnswerInvalid { field: String } = "agents.answer_invalid",
        // Ending the conversation's tool would end this too. `items` names the first of `total`;
        // `known` is false when not all of it could be read. The request that confirms this list
        // sends `state` back as `confirmed`.
        WorkRunning { state: String, turn: bool, items: Vec<String>, total: u32, known: bool } = "agents.work_running",
        // The folder has settings files of the tool and the user has not decided about them.
        // `files` names them and `more` counts the rest; `without` is that the tool can be opened
        // without them; `note` is a sentence of the tool's adapter. `acp` carries the registered
        // command for the confirmation, with each argument separate.
        FolderTrust { tool: Box<str>, location: crate::TaskLocation, worktree: bool, folder: Box<str>, files: Box<[String]>, more: u32, digest: String, without: bool, note: Option<Box<str>>, acp: Option<Box<[String]>> } = "agents.folder_trust",
        // The value is not one that can be chosen now.
        SettingUnknown { key: devbox_harness::model::SettingKey } = "agents.setting_unknown",
        // Another change came between. `version` is the present one.
        SettingsChanged { version: u32 } = "agents.settings_changed",
        // A wider permission that was not confirmed.
        SettingWidens {} = "agents.setting_widens",
        CompactUnavailable {} = "agents.compact_unavailable",
        ImageRefused { reason: crate::chat::images::ImageRefusal } = "agents.image_refused",
        // The piece does not go on where the image ends. The next one starts at `received`.
        ImageOffset { received: u64 } = "agents.image_offset",
        // The task has no such image, or its file is gone.
        ImageMissing { id: String } = "agents.image_missing",
        // The tool takes no images, or takes none into a running turn.
        ImagesUnsupported {} = "agents.images_unsupported",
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
        // The task did not start in a project, so the project's rules do not apply to it.
        NotInProject = "agents.not_in_project",
        NoBaseBranch = "agents.no_base_branch",
        StateChanged { head: String, base: String, unmerged: u32 } = "agents.state_changed",
        OperationInProgress = "agents.operation_in_progress",
        WorktreeGone = "agents.worktree_gone",
        UnsafeWorktree = "agents.unsafe_worktree",
        // Another task, a shell or a run is inside a work folder that would be removed. `users`
        // names the first of `total`.
        FolderInUse { users: Vec<crate::in_use::FolderUser>, total: u32 } = "agents.folder_in_use",
        // Who uses the folder could not be read, so it stays.
        FolderUseUnknown = "agents.folder_use_unknown",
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
        // The tool is alive and the end was not confirmed for a running one.
        ToolRunning = "agents.tool_running",
        // The task has Git work of its own, which a discard or a merge closes.
        CloseUnavailable = "agents.close_unavailable",
        DiscardSnapshotUnavailable { reason: String } = "agents.discard_snapshot_unavailable",
        ListChanged = "agents.list_changed",
        SecretsLocked = "agents.secrets_locked",
        ProjectTrustRequired { id: String } = "agents.project_trust_required",
        ToolUnavailable = "agents.tool_unavailable",
        ToolMissing { command: String } = "agents.tool_missing",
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
