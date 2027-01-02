// 이 파일은 `pnpm gen`이 만든다. 직접 고치지 않는다.
/* eslint-disable */

export type ActivityChanged = { rev: string, };
export type ActivityError = { "code": "activity.invalid_rules", "detail": { problems: Array<InvalidRule>, } } | { "code": "activity.invalid_range" } | { "code": "activity.invalid_input" } | { "code": "activity.config_unavailable" } | { "code": "activity.config_invalid", "detail": { file: string, } };
export type ActivityProject = { id: string, path: string, aliases: Array<string>, };
export type ActivityProjects = { rev: string, items: Array<ActivityProject>, };
export type ActivityStatus = { rev: string, state: StorageState, 
/**
 * Closed sessions waiting to be written.
 */
pending: number, 
/**
 * Lost before storage: retry-queue overflow plus the app's offline drops.
 */
dropped: number, lastError: StorageProblem | null, };
export type AddProject = { path: string, };
export type Advisory = { id: string, url: string, };
export type AgUiReplay = { threadId: string, runId: string, events: Array<string>, };
export type AgentBinding = "jsonRpc" | "httpJson" | "sse";
export type AgentChanges = { base: string, ahead: number, behind: number, headOid: string, baseOid: string, 
/**
 * Where the task's work folder lies in its repository, without the last `/`; "" at the root.
 * The paths of `files` are relative to the repository's root. A path relative to the work
 * folder, as a conversation has it, is found among them behind this one.
 */
prefix: string, files: Array<FileChange>, };
export type AgentChild = { number: number, name: string, profile: string, task: string | null, generation: number | null, title: string | null, state: ChildState, request: number | null, sinceMs: number, answer: string | null, location: TaskLocation | null, folder: string | null, branch: string | null, };
export type AgentChildren = { enabled: boolean, budgetUncertain?: boolean, link: DelegateLink, used: number, limit: number, running: number, runningLimit: number, children: Array<AgentChild>, news: Array<ChildNews>, refused: RefusedStart | null, };
export type AgentCommits = { items: Array<Commit>, };
export type AgentConfig = { copy: Array<string>, setup: Array<string>, teardown: Array<string>, test: string | null, };
export type AgentConnection = { id: string, version: number, config: ConnectionConfig, info: ConnectionInfo | null, checkedMs: number | null, archived: boolean, };
export type AgentEventParams = { agentId: string, launchId?: string, source: HookSource, payload: string, code: number | null, };
export type AgentGitFailure = { id: string, code: string, };
export type AgentGitStat = { id: string, changedFiles: number, added: number, removed: number, ahead: number, behind: number, };
export type AgentGitStats = { items: Array<AgentGitStat>, failures: Array<AgentGitFailure>, };
export type AgentHistoryEntry = { id: string, title: string, profile: string, mode: AgentMode, location: TaskLocation, projectId: string | null, workdir: string, closedMs: number, closedHow: CloseHow | null, 
/**
 * The first text of the task that has the words. `None` when none were asked for.
 */
found: AgentHistoryFound | null, };
export type AgentHistoryFound = { part: AgentHistoryPart, text: string, 
/**
 * Where the words are in `text`, in UTF-16 units.
 */
ranges: Array<[number, number]>, 
/**
 * The row of the conversation. Titles and command-line tasks have none.
 */
position: number | null, };
export type AgentHistoryPage = { 
/**
 * The last closed first. A page can be shorter than asked for and still have a `next`.
 */
items: Array<AgentHistoryEntry>, next: string | null, 
/**
 * Some past tasks are not in the index yet, so a search may miss some.
 */
filling: boolean, };
export type AgentHistoryPart = "title" | "instruction" | "answer";
export type AgentHistoryPlace = { "kind": "unlinked" } | { "kind": "project", projectId: string, };
export type AgentMode = "cli" | "chat";
export type AgentPatch = { patch: string, truncated: boolean, };
export type AgentPreset = { id: string, version: number, name: string, profile: string, mode: AgentMode, settings: ChosenSettings, };
export type AgentPresets = { 
/**
 * By name, without regard to case.
 */
items: Array<AgentPreset>, };
export type AgentProfiles = { items: Array<ToolProfile>, 
/**
 * Profile IDs whose command can change the destination or resume another conversation.
 */
handoverBlocked?: Array<string>, 
/**
 * CLI handover needs separate confirmation of folder settings for these profile IDs.
 */
terminalFolderWarning?: Array<string>, };
export type AgentRebase = { result: RebaseResult, files: Array<string>, };
export type AgentRebaseStatus = { owned: boolean, files: Array<string>, };
export type AgentResource = { id: string, cpuPercent: number | null, memoryBytes: number | null, };
export type AgentResources = { items: Array<AgentResource>, };
export type AgentState = "preparing" | "running" | "waiting" | "idle" | "failed" | "review" | "closed";
export type AgentTask = { id: string, 
/**
 * The project the task is listed under. Ask `owner_project` for rights.
 */
projectId: string | null, title: string, profile: string, baseBranch: string | null, branch: string | null, worktreePath: string | null, workdir: string, sessionId: string | null, terminalId: string | null, toolExited: boolean, state: AgentState, reason: string | null, attention: Attention | null, port: number, prompt: string, followUps: Array<FollowUp>, tokens: Tokens | null, tokensTruncated: boolean, activitySeq: number, prUrl: string | null, closedHow: CloseHow | null, createdMs: number, updatedMs: number, closedMs: number | null, closedCommits: number | null, closedHeadOid: string | null, 
/**
 * The commit a merge close made on the base branch: the merge or squash commit, or the rebased
 * head. Recorded with the close itself; tasks merged before it was recorded have none.
 */
closedMergeOid: string | null, cleanupError: string | null, 
/**
 * When the current launch started, until its tool says it reads its input. Only pi says so,
 * through devbox's extension, so other tools never have it.
 */
startingSinceMs: number | null, 
/**
 * The delivery of the task's prompt as its first instruction, for a tool that takes no
 * prompt argument (Antigravity). Tasks of the other tools, and ones started without a
 * prompt, have none.
 */
firstInstruction?: FirstInstruction, mode: AgentMode, 
/**
 * What the conversation of a `chat` task is doing.
 */
chat?: ChatSummary, 
/**
 * The task whose conversation this one carries on.
 */
continues?: string, delegatedBy?: string, 
/**
 * The task was a conversation and moved to a terminal. What was said before is still stored.
 */
wasChat?: boolean, 
/**
 * The conversation began outside of Devbox. A task that carries it on has this too.
 */
imported?: boolean, 
/**
 * Where the task works.
 */
location: TaskLocation, };
export type AgentTest = { runId: string, };
export type AgentUsage = { tokens: Tokens | null, truncated: boolean, };
export type AgentsAttention = { kind?: string, id: string, state: AgentState, message: string, atMs?: number, seq?: number, title?: string, profile?: string, projectId?: string, request?: number, };
export type AgentsChanged = { rev: string, id: string, };
export type AgentsError = { "code": "agents.preset_name_taken", "detail": Record<symbol, never> } | { "code": "agents.preset_changed", "detail": Record<symbol, never> } | { "code": "agents.pin_limit", "detail": { limit: number, } } | { "code": "agents.preset_limit", "detail": { limit: number, } } | { "code": "agents.title_invalid" } | { "code": "agents.title_changed", "detail": { title: string, } } | { "code": "agents.request_reused", "detail": { title: string, } } | { "code": "agents.task_deleted", "detail": Record<symbol, never> } | { "code": "agents.past_unavailable", "detail": { reason: PastReason, } } | { "code": "agents.conversation_held", "detail": { task: string, title: string, } } | { "code": "agents.confirm_alone", "detail": Record<symbol, never> } | { "code": "agents.import_refused", "detail": { reason: ImportRefusal, } } | { "code": "agents.slug_exhausted" } | { "code": "agents.folder_invalid", "detail": { path: string, } } | { "code": "agents.folder_private", "detail": { path: string, } } | { "code": "agents.not_found", "detail": { id: string, } } | { "code": "agents.not_chat", "detail": Record<symbol, never> } | { "code": "agents.chat_unreadable", "detail": Record<symbol, never> } | { "code": "agents.delegation_unavailable", "detail": { tool: string, } } | { "code": "agents.delegation_changed", "detail": { version: number, } } | { "code": "agents.delegation_empty", "detail": Record<symbol, never> } | { "code": "agents.delegation_child", "detail": Record<symbol, never> } | { "code": "agents.delegation_step", "detail": Record<symbol, never> } | { "code": "agents.pair_invalid", "detail": { name: string, why: PairProblem, folder: string | null, } } | { "code": "agents.chat_task", "detail": Record<symbol, never> } | { "code": "agents.chat_unsupported", "detail": { tool: string, } } | { "code": "agents.chat_settings_path", "detail": Record<symbol, never> } | { "code": "agents.chat_tool_changed", "detail": { original: string, current: string, } } | { "code": "agents.chat_changed", "detail": { generation: number, } } | { "code": "agents.chat_off", "detail": Record<symbol, never> } | { "code": "agents.chat_open", "detail": Record<symbol, never> } | { "code": "agents.old_process", "detail": Record<symbol, never> } | { "code": "agents.move_refused", "detail": Record<symbol, never> } | { "code": "agents.handover_blocked", "detail": Record<symbol, never> } | { "code": "agents.confirm_folder_settings", "detail": Record<symbol, never> } | { "code": "agents.turn_running", "detail": Record<symbol, never> } | { "code": "agents.children_changed", "detail": { running: Array<TaskRef>, } } | { "code": "agents.seats_full", "detail": { running: Array<RunningSeat>, limit: number, } } | { "code": "agents.folder_shared", "detail": { task: TaskRef, } } | { "code": "agents.turn_over", "detail": Record<symbol, never> } | { "code": "agents.steer_unavailable", "detail": Record<symbol, never> } | { "code": "agents.instruction_reused", "detail": Record<symbol, never> } | { "code": "agents.instruction_changed", "detail": Record<symbol, never> } | { "code": "agents.text_may_be_command", "detail": Record<symbol, never> } | { "code": "agents.command_unknown", "detail": { name: string, } } | { "code": "agents.request_closed", "detail": Record<symbol, never> } | { "code": "agents.request_changed", "detail": Record<symbol, never> } | { "code": "agents.answer_invalid", "detail": { field: string, } } | { "code": "agents.work_running", "detail": { state: string, turn: boolean, items: Array<string>, total: number, known: boolean, } } | { "code": "agents.folder_trust", "detail": { tool: string, location: TaskLocation, worktree: boolean, folder: string, files: Array<string>, more: number, digest: string, without: boolean, note: string | null, acp: Array<string> | null, } } | { "code": "agents.setting_unknown", "detail": { key: SettingKey, } } | { "code": "agents.settings_changed", "detail": { version: number, } } | { "code": "agents.setting_widens", "detail": Record<symbol, never> } | { "code": "agents.compact_unavailable", "detail": Record<symbol, never> } | { "code": "agents.image_refused", "detail": { reason: ImageRefusal, } } | { "code": "agents.image_offset", "detail": { received: number, } } | { "code": "agents.image_missing", "detail": { id: string, } } | { "code": "agents.images_unsupported", "detail": Record<symbol, never> } | { "code": "agents.project_not_found", "detail": { id: string, } } | { "code": "agents.profile_not_found", "detail": { id: string, } } | { "code": "agents.bad_state", "detail": { state: string, } } | { "code": "agents.worktree_dirty", "detail": { files: Array<string>, } } | { "code": "agents.worktree_changes_hidden" } | { "code": "agents.base_dirty", "detail": { files: Array<string>, } } | { "code": "agents.base_not_checked_out", "detail": { branch: string, } } | { "code": "agents.conflict", "detail": { files: Array<string>, } } | { "code": "agents.unmerged_commits", "detail": { count: number, } } | { "code": "agents.gh_missing" } | { "code": "agents.not_repo" } | { "code": "agents.not_in_project" } | { "code": "agents.no_base_branch" } | { "code": "agents.state_changed", "detail": { head: string, base: string, unmerged: number, } } | { "code": "agents.operation_in_progress" } | { "code": "agents.worktree_gone" } | { "code": "agents.unsafe_worktree" } | { "code": "agents.folder_in_use", "detail": { users: Array<FolderUser>, total: number, } } | { "code": "agents.folder_use_unknown" } | { "code": "agents.branch_exists", "detail": { branch: string, } } | { "code": "agents.worktree_add_partial", "detail": { branch: string, path: string, path_exists: boolean, branch_exists: boolean | null, worktree_registered: boolean | null, } } | { "code": "agents.invalid_input" } | { "code": "agents.session_missing" } | { "code": "agents.session_metadata", "detail": { diagnostic: Diagnostic, } } | { "code": "agents.input_too_large", "detail": { limit_bytes: number, } } | { "code": "agents.control_characters" } | { "code": "agents.pr_title_too_long", "detail": { limit_bytes: number, } } | { "code": "agents.squash_message_too_long", "detail": { limit_bytes: number, } } | { "code": "agents.teardown_command_too_long", "detail": { limit_bytes: number, } } | { "code": "agents.teardown_command_invalid" } | { "code": "agents.teardown_failed", "detail": { index: number, exit_code: number | null, } } | { "code": "agents.worktree_has_submodules", "detail": { path: string, } } | { "code": "agents.delivery_unknown" } | { "code": "agents.awaiting_input" } | { "code": "agents.tool_starting" } | { "code": "agents.claude_conversation_unavailable" } | { "code": "agents.resume_unavailable" } | { "code": "agents.review_unavailable" } | { "code": "agents.tool_running" } | { "code": "agents.close_unavailable" } | { "code": "agents.discard_snapshot_unavailable", "detail": { reason: string, } } | { "code": "agents.list_changed" } | { "code": "agents.secrets_locked" } | { "code": "agents.project_trust_required", "detail": { id: string, } } | { "code": "agents.tool_unavailable" } | { "code": "agents.tool_missing", "detail": { command: string, } } | { "code": "agents.hooks_folder_exists", "detail": { path: string, } } | { "code": "agents.first_instruction_command", "detail": { tool: string, } } | { "code": "agents.prompt_option", "detail": { tool: string, } } | { "code": "agents.copy_failed", "detail": { path: string | null, reason: string, } } | { "code": "agents.pane_capture_unavailable" } | { "code": "agents.exit_command_blocked", "detail": { command: string, } };
export type AgentsList = { 
/**
 * Same transaction as the task page. Missing on older daemons.
 */
inbox?: Array<AttentionItem>, rev: string, items: Array<AgentTask>, nextAfterId?: string, };
export type AnchorKind = "user" | "answer" | "plan" | "files" | "request";
export type ApiError = { "code": "api.invalid_header", "detail": { index: number, field: string, reason: string, } } | { "code": "api.invalid_cookie", "detail": { index: number, reason: string, } } | { "code": "api.invalid_url", "detail": { reason: string, } } | { "code": "api.invalid_method" } | { "code": "api.invalid_body", "detail": { reason: string, } } | { "code": "api.invalid_input", "detail": { field: string, reason: string, } } | { "code": "api.variable_missing", "detail": { names: Array<string>, } } | { "code": "api.secret_missing", "detail": { names: Array<string>, } } | { "code": "secrets_locked" } | { "code": "secrets.key_mismatch" } | { "code": "api.file_missing", "detail": { part: number, } } | { "code": "api.too_large", "detail": { limit: number, } } | { "code": "api.redaction_failed", "detail": { reason: string, } } | { "code": "api.tls_invalid", "detail": { reason: string, } } | { "code": "api.oauth_failed", "detail": { stage: string, } } | { "code": "api.network", "detail": { kind: string, } } | { "code": "api.stream_unsupported" } | { "code": "api.stream_rejected", "detail": { status: number, reason: string, } } | { "code": "api.too_many_streams", "detail": { limit: number, } } | { "code": "api.history_not_found" } | { "code": "api.response_export_failed", "detail": { reason: string, } } | { "code": "api.collection_path_invalid" } | { "code": "api.collection_conflict", "detail": { digest: string | null, } } | { "code": "api.collection_too_large", "detail": { limit: number, } } | { "code": "api.collection_not_found" } | { "code": "api.storage_sensitive_body" } | { "code": "api.project_not_found" } | { "code": "api.grpc", "detail": { reason: string, } } | { "code": "api.review_required" } | { "code": "api.mcp", "detail": { reason: string, } };
export type AppMs = { app: string, ms: number, };
export type AppendFormat = "plain" | "capture";
export type AppendNote = { target: AppendTarget, text: string, format: AppendFormat, };
export type AppendResponseNote = { historyId: string, selection: string, operationId: string, };
export type AppendTarget = "inbox" | "daily";
export type Appended = { path: string, rev: DiskRev, };
export type Applies = "withInstruction" | "byItself" | "reopen";
export type AttachImage = { notePath: string, name: string, 
/**
 * Standard base64 of the image bytes.
 */
data: string, };
export type AttachPiece = { 
/**
 * The task.
 */
id: string, 
/**
 * A UUID that the app makes, the same for every piece of the image.
 */
image: string, 
/**
 * The name of the file without its folder, 1 to 120 characters. Only shown.
 */
name: string, 
/**
 * Of the whole image, up to 10 MiB.
 */
size: number, 
/**
 * Of the whole image, 64 lower-case hex digits.
 */
sha256: string, 
/**
 * Where in the image the piece starts.
 */
offset: number, 
/**
 * Up to 512 KiB in base64.
 */
data: string, };
export type AttachRow = { 
/**
 * DiskRev.hash of the selected note.
 */
rev: string, database: ShownDatabase, path: string, id: string, 
/**
 * The values of the note that were shown to the user.
 */
seen: Array<SeenValue>, };
export type AttachSession = { id: string, cols: number, rows: number, readOnly: boolean, };
export type AttachState = { 
/**
 * How many bytes of the image are there. The next piece starts here.
 */
received: number, 
/**
 * The image, once it is whole.
 */
done: ChatImage | null, };
export type Attached = { path: string, markdown: string, };
export type AttachmentData = { image: ChatImage, 
/**
 * In base64.
 */
data: string, };
export type Attention = { kind: string, message: string, atMs: number, seq?: number, previousIdle?: PreviousIdleAttention, 
/**
 * The position of the conversation's request that this `input` notice asks for.
 */
request?: number, };
export type AttentionItem = { 
/**
 * The task that owns the request. A parent can display a reference to it.
 */
id: string, parentId: string | null, mark: string, kind: AttentionKind, atMs: number, seq: number | null, request: number | null, requester: string | null, untilMs: number | null, unread: boolean, newsId: string | null, };
export type AttentionKind = "request" | "estimated" | "result" | "failed";
export type AuditFailure = "network" | "http" | "invalidResponse" | "incomplete" | "limitExceeded" | "inputChanged";
export type AuditJob = { id: string, projectId: string, fingerprint: string, state: AuditState, completed: number, total: number, cached: boolean, error: AuditFailure | null, result: AuditReport | null, lastSuccess: AuditReport | null, };
export type AuditPackage = { ecosystem: Ecosystem, name: string, version: string, advisories: Array<Advisory>, };
export type AuditProgress = { id: string, projectId: string, state: AuditState, completed: number, total: number, };
export type AuditReport = { fingerprint: string, completedAtMs: number, packages: Array<AuditPackage>, skipped: number, };
export type AuditState = "running" | "succeeded" | "failed";
export type Auth = { "kind": "none" } | { "kind": "basic", username: string, password: string, } | { "kind": "bearer", token: string, } | { "kind": "apiKey", name: string, value: string, placement: KeyPlacement, } | { "kind": "oauth2ClientCredentials", tokenUrl: string, clientId: string, clientSecret: string, scope: string | null, } | { "kind": "oauth2AuthCode", authorizationUrl: string, tokenUrl: string, clientId: string, clientSecret: string | null, scope: string | null, };
export type AutomationApproval = { request: AutomationRequest, expect: string, };
export type AutomationDelivery = { step: string, requestId: string, cause: string, atMs: number, modelCall: boolean, state: StepState, };
export type AutomationGrant = { id: string, runId: string, version: number, request: AutomationRequest, observation: AutomationObservation, expect: string, daemonId: string, acceptedMs: number, updatedMs: number, used: number, phase: AutomationPhase, reason: AutomationReason | null, deliveries: Array<AutomationDelivery>, };
export type AutomationList = { items: Array<AutomationGrant>, next: string | null, rev: string, };
export type AutomationObservation = { 
/**
 * Source identity. The initial cursor is compared separately.
 */
key: string, point: number, detail: string, };
export type AutomationPhase = "armed" | "held" | "consumed" | "expired" | "revoked" | "unconfirmed";
export type AutomationPreview = { request: AutomationRequest, run: WorkflowRun, observation: AutomationObservation, expect: string, nowMs: number, };
export type AutomationQuery = { runId: string | null, task: string | null, before: string | null, };
export type AutomationReason = "targetChanged" | "notReady" | "unknown" | "paused" | "stopped" | "restarted" | "missed" | "expired" | "duplicate" | "limit" | "locked" | "user" | "condition" | "unconfirmed";
export type AutomationRequest = { id: string, scope: AutomationScope, expiresMs: number, notBeforeMs: number | null, maxCalls: number, allowTransfer: boolean, };
export type AutomationScope = { "type": "workflow", run: string, change: number, steps: Array<string>, } | { "type": "task", task: string, instruction: string, trigger: AutomationTrigger, };
export type AutomationStatus = { active: number, executing: number, uncertain: number, rev: string, };
export type AutomationStatusQuery = Record<symbol, never>;
export type AutomationTrigger = { "type": "atTime", } | { "type": "check", runId: string, success: boolean, } | { "type": "delegation", child: string, } | { "type": "prerequisite", task: string, } | { "type": "usageReset", };
export type Backlink = { src: string, title: string, 
/**
 * 1-based line of the link in `src`.
 */
line: number, fromUtf16: number, toUtf16: number, };
export type Backlinks = { rev: string, items: Array<Backlink>, truncated: boolean, };
export type BlameLine = { oid: string, originalLine: number, line: number, author: string, timeMs: number, text: string, };
export type BlockedStart = { requested: string, origin: RunOrigin, blockedBy: string, attemptId: string | null, atMs: number, };
export type Body = { "kind": "none" } | { "kind": "raw", text: string, encoding?: RawEncoding, contentType: string | null, } | { "kind": "json", text: string, } | { "kind": "form", fields: Array<Pair>, } | { "kind": "multipart", parts: Array<Part>, } | { "kind": "binary", path: string, } | { "kind": "graphql", query: string, variables: string, operationName: string | null, method: GraphqlMethod, };
export type BundleHeader = { id: string, projectId: string | null, name: string, version: number, count: number, hasRecipe: boolean, updatedMs: number, };
export type BundleList = { items: Array<BundleHeader>, };
export type Candidate = { path: string, name: string, isGit: boolean, registered: boolean, };
export type CaptureCheck = { text: string, };
export type CaptureStatus = { path: string, similar: boolean, };
export type CarryOn = { "state": "ready", alone: boolean, } | { "state": "held", task: TaskRef, } | { "state": "no", reason: PastReason, };
export type CatalogSource = "reflection" | "protoFiles";
export type Cell = { value: CellValue | null, issue: CellIssue | null, };
export type CellIssue = { "kind": "unread", raw: string, line: number, } | { "kind": "invalid" } | { "kind": "long" } | { "kind": "unknown", items: Array<string>, suggest: string | null, };
export type CellValue = string | Array<string>;
export type ChangeOverlap = { left: string, right: string, sameRepository: boolean | null, sharedWorktree: boolean | null, sameBase: boolean | null, paths: Array<string>, overlappingPaths: Array<string>, 
/**
 * Unmerged entries observed by Git in at least one checkout at a shared path.
 */
conflictedPaths: Array<string>, };
export type ChangePin = { "action": "add", target: PinTarget, } | { "action": "seen", target: PinTarget, version: string, expect: string, } | { "action": "remove", target: PinTarget, version: string, };
export type ChangeQueue = { id: string, generation: number, change: QueueChange, 
/**
 * The answer to `agents.folder_trust`, when this request may open the tool.
 */
trust?: TrustAnswer, 
/**
 * The user confirmed ending what still runs (`agents.work_running`).
 */
stopRunning?: boolean, 
/**
 * `state` of the `agents.work_running` the user confirmed.
 */
confirmed?: string, };
export type ChangeRange = { oldStart: number, oldCount: number, newStart: number, newCount: number, contribution: Contribution, turn: string | null, generation: number | null, };
export type ChangeStatus = "added" | "modified" | "deleted" | "renamed" | "unmerged";
export type ChangedPart = "definition" | "row" | "value";
export type ChatAnswer = { "type": "choice", choice: ChatChoice, } | { "type": "fields", fields: Array<FieldAnswer>, };
export type ChatApplies = { model: Applies, effort: Applies, 
/**
 * In the order of `ChatConversation.permissions`.
 */
permission: Array<Applies>, 
/**
 * For a change to the tool's own setting.
 */
permissionDefault: Applies, };
export type ChatAsk = { "type": "permission", action: PermissionAction, subject: string, folder?: string, files: Array<ChatFile>, reason?: string, } | { "type": "question", 
/**
 * Who asks: `None` is the tool itself.
 */
asker?: string, text: string, fields: Array<ChatField>, };
export type ChatChoice = "allowOnce" | "allowChat" | "refuse" | "refuseAndStop" | "accept";
export type ChatCommand = { name: string, description: string, };
export type ChatContent = { "type": "text", text: string, 
/**
 * The IDs of images that were attached to the task before.
 */
images?: Array<string>, } | { "type": "command", name: string, args: string, };
export type ChatConversation = { delegatedBy: TaskRef | null, delegates: boolean, id: string, generation: number, head: number, process: ChatProcess, tool: string, turn: ChatTurn | null, 
/**
 * When the instruction that is being sent and has no turn yet was sent.
 */
sending: number | null, 
/**
 * When the stop of the open turn was sent, whether by `agents.interrupt` or with an answer
 * to a request. Its end is waited for: the screen shows the turn as stopping, and measures
 * from here how long the tool has not answered.
 */
stopping: number | null, 
/**
 * An `agents.interrupt` of the open turn is out and has not failed: pressing it again does
 * nothing. False beside `stopping` when only an answer asked for the stop; the tool may then
 * go on, so the turn can still be interrupted.
 */
interrupting: boolean, 
/**
 * When the compaction was asked.
 */
compacting: number | null, 
/**
 * The positions of the open requests, oldest first.
 */
requests: Array<number>, queue: ChatQueue, failure: ChatFailure | null, 
/**
 * Review the target in a new task before starting the tool again.
 */
needsNewTask?: boolean, chosen: ChosenSettings, 
/**
 * What the tool says it uses. This, not `chosen`, is the present value on the screen.
 */
reported: ReportedSettings, 
/**
 * `ConfigureChat.version` of the next change.
 */
settingsVersion: number, 
/**
 * The changes that have not reached the tool.
 */
pending: Array<ChatPending>, 
/**
 * The chosen values the last accepted instruction carried, or those a newly opened tool got.
 * `None` when it was never opened.
 */
carried: ChosenSettings | null, 
/**
 * The permissions that can be chosen, narrowest first.
 */
permissions: Array<PermissionChoice>, 
/**
 * Why there are none to choose from. `None` where there are, or the profile is gone.
 */
permissionLockedBy: PermissionLock | null, 
/**
 * `None` when the tool has not told yet.
 */
models: Array<ChatModel> | null, applies: ChatApplies, features: ChatFeatures, 
/**
 * `None` when the tool has not told yet.
 */
commands: Array<ChatCommand> | null, context: ContextUse | null, tokens: TokenCount | null, 
/**
 * The background work the tool told of. `None` when it cannot be known.
 */
work: Array<ChatWork> | null, folderSettings: FolderSettings | null, 
/**
 * The tool is asked again and again to open: another program has the conversation.
 */
waitsTool?: boolean, };
export type ChatFailure = { "type": "start", text: string, } | { "type": "prepare", code: number, } | { "type": "open", why: OpenFailure, } | { "type": "lost" };
export type ChatFeatures = { steer: boolean, compact: boolean, 
/**
 * The tool reads text that starts with "/" as a command.
 */
slashText: boolean, 
/**
 * The tool tells which background work it has.
 */
work: boolean, 
/**
 * An instruction can carry images.
 */
images: boolean, 
/**
 * Interrupting the turn also ends subagents running in the background.
 */
stopsSubagents?: boolean, };
export type ChatField = { name: string, label: string, kind: FieldKind, options: Array<FieldOption>, preset: Array<string>, required: boolean, 
/**
 * A value outside `options` may be typed.
 */
other: boolean, secret: boolean, 
/**
 * Of a text that is not secret: it may have several lines.
 */
multiline?: boolean, };
export type ChatFile = { path: string, change: ChatFileChange, diff: string, leftOut: number, };
export type ChatFileChange = { "type": "add" } | { "type": "edit" } | { "type": "delete" } | { "type": "move", to: string, } | { "type": "write" };
export type ChatImage = { id: string, name: string, 
/**
 * What its first bytes say: PNG, JPEG, GIF or WebP.
 */
mime: string, size: number, };
export type ChatItemBody = { "kind": "user", text: string, 
/**
 * The id of the instruction Devbox sent, written by the actor. An adapter only reports
 * what somebody else said, so it is always `None` there.
 */
instruction?: string, 
/**
 * The images of that instruction. Written by the actor too.
 */
images?: Array<ChatImage>, } | { "kind": "answer", text: string, 
/**
 * Questions whose answer goes back as the next instruction.
 */
questions: Array<ChatField>, } | { "kind": "thinking", text: string, } | { "kind": "command", command: string, folder?: string, output: ChatOutput, exitCode?: number, status: ItemStatus, } | { "kind": "files", files: Array<ChatFile>, 
/**
 * Files left out because there were more than an item holds.
 */
more: number, status: ItemStatus, } | { "kind": "tool", name: string, server?: string, input: string, output: ChatOutput, status: ItemStatus, } | { "kind": "plan", text: string, 
/**
 * Only an explicitly empty plan resets progress. Missing steps leave it untouched.
 */
steps?: Array<ChatPlanStep>, } | { "kind": "request" } & ChatRequest | { "kind": "compaction", status: ItemStatus, } | { "kind": "notice", level: NoticeLevel, code: NoticeCode, 
/**
 * What the tool said, if anything. The app words our own notices from `code`.
 */
text: string, } | { "kind": "preparation", output: ChatOutput, exitCode?: number, status: ItemStatus, } | { "kind": "hidden", name: string, };
export type ChatModel = { value: string, label: string, efforts: Array<string>, defaultEffort?: string, isDefault: boolean, };
export type ChatOutput = { text: string, 
/**
 * Bytes taken out of the middle. 0 means the text is whole.
 */
leftOut: number, };
export type ChatPending = { key: SettingKey, 
/**
 * `None` leaves it to the tool's own settings.
 */
value: string | null, state: PendingState, 
/**
 * The tool's words.
 */
message: string | null, 
/**
 * When it came to this state.
 */
atMs: number, };
export type ChatPlanProgress = "pending" | "inProgress" | "completed" | "failed" | "skipped";
export type ChatPlanStep = { text: string, status: ChatPlanProgress, };
export type ChatProcess = "off" | "starting" | "on" | "unknown";
export type ChatQueue = { 
/**
 * Continue retries a blocked opening even when no instruction waits.
 */
reopening?: boolean, paused: PauseReason | null, 
/**
 * The instruction that goes out before the reservations, also while they are stopped.
 */
direct: string | null, 
/**
 * The unfinished ones only.
 */
items: Array<QueuedInstruction>, };
export type ChatRequest = { id: string, 
/**
 * The key of the item this request is about.
 */
about?: string, 
/**
 * The name of the child session at the time it made the request.
 */
requester?: string, ask: ChatAsk, answers: Array<ChatChoice>, 
/**
 * Of an approval that is answered in the tool's own words: these stand in for the choices
 * that allow. `ChatAnswer::Fields` with the one field `option` picks one.
 */
options?: Array<ToolOption>, 
/**
 * Everything asked is here. If not, an approval or a question can only be refused.
 */
complete: boolean, state: RequestState, };
export type ChatSummary = { generation: number, process: ChatProcess, 
/**
 * Instructions that wait to be sent.
 */
waiting: number, 
/**
 * Whether the delivery of an instruction is not confirmed.
 */
unknown: boolean, };
export type ChatSupport = { "state": "unsupported" } | { "state": "terminal", message: string, } | { "state": "missing", command: string, } | { "state": "old", version: string, needs: string, } | { "state": "signIn" } | { "state": "failed", message: string, } | { "state": "ready", 
/**
 * What a tool the user registered calls itself.
 */
name?: string, version: string | null, 
/**
 * The last version with which a real conversation went through on this PC.
 */
worked: string | null, 
/**
 * `None` when the tool did not answer.
 */
models: Array<ChatModel> | null, permissions: Array<PermissionChoice>, steps: Array<PermissionSteps>, features: ChatFeatures, support: Array<[SupportItem, Support]>, 
/**
 * The options of the profile's command that a conversation drops. `None` when the
 * command cannot be read as words.
 */
ignored: Array<IgnoredOption> | null, };
export type ChatTimeline = { 
/**
 * In the order on the screen.
 */
items: Array<TimelineItem>, 
/**
 * After `after_change` or without `before`: everything up to this change is in the answer;
 * read on from it. With `before`, the conversation's number at that moment, which says
 * nothing about rows read earlier and must not be adopted.
 */
change: number, 
/**
 * After `after_change`, that more rows were written; otherwise, that there are older rows.
 */
more: boolean, };
export type ChatTurn = { id: string, by: TurnBy, startedMs: number, };
export type ChatWork = { id: string, command: string, turn?: string, 
/**
 * Only true for work also seen among the tool's processes.
 */
process: boolean, 
/**
 * True only for work known to be a background subagent.
 */
subagent?: boolean, 
/**
 * ACP child sessions only. They may be cancelled when advertised, never closed.
 */
canCancel?: boolean, };
export type Check = { id: string, status: Status, message: string, fix: string | null, 
/**
 * Where a `tool.*` row's tool is, from the full check only.
 */
tool?: ToolCheck, };
export type CheckNoteImages = { path: string, token: string, };
export type CheckRef = { id: string, };
export type ChildNews = { id: number, number: number, task: string, what: NewsKind, atMs: number, };
export type ChildResult = { text: string | null, shortenedFrom: number | null, };
export type ChildState = "preparing" | "running" | "waiting" | "paused" | "stopping" | "unsure" | "finished" | "failed" | "stopped" | "inTerminal" | "closed" | "deleted";
export type Choice = { value: string, name: string, };
export type ChosenSettings = { model?: string, effort?: string, permission?: string, };
export type ClaimDocument = { key: DocKey, policy: DocPolicy, windowId: string, };
export type Claimed = { key: DocKey, leaseId: string | null, rev: DiskRev | null, text: string | null, eol: Eol, bom: boolean, readOnly: ReadOnly | null, journal: JournalView | null, journalOrigin?: string, };
export type CleanupAgents = { projectId: string, worktrees: Array<string>, branches: Array<string>, };
export type CleanupCandidate = { path: string | null, branch: string, oid: string, };
export type CleanupCandidates = { projectId: string, };
export type CleanupOptions = { worktrees: Array<string>, branches: Array<string>, 
/**
 * The listed work folders and branches of tasks that closed by squash or PR and whose
 * automatic cleanup failed: the branch's own commits are not on the base branch, though what
 * they changed is there or in the PR. Listed only while the rest of the rule holds (Ruling 60).
 */
offBase?: Array<string>, 
/**
 * Work folders of closed tasks that pass every other check but hold initialized submodules.
 * Git removes such a folder only with force, which devbox never uses, so neither it nor its
 * branch is offered: the list names it with how to remove it.
 */
submodules?: Array<string>, 
/**
 * Work folders that would be offered but something is inside; neither they nor their
 * branches are.
 */
inUse?: Array<UsedFolder>, };
export type CloneProject = { url: string, dir: string | null, };
export type CloseAgent = { id: string, 
/**
 * Only a confirmation that showed the tool running sends true.
 */
stopRunning: boolean, 
/**
 * `state` of the `agents.work_running` the user confirmed.
 */
confirmed?: string, missingGit?: boolean, };
export type CloseHow = "merged" | "pullRequest" | "discarded" | "archived" | "ended" | "imported";
export type CloseSession = { id: string, };
export type CodeSnapshot = { 
/**
 * The physical checkout, also used by the Git comparison. The scoped worktree
 * identity below still binds the project and command directory separately.
 */
checkout?: string, worktree: string, head: string, index: string, changes: string, definition: string, };
export type CollectionExpect = { "kind": "digest", digest: string, } | { "kind": "absent" };
export type CollectionFile = { path: string, size: number, digest: string | null, 
/**
 * 프로젝트 파일이 비밀 참조·파일 부분·stdio 명령을 쓰면 이 PC에서 그 digest를 검토했을 때만 참.
 */
reviewed: boolean, 
/**
 * 권한 등으로 읽지 못한 파일. 목록 전체를 실패시키지 않고 이 항목만 표시한다.
 */
unreadable: boolean, };
export type CollectionList = { root: CollectionRoot, items: Array<CollectionFile>, 
/**
 * 루트당 2,000개를 넘으면 참.
 */
truncated: boolean, };
export type CollectionRoot = { "kind": "personal" } | { "kind": "project", projectId: string, };
export type CollectionsChange = { root: CollectionRoot, rev: string, };
export type CollectionsQuery = { root: CollectionRoot, };
export type Commit = { sha: string, subject: string, author: string, timeMs: number, };
export type CommonError = { "code": "internal" } | { "code": "invalid_params", "detail": { reason: string, } } | { "code": "method_not_found", "detail": { method: string, } } | { "code": "hello_required" } | { "code": "cancelled" } | { "code": "daemon_restarting" } | { "code": "request_capacity" } | { "code": "result_unknown" } | { "code": "not_found" } | { "code": "secrets_locked" };
export type CompactChat = { id: string, generation: number, };
export type CompareReason = "unavailable" | "changed" | "tooLarge" | "unsupported" | "binary" | "missingBase";
export type CompareTasks = { ids: Array<string>, };
export type ComparedFile = { 
/**
 * Both names of a move must stay inside the task's part of a monorepo.
 */
inWorkdir: boolean, path: string, oldPath: string | null, status: ChangeStatus, 
/**
 * Current file digest, or the blob object ID from an immutable review.
 */
revision: string | null, staged: boolean, unstaged: boolean, untracked: boolean, conflicted: boolean, additions: number | null, deletions: number | null, ranges: Array<ChangeRange>, reason: CompareReason | null, };
export type Comparison = { items: Array<TaskComparison>, overlaps: Array<ChangeOverlap>, };
export type CompletionCriterion = { label: string, source: CriterionSource, };
export type ConfigureChat = { id: string, generation: number, 
/**
 * `ChatConversation.settings_version` the change was made from.
 */
version: number, change: SettingChange, 
/**
 * The user confirmed that the permission gets wider.
 */
widen?: boolean, 
/**
 * The user confirmed ending what still runs (`agents.work_running`).
 */
stopRunning?: boolean, 
/**
 * `state` of the `agents.work_running` the user confirmed.
 */
confirmed?: string, trust?: TrustAnswer, };
export type ConfirmWorkflow = { id: string, expect: number, step: string, approve: boolean, };
export type ConflictApply = { target: SourceTarget, path: string, resolution: string | null, token: ConflictToken, };
export type ConflictEntry = { path: string, kind: ConflictKind, };
export type ConflictKind = "modifyModify" | "deleteModify" | "addAdd" | "other";
export type ConflictLabels = { base: string, ours: string, theirs: string, rebase: boolean, };
export type ConflictPreview = { base: string | null, ours: string | null, theirs: string | null, merged: string | null, labels: ConflictLabels, token: ConflictToken, textSupported: boolean, };
export type ConflictToken = { target: SourceTarget, path: string, worktreeHash: string, stageOids: [string | null, string | null, string | null], identity: string, };
export type ConnectionChange = { connection: string, task: string | null, rev: string, };
export type ConnectionCommit = { intent: ConnectionIntent, expect: string, };
export type ConnectionConfig = { name: string, protocol: ExternalProtocol, endpoint: string, cardUrl: string | null, secretRef: string | null, write: boolean, };
export type ConnectionError = { "code": "connections.refused", "detail": { reason: ExternalFault, } };
export type ConnectionHistory = { id: string, before: string | null, origin: string | null, };
export type ConnectionInfo = { name: string, description: string, skills: Array<string>, binding: AgentBinding, canSend: boolean, canCancel: boolean, streaming: boolean, };
export type ConnectionIntent = { previousUpdate: number | null, connection: string, version: number, nonce: string, origin: string | null, previous: string | null, input: ExternalInput | null, };
export type ConnectionKey = { id: string, version: number, };
export type ConnectionList = { next: string | null, rev: string, items: Array<AgentConnection>, };
export type ConnectionPreview = { intent: ConnectionIntent, expect: string, operation: ExternalOperation, endpoint: string, protocol: ExternalProtocol, remoteId: string | null, threadId: string | null, masked: number, };
export type ConnectionRead = { id: string, version: number, page: string | null, };
export type ContainerAction = "start" | "stop" | "restart";
export type ContainerActionParams = { id: string, action: ContainerAction, expect: ContainerExpectation, };
export type ContainerActionResult = { id: string, action: ContainerAction, undo: ContainerActionParams | null, };
export type ContainerError = { "code": "runtime.container_invalid_id" } | { "code": "runtime.container_unavailable" } | { "code": "runtime.container_failed" } | { "code": "runtime.container_timeout" } | { "code": "runtime.container_output_limit" } | { "code": "runtime.container_invalid_output" } | { "code": "runtime.container_cancelled" } | { "code": "runtime.container_gone" } | { "code": "runtime.container_changed", "detail": { name: string, state: string, } };
export type ContainerExpectation = { 
/**
 * Docker's own state word.
 */
state: string, };
export type ContainerFreshness = "recent" | "now";
export type ContainerInfo = { id: string, name: string, image: string, state: string, status: string, ports: string, composeProject?: string, 
/**
 * The registered project whose folder holds the container's Compose working directory.
 */
projectId?: string, };
export type ContainerPorts = { state: ContainerReadState, 
/**
 * When Docker last answered with its containers. Absent when it never did, or when the
 * port text of this answer cannot be read.
 */
readMs?: number, };
export type ContainerReadState = "read" | "notInstalled" | "notAnswering" | "tooSlow" | "unreadable";
export type ContainerUnavailableReason = "cliMissing" | "daemonUnavailable";
export type ContainersQuery = Record<symbol, never>;
export type ContainersResult = { available: boolean, 
/**
 * The project list could not be read. Items can still be listed without attribution.
 */
projectsUnavailable: boolean, reason?: ContainerUnavailableReason, items: Array<ContainerInfo>, };
export type ContextBundle = { id: string, projectId: string | null, version: number, name: string, sources: Array<ContextSource>, recipe: TaskRecipe | null, };
export type ContextKind = "answer" | "file" | "diff" | "log" | "note" | "run" | "definition";
export type ContextSide = "old" | "new";
export type ContextSource = { kind: ContextKind, 
/**
 * A relative path, an existing record id or a log title. Never an executable command.
 */
target: string, 
/**
 * Inclusive one-based range in the selected source revision.
 */
start: number, end: number, revision: string, excerpt: string, projectId?: string, task?: string, view?: string, root?: string, side?: ContextSide, prefix?: string, position?: number, turn?: string, startColumn?: number, endColumn?: number, masked?: number, };
export type ContextUse = { 
/**
 * `None` until the next answer tells it, as right after a compaction.
 */
used: number | null, size: number | null, };
export type Contribution = "ai" | "unknown";
export type ControlWorkflow = { id: string, expect: number, };
export type ConversationAction = "startNew" | "archive";
export type CookieInfo = { name: string, value: string, domain: string, path: string, secure: boolean, httpOnly: boolean, expiresMs: number | null, };
export type CookieJarRef = { jar: string, };
export type CookieList = { cookies: Array<CookieInfo>, };
export type CreateAgentTask = { projectId: string, title: string, profile: string, baseBranch: string | null, worktree: boolean, prompt: string, 
/**
 * The name of the new branch without its `agent/` prefix. Left out, the name comes from the
 * title and gets a number when it is taken. Given, it is used exactly or refused with
 * `agents.branch_exists`; only a task with a work folder has a branch to name.
 */
branch?: string, };
export type CreateDatabase = { 
/**
 * Vault-relative folder, `""` for the vault root.
 */
folder: string, name: string, id: string, };
export type CreateNote = { 
/**
 * Vault-relative folder, `""` for the vault root.
 */
folder: string, title: string, 
/**
 * Template name from `notes.templates`, or `null` for the default body.
 */
template: string | null, };
export type CreateRow = { database: ShownDatabase, id: string, title: string, };
export type CreateSession = { projectId: string | null, cwd: string | null, title: string | null, command: string | null, attachZellij: string | null, };
export type CreatedNote = { path: string, rev: DiskRev, };
export type CriteriaView = { id: string, version: number, items: Array<CriterionView>, 
/**
 * A closed task reports a receipt from the closing transaction, never today's worktree.
 */
closedMs: number | null, };
export type CriterionSource = { "kind": "manual", checked: boolean, } | { "kind": "check", definition: string, } | { "kind": "review", reviewed: boolean, } | { "kind": "result", task: string, };
export type CriterionStatus = "passed" | "failed" | "pending" | "changedDuring" | "changedAfter" | "unknown";
export type CriterionView = { label: string, source: CriterionSource, status: CriterionStatus, runId: string | null, resultMark: string | null, resultMs: number | null, };
export type CurrentDirectory = { 
/**
 * Absolute, with symbolic links resolved.
 */
path: string, };
export type DaemonInfo = { version: string, instance: string, pid: number, startedMs: number, dataDir: string, configPath: string, 
/**
 * What runs on defaults or is off since this daemon started; absent when nothing is.
 */
startupProblems?: Array<StartupProblem>, 
/**
 * Where a shell opens when nothing else chooses a folder.
 */
homeDir?: string, 
/**
 * Absent while notes are off.
 */
notesVault?: string, 
/**
 * The vault folder with symbolic links followed. Absent while notes are off or when
 * the folder is not found.
 */
notesVaultReal?: string, };
export type DaemonPerformance = { cpuPercent: number, rssBytes: number, sampleMs: number, };
export type DailyNote = { path: string, created: boolean, };
export type DailyParams = { 
/**
 * `YYYY-MM-DD`; `null` is today (local).
 */
date: string | null, };
export type DatabaseAt = { "by": "path", path: string, } | { "by": "id", id: string, };
export type DatabaseChange = { "kind": "add_view", view: View, } | { "kind": "set_view", view: View, origins?: ViewOrigins, } | { "kind": "remove_view", id: string, } | { "kind": "add_field", field: Field, 
/**
 * The view that shows it, as its last column.
 */
view: string | null, } | { "kind": "rename_field", key: string, name: string, } | { "kind": "set_options", key: string, options: Array<Choice>, } | { "kind": "remove_field", key: string, };
export type DatabaseCreated = { path: string, id: string, };
export type DatabaseDefinition = { id: string, rev: string, fieldsRev: string, fields: Array<Field>, views: Array<View>, };
export type DatabasePage = { path: string, title: string, };
export type DatabaseUpdated = { definition: DatabaseDefinition, };
export type DatabaseView = { 
/**
 * Version of the database views.
 */
rev: string, path: string, title: string, id: string | null, 
/**
 * Only one of this and `problem` is there.
 */
definition: DatabaseDefinition | null, problem: DefinitionProblem | null, 
/**
 * The view that is drawn: the first one when the asked ID is not there.
 */
view: string | null, 
/**
 * One for a table. A board has one for each choice and one for the rest. A cursor
 * gets its group only.
 */
groups: Array<RowGroup>, 
/**
 * Rows that pass the filters.
 */
count: number, 
/**
 * All rows of this database.
 */
total: number, incomplete: Incomplete | null, };
export type DayActivity = { rev: string, date: string, totalMs: number, apps: Array<AppMs>, projects: Array<ProjectMs>, 
/**
 * Top 50 non-empty titles.
 */
titles: Array<TitleMs>, 
/**
 * 24 local hours.
 */
hours: Array<HourMs>, };
export type DayQuery = { 
/**
 * Local date `YYYY-MM-DD`.
 */
date: string, };
export type DayTotal = { date: string, totalMs: number, };
export type DebugError = { "code": "debug.unsupported" };
export type DefineExpectation = "absent" | { "existing": Definition };
export type DefineResult = { rev: string, definition: Definition, };
export type DefineRun = { owner?: RunOwner, projectId?: string, def: RunDef, saveTo: SaveTo, expect?: DefineExpectation, 
/**
 * Personal only. Omitting this creates a new definition.
 */
expected?: Definition, };
export type Definition = { source: DefinitionSource, def: RunDef, };
export type DefinitionCursor = { id: string, shadowed: boolean, };
export type DefinitionKind = "task" | "service";
export type DefinitionList = { rev: string, defs: Array<Definition>, shadowed: Array<Definition>, runs: Array<Run>, trust: TrustPreviewStatus, nextCursor: DefinitionCursor | null, };
export type DefinitionProblem = { kind: ProblemKind, 
/**
 * Where in the JSON, as `views[1].groupBy`.
 */
at?: string, 
/**
 * Line of the file, from 1.
 */
line?: number, 
/**
 * Depends on `kind`: the line of the first block for `two_blocks`, Korean text such
 * as `65개(64개까지)` for `limit`, else what was written where it went wrong.
 */
found?: string, 
/**
 * The pages that share an ID.
 */
paths: Array<string>, };
export type DefinitionSource = "projectFile" | "thisPc";
export type DefinitionState = { "state": "known", source: DefinitionSource, needsApproval: boolean, } | { "state": "gone" } | { "state": "unknown" };
export type DelegateLink = "off" | "waiting" | "on" | "missing";
export type Delegation = { version: number, enabled: boolean, budgetUncertain?: boolean, pairs: Array<SeenPair>, used: number, limit: number, runningLimit: number, step: Rights | null, link: DelegateLink, refused: RefusedStart | null, };
export type DeleteBundle = { id: string, version: number, };
export type DeleteFile = { root: CollectionRoot, path: string, digest: string, };
export type DeleteHistory = { 
/**
 * 1 to 200 tasks. One that is named twice counts once.
 */
ids: Array<string>, confirmedCleanup?: Array<string>, };
export type DeletePreset = { id: string, version: number, };
export type DeleteSourceFile = { key: DocKey, expect: DiskRev, };
export type DeletedHistory = { 
/**
 * Also those that were deleted before.
 */
deleted: Array<string>, kept: Array<KeptHistory>, };
export type DeletedIds = { ids: Array<string>, };
export type Dependency = { ecosystem: Ecosystem, name: string, versions: Array<DependencyVersion>, direct: boolean, };
export type DependencyInventory = { fingerprint: string, locks: Array<LockKind>, dependencies: Array<Dependency>, };
export type DependencySource = "registry" | "git" | "local" | "unknown";
export type DependencyVersion = { version: string, source: DependencySource, direct: boolean, };
export type DepsError = { "code": "deps.invalid_project" } | { "code": "deps.no_lockfile" } | { "code": "deps.unsupported_lock", "detail": { lock: LockKind, } } | { "code": "deps.malformed_lock", "detail": { lock: LockKind, } } | { "code": "deps.missing_manifest", "detail": { lock: LockKind, } } | { "code": "deps.limit_exceeded" } | { "code": "deps.unsafe_path" } | { "code": "deps.read_failed" } | { "code": "deps.busy" } | { "code": "deps.job_not_found" };
export type DetectRuns = { projectId: string, };
export type Diagnostic = "missing" | "ambiguous" | "limitExceeded" | "invalid" | "unsafePath" | "unavailable";
export type DiffSnapshot = { path: string, oldPath: string | null, staged: boolean, patch: string, hunks: Array<Hunk>, fileOnly: boolean, expect: FileExpect, };
export type Dir = "asc" | "desc";
export type Direction = "sent" | "received";
export type DiscardAgent = { id: string, expect: ReviewExpect & { unmergedCommits: number }, 
/**
 * The user confirmed ending what still runs (`agents.work_running`).
 */
stopRunning?: boolean, 
/**
 * `state` of the `agents.work_running` the user confirmed.
 */
confirmed?: string, };
export type DiscardCheck = { unmergedCommits: number, dirtyFiles: number, headOid: string, fingerprint: string | null, 
/**
 * True when `submodules != SubmoduleState::None`; kept for callers that only check the gate.
 */
hasSubmodules: boolean, 
/**
 * Three-state submodule check: initialized submodules (`present`), check failed (`unknown`),
 * or clear (`none`). Both `present` and `unknown` block discard; part of the fingerprint.
 */
submodules: SubmoduleState, };
export type DiskDocument = { key: DocKey, rev: DiskRev | null, text: string | null, readOnly: ReadOnly | null, };
export type DiskRev = { hash: string, size: number, mtimeNs: string, ino: string, };
export type DocKey = { root: string, path: string, };
export type DocKind = "note" | "code";
export type DocPolicy = { kind: DocKind, };
export type DoctorQuery = { only?: Array<string>, };
export type DoctorReport = { checks: Array<Check>, };
export type DocumentChanged = { key: DocKey, rev: DiskRev | null, };
export type DocumentMoved = { from: DocKey, to: DocKey, };
export type DocumentsError = { "code": "documents.conflict", "detail": { rev: DiskRev | null, } } | { "code": "documents.lease_lost", "detail": { reason: LeaseLoss, } } | { "code": "documents.out_of_scope" } | { "code": "documents.not_found" } | { "code": "documents.not_empty" } | { "code": "documents.exists" } | { "code": "documents.too_large", "detail": { limit: number, } } | { "code": "documents.stale_journal" } | { "code": "documents.unsupported" } | { "code": "documents.invalid_input" };
export type Done = { rev: string, };
export type DropJournal = { key: DocKey, uptoSeq: number, 
/**
 * The caller's lease. While another live lease holds the key the drop is refused, so a
 * read-only window can never remove the holder's journal.
 */
leaseId?: string, origin?: string, pendingOrigin?: string, };
export type EchoParams = { bytes: number, };
export type Ecosystem = "npm" | "cargo" | "go" | "python";
export type EditPlan = { id: string, version: number, steps: Array<PlanStep>, };
export type Empty = Record<symbol, never>;
export type EntryInfo = { key: DocKey, kind: EntryKind, rev: DiskRev, readOnly: ReadOnly | null, };
export type EntryKind = "file" | "directory" | "symlink";
export type EnvSnapshot = { variables: Array<EnvVar>, };
export type EnvVar = { name: string, value: string, sensitive: boolean, origin: VarOrigin, };
export type Eol = "lf" | "crlf";
export type EvidenceValidity = "current" | "changedDuring" | "changedAfter" | "unknown";
export type ExecutionFolder = { path: string, };
export type ExitRecord = { attemptId: string, code: number | null, signal?: string, endedMs: number, by: ExitSource, serviceResult?: string, };
export type ExitSource = "wrapper" | "systemd";
export type Exited = { runId: string, attemptId: string, };
export type Expect = "present" | "absent";
export type ExpectedListener = { addr: string, port: number, };
export type ExportFormat = "csv" | "json";
export type ExportQuery = { 
/**
 * Inclusive local dates, at most 366 days.
 */
from: string, to: string, format: ExportFormat, };
export type Exported = { path: string, };
export type ExternalAnswer = { id: string, cancelled: boolean, payload: string | null, };
export type ExternalArtifact = { name: string, mime: string, text: string, };
export type ExternalDelivery = "pending" | "observed" | "unconfirmed" | "stopped" | "rejected";
export type ExternalEvent = { kind: ExternalEventKind, id: string | null, name: string | null, text: string, };
export type ExternalEventKind = "user" | "answer" | "reasoning" | "tool" | "toolResult" | "plan" | "state" | "progress" | "error" | "system";
export type ExternalFault = "invalid" | "unsupported" | "readOnly" | "changed" | "unavailable" | "auth" | "protocol" | "tooLarge" | "rejected" | "disconnected" | "canceled" | "busy" | "notFound" | "secrets" | "expired";
export type ExternalFetch = { id: string, version: number, remoteId: string, previous: string | null, };
export type ExternalHeader = { id: string, connection: string, version: number, origin: string | null, previous: string | null, operation: ExternalOperation, delivery: ExternalDelivery, state: ExternalState, remoteId: string | null, startedMs: number, updatedMs: number, update: number, fault: ExternalFault | null, };
export type ExternalHistory = { items: Array<ExternalHeader>, more: boolean, rev: string, };
export type ExternalInput = { message: string, answers: Array<ExternalAnswer>, };
export type ExternalInterrupt = { id: string, reason: string, detail: string, expiresAt: string | null, };
export type ExternalKey = { connection: string, task: string, };
export type ExternalOperation = "send" | "resume" | "cancel" | "lookup";
export type ExternalProtocol = "a2a" | "agUi";
export type ExternalSnapshot = { statusId: string | null, remoteId: string | null, contextId: string | null, threadId: string | null, runId: string | null, state: ExternalState, events: Array<ExternalEvent>, artifacts: Array<ExternalArtifact>, interrupts: Array<ExternalInterrupt>, };
export type ExternalState = "unknown" | "submitted" | "working" | "completed" | "failed" | "canceled" | "inputRequired" | "authRequired" | "rejected" | "disconnected";
export type ExternalTask = { header: ExternalHeader, snapshot: ExternalSnapshot, };
export type FailedCheck = { runId: string, definition: string, };
export type FailedRewrite = { path: string, reason: RewriteFailure, };
export type Field = { key: string, type: FieldType, name: string, 
/**
 * Only `select`, `status` and `multi` have them.
 */
options?: Array<Choice>, };
export type FieldAnswer = { name: string, values: Array<string>, };
export type FieldKind = "one" | "many" | "text" | "number" | "date";
export type FieldOption = { 
/**
 * What an answer names the option by. An adapter may map it to a value of the tool's own.
 */
value: string, label: string, description?: string, };
export type FieldType = "text" | "url" | "number" | "date" | "checkbox" | "select" | "status" | "multi";
export type FileChange = { path: string, oldPath: string | null, status: ChangeStatus, added: number, removed: number, };
export type FileEntry = { key: DocKey, name: string, kind: EntryKind, };
export type FileExpect = { fingerprint: string, };
export type FileKey = { key: DocKey, };
export type FileLocation = { path: string, line: number, column: number, };
export type FileRef = { root: CollectionRoot, path: string, };
export type FileText = { text: string, digest: string, reviewed: boolean, };
export type FileTree = { entries: Array<FileEntry>, nextCursor: FileTreeCursor | null, };
export type FileTreeCursor = { after: string, rev: string, };
export type FileTreeQuery = { projectId: string, dir: string, showHidden: boolean, cursor: FileTreeCursor | null, };
export type FilesError = { "code": "files.invalid_input" } | { "code": "files.out_of_scope" } | { "code": "files.not_found" } | { "code": "files.exists" } | { "code": "files.state_changed" } | { "code": "files.not_empty" } | { "code": "files.limit_exceeded" } | { "code": "files.editor_unavailable" };
export type FilesystemInfo = { totalBytes: number, availableBytes: number, usedBytes: number, };
export type Filter = { 
/**
 * A field key, or `title`.
 */
key: string, op: Op, value?: CellValue, };
export type FirstInstruction = { delivery: InstructionDelivery, 
/**
 * When `delivery` last changed.
 */
atMs: number, 
/**
 * Why it was not sent, where the task's own record does not show it.
 */
reason?: FirstInstructionReason, };
export type FirstInstructionReason = "unobserved";
export type FolderChange = { path: string, status: FolderChangeStatus, 
/**
 * A configured filter applies, which did not run.
 */
filtered: boolean, 
/**
 * Another Git repository inside the folder.
 */
repository: boolean, 
/**
 * A symbolic link or a submodule on disk now: neither has a content to read.
 */
link: boolean, submodule: boolean, };
export type FolderChangeStatus = "added" | "modified" | "deleted" | "conflicted" | "untracked";
export type FolderChanges = { items: Array<FolderChange>, truncated: boolean, };
export type FolderCursor = { after: string, rev: string, };
export type FolderEntry = { name: string, kind: EntryKind, };
export type FolderFile = { text: string | null, size: number, unreadable: ReadOnlyReason | null, };
export type FolderFileQuery = { view: string, path: string, };
export type FolderFind = { view: string, query: string, 
/**
 * 1 to 200.
 */
limit: number, };
export type FolderHit = { path: string, kind: EntryKind, };
export type FolderHits = { items: Array<FolderHit>, 
/**
 * The folder holds more files than are searched.
 */
truncated: boolean, };
export type FolderPatch = { patch: string, truncated: boolean, 
/**
 * The partial clone has not downloaded what the patch needs.
 */
missing: boolean, };
export type FolderSettings = "use" | "without" | "notAsked";
export type FolderTarget = { "task": string } | { "session": string };
export type FolderTree = { entries: Array<FolderEntry>, nextCursor: FolderCursor | null, };
export type FolderTreeQuery = { view: string, dir: string, showHidden: boolean, cursor: FolderCursor | null, };
export type FolderUser = { kind: FolderUserKind, id: string, name: string, };
export type FolderUserKind = "agent" | "terminal" | "run";
export type FolderView = { id: string, path: string, git: boolean, };
export type FolderViewRef = { view: string, };
export type FoldersError = { "code": "folders.source_not_found" } | { "code": "folders.gone", "detail": { path: string, } } | { "code": "folders.private", "detail": { path: string, } } | { "code": "folders.not_found" } | { "code": "folders.entry_not_found" } | { "code": "folders.state_changed" } | { "code": "folders.limit_exceeded" } | { "code": "folders.invalid_input" } | { "code": "folders.no_permission" } | { "code": "folders.not_repo" } | { "code": "folders.git_unsupported" } | { "code": "folders.git_failed" } | { "code": "folders.diff_too_large" } | { "code": "folders.diff_not_text" };
export type FollowUp = { atMs: number, text: string, instructionId?: string, delivery?: InstructionDelivery, };
export type FrontProblem = { "kind": "open" } | { "kind": "too_large" } | { "kind": "twice", key: string, first: number, second: number, } | { "kind": "unread", line: number, } | { "kind": "not_properties", line: number, };
export type GetAgent = { id: string, };
export type GetAgentHistory = { 
/**
 * 0 to 200 characters. Without a word, the last closed tasks are listed.
 */
text: string, profile?: string, place?: AgentHistoryPlace, 
/**
 * Closed at this time or later.
 */
fromMs?: number, 
/**
 * Closed before this time.
 */
toMs?: number, 
/**
 * The `next` of the page before.
 */
cursor?: string, 
/**
 * 1 to 50, 30 when left out.
 */
limit?: number, };
export type GetAgentPatch = { id: string, path: string, };
export type GetAttachment = { 
/**
 * The task.
 */
id: string, image: string, };
export type GetCapabilities = { profile: string, 
/**
 * Ask the tool again instead of using a remembered answer.
 */
fresh?: boolean, };
export type GetChild = { id: string, number: number, news?: number, };
export type GetDeleted = { 
/**
 * 1 to 500 tasks.
 */
ids: Array<string>, };
export type GetFolderWorkers = { path: string, id?: string, };
export type GetImportCandidates = { profile: string, folder: string, 
/**
 * The `next` of the page before.
 */
cursor?: string, };
export type GetKeep = { 
/**
 * Counts for 30, 90 or 180 days. Without it, for the chosen ones.
 */
days?: number, };
export type GetOutline = { id: string, before: number | null, };
export type GetPlan = { id: string, source: PlanSource, version: number | null, };
export type GetProjectConfig = { id: string, };
export type GetTimeline = { id: string, 
/**
 * The page of rows before this position. Without it and `after_change`, the last page.
 */
before?: number, 
/**
 * The rows written after this change.
 */
afterChange?: number, limit?: number, resume?: Array<ResumeText>, };
export type GetTurnChanges = { id: string, turn?: string, };
export type GitBranchDeleteParams = { target: SourceTarget, branch: string, oid: string, force: boolean, expect: SourceExpect, };
export type GitChanged = { projectId: string, worktreeId: string | null, };
export type GitCheckoutParams = { target: SourceTarget, branch: string, create?: boolean, expect: SourceExpect, };
export type GitCleanupParams = { target: SourceTarget, candidates: Array<CleanupCandidate>, };
export type GitCommitParams = { target: SourceTarget, message: string, amend: boolean, expect: SourceExpect, };
export type GitConfigWarning = { key: string, };
export type GitDiffQuery = { target: SourceTarget, path: string, staged: boolean, };
export type GitFileChange = { target: SourceTarget, path: string, hunk?: string, expect: FileExpect, };
export type GitLogQuery = { target: SourceTarget, path?: string, limit: number, skip: number, };
export type GitOperation = { id: string, target: SourceTarget, state: GitOperationState, error: SourceGitError | null, current: RemoteExpect | null, remoteOid: string | null, completionUnknown: boolean, };
export type GitOperationQuery = { target: SourceTarget, operationId: string, };
export type GitOperationState = "running" | "succeeded" | "failed" | "cancelled";
export type GitPathQuery = { target: SourceTarget, path: string, };
export type GitPullParams = { target: SourceTarget, rebase: boolean, expect: RemoteExpect, };
export type GitPushParams = { target: SourceTarget, forceWithLease: boolean, expect: RemoteExpect, };
export type GitStashAction = { "action": "push", message: string, includeUntracked: boolean, } | { "action": "apply", oid: string, } | { "action": "pop", oid: string, };
export type GitStashDropParams = { target: SourceTarget, oid: string, expect: SourceExpect, };
export type GitStashParams = { target: SourceTarget, payload: GitStashAction, expect: SourceExpect, };
export type GitTargetQuery = { target: SourceTarget, };
export type GraphqlMethod = "post" | "get";
export type GrpcCall = { target: string, 
/**
 * `package.Service/Method`(목록의 `fullName`).
 */
method: string, 
/**
 * 요청 메시지 JSON 텍스트(변수·비밀 참조 가능).
 */
json: string, metadata: Array<HeaderRow>, tls: TlsOptions, env: EnvSnapshot, timeoutMs: number, protoFiles: Array<string> | null, origin: RequestOrigin | null, };
export type GrpcCatalog = { source: CatalogSource, services: Array<GrpcService>, };
export type GrpcEvent = { "type": "headers", metadata: Array<Pair>, } | { "type": "message", json: string, } | { "type": "trailers", code: number, message: string, metadata: Array<Pair>, } | { "type": "failed", error: WireError, };
export type GrpcMethod = { name: string, 
/**
 * `package.Service/Method`.
 */
fullName: string, clientStreaming: boolean, serverStreaming: boolean, 
/**
 * 입력 메시지 기본값(JSON 텍스트).
 */
inputDefault: string, };
export type GrpcService = { name: string, methods: Array<GrpcMethod>, };
export type GrpcTarget = { 
/**
 * `http://host:port`(평문 h2c) 또는 `https://host:port`(요청 TLS 설정). 변수·비밀 참조 가능.
 */
target: string, metadata: Array<HeaderRow>, tls: TlsOptions, env: EnvSnapshot, 
/**
 * 있으면 reflection 대신 이 `.proto` 파일들(WSL 절대 경로)을 protox로 해석한다.
 */
protoFiles: Array<string> | null, };
export type HandoverFile = { path: string, status: ChangeStatus, };
export type HeaderRow = { row: number, name: string, value: string, };
export type HistoryEntry = { id: string, sentAtMs: number, method: string, url: string, snapshot: RequestSnapshot, tlsVerify: boolean, runId: string | null, origin: RequestOrigin | null, outcome: HistoryOutcome, error: WireError | null, response: HistoryResponse | null, bodyBase64: string, bodyTruncated: boolean, };
export type HistoryId = { id: string, };
export type HistoryKeep = { 
/**
 * The chosen days that a task is kept after it was closed. `None`: until the user deletes it.
 */
days: number | null, 
/**
 * Tasks that would be deleted now for the days asked about.
 */
count: number, 
/**
 * Tasks just as old that would stay: their work folder or their branch is still there, or
 * that cannot be told.
 */
skipped: number, };
export type HistoryOutcome = "ok" | "failed" | "cancelled";
export type HistoryPage = { items: Array<HistorySummary>, next: string | null, };
export type HistoryQuery = { before: string | null, limit: number, origin: RequestOrigin | null, };
export type HistoryResponse = { status: number, reason: string, httpVersion: string, headers: Array<Pair>, redirects: Array<Redirect>, elapsedMs: number, sizeBytes: number, binary: boolean, };
export type HistorySummary = { id: string, sentAtMs: number, method: string, url: string, status: number | null, elapsedMs: number, sizeBytes: number, outcome: HistoryOutcome, runId: string | null, origin: RequestOrigin | null, };
export type HookSource = "claude" | "codex" | "setup" | "exit" | "opencode" | "pi" | "antigravity";
export type Hooks = "claude" | "codex" | "opencode" | "pi" | "antigravity" | "omp" | "none" | "synthetic";
export type HourMs = { 
/**
 * Local hour `0..=23`.
 */
hour: number, ms: number, };
export type Hunk = { id: string, patch: string, };
export type IgnoredOption = { name: string, 
/**
 * It is about approvals or the sandbox, and nothing the command says of these holds: the
 * start window tells the user so.
 */
rights: boolean, };
export type ImageCheck = { current: boolean, };
export type ImageProblem = "empty" | "too_large" | "unsupported" | "dimensions" | "encoding";
export type ImageRefusal = "type" | "size" | "count" | "hash";
export type ImportCandidate = { 
/**
 * The tool's own ID.
 */
id: string, 
/**
 * Empty when the tool has none.
 */
title: string, updatedMs: number | null, 
/**
 * The task that has this conversation already.
 */
task: TaskRef | null, };
export type ImportCandidates = { "state": "list", items: Array<ImportCandidate>, next: string | null, alone: boolean, } | { "state": "byId" } | { "state": "no", reason: ImportRefusal, };
export type ImportRefusal = "changes" | "notFound" | "otherFolder" | "folderSettings" | "signIn" | "failed";
export type ImportSession = { 
/**
 * Chosen by the app, as for `agents.start`.
 */
requestId: string, profile: string, folder: string, 
/**
 * The tool's own ID, all of it.
 */
conversation: string, projectId: string | null, 
/**
 * The user has said that no other program has the conversation open.
 */
alone?: boolean, };
export type ImportedSession = { task: AgentTask, 
/**
 * Devbox had the conversation already: `task` is the one that has it, and nothing was read.
 */
existing: boolean, };
export type Incomplete = { 
/**
 * The first scan has not ended.
 */
scanning: boolean, 
/**
 * A folder or a note could not be read, or the index could not be written.
 */
failed: boolean, 
/**
 * Notes that are not read as text.
 */
unread: number, unreadPaths: Array<string>, };
export type IncompleteReason = "failed" | "target_exists" | "source_missing" | "move_failed" | "unreadable";
export type Ingest = { 
/**
 * `null` outside the app's batch path: session ids are then random.
 */
batch: IngestBatch | null, 
/**
 * At most 1,000.
 */
events: Array<Observation>, 
/**
 * With `batch`: the run's cumulative count of observations its offline
 * buffer dropped (resends repeat it; the daemon adds only the increase).
 * Without: dropped since the previous call.
 */
dropped: number, };
export type IngestBatch = { runId: string, upto: number, };
export type Ingested = { 
/**
 * Events applied; `0` for a batch at or below the run's last `upto`.
 */
accepted: number, };
export type InotifyInfo = { maxUserInstances: number | null, maxUserWatches: number | null, ownedInstances: number, ownedWatches: number, usageComplete: boolean, };
export type InsertNote = { 
/**
 * Echoed from the preview, including after a lost connection.
 */
vault: string, 
/**
 * An outcome lookup never starts a new write.
 */
checkOnly: boolean, target: InsertTarget, 
/**
 * The text as `notes.insert_preview` showed it.
 */
text: string, 
/**
 * 32 lowercase hex digits. A repeated request keeps it, a new insert takes a new one.
 */
operationId: string, };
export type InsertPlace = { "kind": "existing", path: string, } | { "kind": "new", folder: string, title: string, template: string | null, };
export type InsertPreview = { 
/**
 * Identity of the canonical vault directory used for this preview.
 */
vault: string, text: string, masked: number, path: string, rev: DiskRev | null, };
export type InsertSource = { "kind": "task", id: string, label: string, } | { "kind": "run", id: string, label: string, } | { "kind": "log", label: string, };
export type InsertSummary = { 
/**
 * `YYYY-MM-DD`; `null` is today (local).
 */
date: string | null, };
export type InsertTarget = { "kind": "existing", path: string, 
/**
 * The version the user was shown.
 */
rev: DiskRev, } | { "kind": "new", folder: string, title: string, template: string | null, };
export type InsertedNote = { path: string, rev: DiskRev, operationId: string, };
export type InstallLsp = { projectId: string, language: Language, expectedCommand: string, };
export type InstallPlan = { "kind": "wsl", command: string, title: string, shellCommand: string, } | { "kind": "windows", package: WindowsPackage, } | { "kind": "manual", text: string, } | { "kind": "none" };
export type Installed = { terminalId: string, };
export type InstructionDelivery = "pending" | "delivered" | "unknown" | "queued" | "notSent";
export type InstructionState = "queued" | "sending" | "accepted" | "refused" | "unknown" | "withdrawn";
export type InterruptChat = { id: string, generation: number, what: InterruptWhat, children?: Array<string>, };
export type InterruptWhat = { "type": "everything", } | { "type": "instruction", instruction: string, } | { "type": "turn", turn: string, } | { "type": "work", work: string, };
export type InvalidRule = { field: RuleField, 
/**
 * Zero-based position in the submitted list. `TooMany` reports the first
 * entry beyond the limit.
 */
index: number, problem: RuleProblem, };
export type ItemStatus = "running" | "done" | "failed" | "refused" | "stopped";
export type JobQuery = { projectId: string, id: string, };
export type JournalText = { seq: number, baseRev: DiskRev | null, text: string, origin?: string, };
export type JournalView = { seq: number, baseRev: DiskRev | null, text: string | null, 
/**
 * True when `text` did not fit the response budget; read it with `documents.journal_read`.
 */
deferred: boolean, origin?: string, };
export type KeptHistory = { id: string, reason: KeptReason, };
export type KeptReason = "open" | "ending" | "cleaning" | "cleanupUnconfirmed" | "missing" | "children" | "result";
export type KeyPlacement = "header" | "query";
export type KillProcess = { pid: number, signal: KillSignal, expect: ProcessExpectation, };
export type KillResult = { pid: number, 
/**
 * Host TCP listeners verified before signaling. Null means that observation was incomplete.
 */
ports: Array<number> | null, bindings?: Array<PortBinding>, };
export type KillSignal = "term" | "kill";
export type Language = "rust" | "typescript" | "python" | "go" | "bash" | "yaml" | "toml" | "json";
export type LaunchAgent = { tool: string, worktree: boolean, prompt: string | null, };
export type LaunchConfig = { services: Array<string>, terminals: Array<LaunchTerminal>, agents: Array<LaunchAgent>, };
export type LaunchProject = { id: string, };
export type LaunchResult = { services: number, runIds: Array<string>, terminals: number, agents: number, terminalIds: Array<string>, rev: string, };
export type LaunchTerminal = { name: string, command: string | null, };
export type LeaseLoss = "taken" | "expired";
export type LeaseLost = { key: DocKey, leaseId: string, };
export type LeaseRef = { leaseId: string, };
export type LinkKind = "wiki" | "md";
export type ListAgents = { includeClosedHours: number | null, afterId?: string, };
export type ListConnections = { after: string | null, };
export type ListProjects = Record<symbol, never>;
export type ListRuns = { owner?: RunOwner, projectId?: string, cursor: DefinitionCursor | null, };
export type ListSessions = { projectId: string | null, afterId?: string, };
export type LiveText = { position: number, part: number, continuation?: string, text: string, };
export type LockKind = "pnpm" | "npm" | "yarn" | "cargo" | "go" | "poetry" | "uv";
export type LogFilter = { text?: string, regex?: string, streams?: Array<LogStream>, };
export type LogFrom = Tail | { offset: number, };
export type LogLine = { src: LogSource, ts: string, stream: LogStream, text: string, };
export type LogQuote = { text: string, 
/**
 * The lines in `text`.
 */
lines: number, 
/**
 * `skipped` and the lines left out here because the text would be too long.
 */
omitted: number, 
/**
 * The masked places in `text`.
 */
masked: number, };
export type LogSource = { "kind": "run", runId: string, attemptId?: string, } | { "kind": "file", path: string, } | { "kind": "container", id: string, };
export type LogStream = "stdout" | "stderr" | "system";
export type LspError = { "code": "lsp.invalid_input" } | { "code": "lsp.project_not_found" } | { "code": "lsp.missing_server" } | { "code": "lsp.failed" } | { "code": "lsp.limit_exceeded" } | { "code": "lsp.lease_lost" } | { "code": "lsp.outside_project" } | { "code": "lsp.protocol" } | { "code": "lsp.stream_unavailable" } | { "code": "lsp.install_unavailable" };
export type MarkRead = { id: string, mark: string, };
export type MaskText = { text: string, };
export type MaskedText = { 
/**
 * Without colour codes and other control characters. Tabs and line feeds stay.
 */
text: string, 
/**
 * The places that were masked.
 */
count: number, };
export type McpConnect = { transport: McpTransport, env: EnvSnapshot, source: McpSource, };
export type McpEvent = { "type": "view", id: string, event: McpViewEvent, } | { "type": "cancelled", id: string, } | { "type": "authorize", url: string, } | { "type": "ready", serverName: string, serverVersion: string, protocolVersion: string, capabilitiesJson: string, } | { "type": "result", id: string, json: string, } | { "type": "error", id: string, code: number, message: string, } | { "type": "failed", error: WireError, } | { "type": "closed" };
export type McpInput = { "type": "view", id: string, action: McpViewInput, } | { "type": "cancel", id: string, } | { "type": "list", id: string, what: McpList, cursor: string | null, } | { "type": "call", id: string, name: string, argumentsJson: string, } | { "type": "read", id: string, uri: string, } | { "type": "getPrompt", id: string, name: string, argumentsJson: string, };
export type McpList = "tools" | "resources" | "prompts";
export type McpSource = { "kind": "draft" } | { "kind": "file", root: CollectionRoot, path: string, digest: string, };
export type McpTransport = { "kind": "stdio", command: string, args: Array<string>, cwd: string | null, env: Array<Pair>, } | { "kind": "http", url: string, headers: Array<HeaderRow>, tls: TlsOptions, };
export type McpViewEvent = { "type": "opened", view: string, tool: string, uri: string, html: string, inputJson: string, resultJson: string, } | { "type": "approval", view: string, expect: string, name: string, argumentsJson: string, } | { "type": "result", view: string, json: string, } | { "type": "closed", view: string, };
export type McpViewInput = { "type": "open", resultId: string, uri: string, } | { "type": "list", view: string, what: McpList, } | { "type": "read", view: string, uri: string, } | { "type": "prepare", view: string, name: string, argumentsJson: string, } | { "type": "approve", view: string, expect: string, name: string, argumentsJson: string, } | { "type": "dismiss", view: string, expect: string, } | { "type": "close", view: string, };
export type MergeAgent = { id: string, strategy: MergeKind, message: string | null, expect: ReviewExpect & { baseOid: string }, 
/**
 * The user confirmed ending what still runs (`agents.work_running`).
 */
stopRunning?: boolean, 
/**
 * `state` of the `agents.work_running` the user confirmed.
 */
confirmed?: string, };
export type MergeKind = "merge" | "squash" | "rebase";
export type MessageKind = "text" | "binary";
export type MissedPolicy = "skip" | "runOnce";
export type MovedToTerminal = { task: AgentTask, 
/**
 * What the reservations said that were taken back, in the order in which they would have
 * gone out. The window keeps its recovery copy until these reach the draft.
 */
withdrawn: Array<ChatContent>, carriedPermission?: string, uncarriedPermission?: string, };
export type Name = { name: string, };
export type NewsKind = "finished" | "failed" | "stopped";
export type NoParams = Record<symbol, never>;
export type NoteContent = { path: string, text: string, rev: DiskRev, };
export type NoteFound = { 
/**
 * 편집기가 세는 자리. 앞 글의 UTF-16 단위 수이고 `\r\n`은 하나로 센다. BOM은 세지 않고 속성(앞부분)은 센다.
 */
atUtf16: number, 
/**
 * 그 자리의 글, 많아야 256글자. `\r\n`은 `\n`이다. 앱은 지금 글이 이것과 같을 때만 고른다.
 */
text: string, };
export type NoteHit = { path: string, title: string, snippet: string, rangesUtf16: Array<[number, number]>, 
/**
 * `title` 안의 강조. 제목이 맞지 않았으면 비어 있다.
 */
titleRangesUtf16?: Array<[number, number]>, 
/**
 * 본문에서 처음 맞은 자리. 제목만 맞았으면 없다.
 */
found?: NoteFound, };
export type NoteHits = { rev: string, items: Array<NoteHit>, truncated: boolean, };
export type NotePath = { path: string, };
export type NoteTree = { rev: string, items: Array<TreeItem>, nextCursor: string | null, truncated: boolean, 
/**
 * The vault is still being read for the first time, or the last scan could not read a
 * folder or a note: a note that is not listed may still exist.
 */
incomplete: boolean, };
export type NotesChanged = { rev: string, paths: Array<string>, 
/**
 * What the database views show changed: a definition, a row, or what could not be
 * read. Only then does the app read them again.
 */
databases: boolean, };
export type NotesError = { "code": "notes.not_found" } | { "code": "notes.exists" } | { "code": "notes.out_of_vault" } | { "code": "notes.invalid_name" } | { "code": "notes.invalid_template", "detail": { problem: TemplateProblem, } } | { "code": "notes.invalid_image", "detail": { problem: ImageProblem, } } | { "code": "notes.invalid_input" } | { "code": "notes.response_unavailable", "detail": { reason: string, } } | { "code": "notes.response_target_changed" } | { "code": "notes.append_uncertain" } | { "code": "notes.append_operation_mismatch" } | { "code": "notes.busy" } | { "code": "notes.target_unsaved" } | { "code": "notes.link_scan_incomplete" } | { "code": "notes.stale_cursor" } | { "code": "notes.scanning" } | { "code": "notes.note_limit" } | { "code": "notes.state_changed", "detail": { what: ChangedPart, current: CellValue | null, } } | { "code": "notes.row_problem", "detail": { problem: RowProblem, } } | { "code": "notes.front_problem", "detail": { problem: FrontProblem, } } | { "code": "notes.invalid_value", "detail": { problem: ValueProblem, } } | { "code": "notes.definition_problem", "detail": { problem: DefinitionProblem, } } | { "code": "notes.field_in_use", "detail": { views: Array<string>, } } | { "code": "notes.id_taken", "detail": { path: string, free: string, } } | { "code": "notes.row_has_values", "detail": { values: Array<SeenValue>, } } | { "code": "notes.already_row", "detail": { database: string, } } | { "code": "notes.too_large", "detail": { limit: number, } } | { "code": "notes.open_unsaved" } | { "code": "notes.summary_broken" } | { "code": "notes.conflict" } | { "code": "notes.insert_target_changed" } | { "code": "notes.insert_has_secret" } | { "code": "notes.insert_title_has_secret" } | { "code": "notes.insert_vault_changed" } | { "code": "notes.through_link" } | { "code": "notes.not_writable" } | { "code": "secrets_locked" } | { "code": "notes.disabled" };
export type NotesQuery = { text: string, 
/**
 * `1..=50`.
 */
limit: number, };
export type NoticeCode = "tool" | "newConversation" | "startedByTool" | "toolEnded" | "outputLost" | "lineTooLong" | "unknownRequest" | "turnFailed" | "retrying" | "endedQuietly" | "requestLost" | "interruptFailed" | "turnStopped" | "compactFailed" | "idleStopOff" | "importCut" | "importUnreadable" | "delegationOff" | "delegationVersion" | "askerRefused";
export type NoticeLevel = "info" | "warning" | "error";
export type Notification = { id: string, projectId: string | null, runId: string | null, task: string | null, reason: NotificationReason, };
export type NotificationReason = "startLimit" | "folderChanged" | "schedule_failed" | "schedule_trust_required";
export type Observation = { 
/**
 * Per `runId` observation number, from 1.
 */
seq: number, atMs: number, kind: ObservationKind, app: string | null, 
/**
 * Already filtered by the app's privacy rules; the daemon applies them again.
 */
title: string | null, 
/**
 * Epoch ms of the latest user input.
 */
lastInputMs: number, };
export type ObservationKind = "foreground" | "input" | "idle" | "pause";
export type ObserveError = { "code": "observe.invalid_input" } | { "code": "observe.state_changed" } | { "code": "observe.permission_denied" } | { "code": "observe.project_not_found" } | { "code": "observe.source_without_project" } | { "code": "observe.invalid_regex" } | { "code": "observe.file_outside_roots" } | { "code": "observe.source_unavailable" } | { "code": "observe.run_not_found" } | { "code": "observe.invalid_cursor" } | { "code": "observe.limit_exceeded" } | { "code": "observe.stream_unsupported" } | { "code": "secrets_locked" } | { "code": "secrets.key_mismatch" };
export type ObserveQuery = Record<symbol, never>;
export type Op = "is" | "contains" | "before" | "after" | "between" | "any" | "all" | "empty" | "filled";
export type OpenFailure = { "type": "signIn" } | { "type": "gone" } | { "type": "notReopened" } | { "type": "inUse" } | { "type": "otherConversation" } | { "type": "otherSettings" } | { "type": "folderFiles", files: Array<string>, } | { "type": "tooOld", version: string, } | { "type": "tool", message: string, };
export type OpenLogs = { sources: Array<LogSource>, from: LogFrom, filter?: LogFilter, };
export type OpenLsp = { projectId: string, language: Language, };
export type OpenSourceEditor = { key: DocKey, editor: SourceEditor, };
export type Outline = { rows: Array<OutlineAnchor>, before: number | null, };
export type OutlineAnchor = { position: number, kind: AnchorKind, label: string, atMs: number | null, };
export type Overview = { 
/**
 * The revision and the time at which reading began.
 */
rev: string, readMs: number, rows: Array<OverviewRow>, 
/**
 * The same on every page.
 */
unavailable: Array<UnavailableOwner>, nextCursor?: OverviewCursor, };
export type OverviewCursor = { snapshot: string, offset: number, };
export type OverviewGroup = "service" | "task" | "schedule" | "noDefinition";
export type OverviewQuery = { scope: OverviewScope, 
/**
 * Part of a definition ID, in either case.
 */
text: string | null, 
/**
 * Empty selects every group.
 */
kinds: Array<OverviewGroup>, 
/**
 * Empty selects every state.
 */
states: Array<OverviewState>, cursor: OverviewCursor | null, };
export type OverviewRow = { owner: RunOwner, group: OverviewGroup, 
/**
 * The definition ID; without a definition, the one the run recorded.
 */
id: string, definition: DefinitionState, run?: OverviewRun, 
/**
 * The other live runs, newest first, up to 20.
 */
others: Array<OverviewRun>, otherCount: number, schedule?: OverviewSchedule, };
export type OverviewRun = { run: Run, 
/**
 * Absent when it is not known: Windows runs and old records.
 */
folder?: RunFolder, };
export type OverviewSchedule = { task: string, cron: string, nextMs?: number, last?: OverviewScheduleLast, 
/**
 * Only a personal schedule has one; without `on` it has no next time.
 */
consent?: ScheduleUse, };
export type OverviewScheduleLast = { atMs: number, result: ScheduleOutcome, runId?: string, };
export type OverviewScope = { "kind": "all" } | { "kind": "unlinked" } | { "kind": "project", id: string, };
export type OverviewState = "live" | "failed" | "other";
export type Pair = { name: string, value: string, };
export type PairChoice = { id?: string, name: string, profile: string, settings: ChosenSettings, place: PairPlace, shared: boolean, confirm: boolean, step?: Rights, };
export type PairPlace = { "kind": "project", projectId: string, baseBranch: string, } | { "kind": "folder", path: string, };
export type PairProblem = "wider" | "permission" | "shared" | "changed" | "profile" | "launcher" | "askEveryTime" | "project" | "settings";
export type Part = { "kind": "text", name: string, value: string, contentType: string | null, } | { "kind": "file", name: string, path: string, fileName: string | null, contentType: string | null, };
export type PastLeaves = { folder: string | null, branch: string | null, 
/**
 * The tool's own file of the conversation, when that is known.
 */
record: string | null, 
/**
 * The work folder can still be cleaned up in the app.
 */
cleanup: boolean, };
export type PastReason = "open" | "running" | "command" | "neverUsed" | "folderGone" | "recordGone" | "tool" | "unreadable";
export type PastTask = { carryOn: CarryOn, 
/**
 * The task whose conversation this one carries on.
 */
before: TaskRef | null, 
/**
 * Those that carry this one on, the newest first. At most 20.
 */
after: Array<TaskRef>, leaves: PastLeaves, };
export type PauseReason = "user" | "interrupted" | "failed" | "restarted" | "ended" | "replaced" | "returned" | "unknown" | "trust" | "setting" | "seats" | "folder";
export type PendingScheduleNotices = { items: Array<Notification>, };
export type PendingScheduleNoticesQuery = Record<symbol, never>;
export type PendingState = "waiting" | "asked" | "refused" | "confirm";
export type PermissionAction = "command" | "files" | "access" | "tool";
export type PermissionChoice = { value: string, label: string, note: string, };
export type PermissionLock = "command" | "folder";
export type PermissionSteps = { value: string, parent: Rights, child: Rights, };
export type PersonalScheduleId = { id: string, };
export type PinFact = { kind: PinFactKind, label: string, source: PinTarget | null, token: string, };
export type PinFactKind = "question" | "result" | "failure" | "check" | "file" | "progress" | "note";
export type PinKind = "project" | "task" | "run" | "note";
export type PinRow = { target: PinTarget, version: string, label: string, seenMs: number, missing: boolean, incomplete: boolean, filesPending: boolean, changes: Array<PinFact>, 
/**
 * Only a detailed, fresh observation can advance the baseline.
 */
expect: string | null, };
export type PinTarget = { kind: PinKind, id: string, };
export type PingParams = Record<symbol, never>;
export type PinsPage = { rev: string, atMs: number, items: Array<PinRow>, };
export type PlanProgress = "pending" | "inProgress" | "completed" | "failed" | "skipped";
export type PlanSource = "user" | "tool";
export type PlanStep = { text: string, status: PlanProgress, };
export type PlanView = { plan: TaskPlan, latest: number, };
export type Pong = { daemonId: string, version: string, uptimeMs: number, };
export type PortBinding = { port: number, inode: string, };
export type PortInfo = { port: number, proto: string, addr: string, pid: number | null, process: string | null, startTimeMs: number | null, runId: string | null, containerId: string | null, projectId: string | null, 
/**
 * The definition ID of a run, or the name of a container.
 */
label?: string, 
/**
 * Host rows only: the container that published this address, port and protocol.
 */
publishedBy?: string, };
export type PortList = { items: Array<PortInfo>, projectsUnavailable: boolean, containers: ContainerPorts, };
export type PortListQuery = { containers: ContainerFreshness, };
export type PortResolution = { port: number, state: PortState, pid: number | null, };
export type PortState = "listening" | "released" | "reused" | "unknown";
export type PrAgent = { id: string, title: string | null, body: string | null, expect: ReviewExpect & { baseOid: string }, 
/**
 * The user confirmed ending what still runs (`agents.work_running`).
 */
stopRunning?: boolean, 
/**
 * `state` of the `agents.work_running` the user confirmed.
 */
confirmed?: string, };
export type Pressure = { some: PressureLine | null, full: PressureLine | null, };
export type PressureLine = { avg10: number, avg60: number, avg300: number, totalUs: number, };
export type PreviewFile = { key: DocKey, text?: string, };
export type PreviewInsert = { place: InsertPlace, text: string, sources: Array<InsertSource>, };
export type PreviewRow = { path: string, database: ShownDatabase | null, };
export type PreviousIdleAttention = "absent" | { "notice": { message: string, atMs: number, kind?: string, seq?: number, } };
export type PrivacyRules = { 
/**
 * Exact process names (case-insensitive). A match drops the session.
 */
excludedProcesses: Array<string>, 
/**
 * A match keeps the session but stores an empty title.
 */
excludedTitlePatterns: Array<string>, 
/**
 * Every match is replaced with `[redacted]`.
 */
redactTitlePatterns: Array<string>, 
/**
 * Never store any title.
 */
maskAllTitles: boolean, };
export type Problem = { file: string, line: number, col: number | null, severity: ProblemSeverity, message: string, source: string, };
export type ProblemKind = "open_fence" | "two_blocks" | "bad_json" | "repeated" | "unknown_version" | "unknown_type" | "wrong_shape" | "bad_name" | "unknown_name" | "limit" | "same_id";
export type ProblemSeverity = "error" | "warning" | "info";
export type ProblemsChange = { rev: string, projectId: string, };
export type ProblemsCursor = { rev: string, offset: number, };
export type ProblemsQuery = { projectId: string, limit?: number, cursor?: ProblemsCursor, };
export type ProblemsResult = { rev: string, items: Array<Problem>, nextCursor: ProblemsCursor | null, truncated: boolean, };
export type ProcessExpectation = { listener?: ExpectedListener, startTimeMs: number, };
export type ProcessInfo = { pid: number, name: string, uid: number, cwd: string | null, startTimeMs: number, cpuPercent: number, rssBytes: number, unit: string | null, runId: string | null, projectId: string | null, 
/**
 * The definition ID of the run.
 */
label?: string, };
export type ProcessResolution = "alive" | "exited" | "replaced" | "unknown";
export type ProcessesQuery = { projectId: string | null, };
export type Project = { id: string, name: string, path: string, favorite: boolean, addedMs: number, gitWarnings?: Array<GitConfigWarning>, };
export type ProjectAgentCounts = { open: number, attention: number, };
export type ProjectConfig = { agent: AgentConfig, launch: LaunchConfig, };
export type ProjectConfigIssue = { message: string, };
export type ProjectConfigResult = { config: ProjectConfig, error?: ProjectConfigIssue, };
export type ProjectList = { rev: string, items: Array<Project>, };
export type ProjectMs = { projectId: string, ms: number, };
export type ProjectPrompt = { name: string, body: string, };
export type ProjectPrompts = { id: string, };
export type ProjectQuery = { projectId: string, };
export type ProjectSummary = { id: string, branch?: string, dirty: boolean | null, ahead: number | null, behind: number | null, terminals: number, agents: ProjectAgentCounts, error?: ProjectSummaryIssue, };
export type ProjectSummaryIssue = { message: string, };
export type ProjectSummaryList = { items: Array<ProjectSummary>, };
export type ProjectsChanged = { rev: string, };
export type ProjectsError = { "code": "projects.path_invalid", "detail": { path: string, } } | { "code": "projects.not_directory", "detail": { path: string, } } | { "code": "projects.already_exists", "detail": { path: string, } } | { "code": "projects.not_found", "detail": { id: string, } } | { "code": "projects.invalid_activity_aliases" } | { "code": "projects.activity_aliases_changed" } | { "code": "projects.in_use", "detail": { id: string, } } | { "code": "projects.configuration_invalid", "detail": { message: string, } } | { "code": "projects.launch_profile_not_found", "detail": { id: string, } } | { "code": "projects.launch_tool_missing", "detail": { command: string, } } | { "code": "projects.launch_failed", "detail": { terminals: number, agents: number, services: number, run_ids: Array<string>, message: string, } } | { "code": "projects.clone_invalid_url" } | { "code": "projects.clone_target_exists", "detail": { path: string, } } | { "code": "projects.clone_failed", "detail": { path: string, message: string, } } | { "code": "projects.unsafe_prompt_path", "detail": { path: string, } } | { "code": "projects.prompt_limit_exceeded", "detail": { max_files: number, max_bytes: number, } } | { "code": "projects.prompt_invalid_encoding", "detail": { name: string, } } | { "code": "projects.trust_required", "detail": { id: string, } } | { "code": "projects.trust_preview_stale", "detail": { id: string, } } | { "code": "projects.trust_context_invalid" };
export type PromptList = { items: Array<ProjectPrompt>, };
export type PublicKeyStatus = { locked: boolean, keyMismatch: boolean, };
export type QueueChange = { "type": "edit", instruction: string, version: number, content: ChatContent, } | { "type": "remove", instruction: string, version: number, } | { "type": "pause" } | { "type": "resume" } | { "type": "settle", instruction: string, delivered: boolean, };
export type QueuedInstruction = { id: string, content: ChatContent, state: InstructionState, reason: string | null, version: number, atMs: number, };
export type QuoteLine = { source: LogSource, 
/**
 * The time as the screen shows it.
 */
at: string, stream: LogStream, text: string, };
export type QuoteLogs = { 
/**
 * As on the screen: at most 200 lines and 256 KiB of text.
 */
lines: Array<QuoteLine>, 
/**
 * One for each source of the lines, at most 8.
 */
titles: Array<QuoteTitle>, 
/**
 * How many lines the app left out in front for those limits.
 */
skipped: number, };
export type QuoteTitle = { source: LogSource, title: string, };
export type RangeActivity = { rev: string, days: Array<DayTotal>, apps: Array<AppMs>, projects: Array<ProjectMs>, };
export type RangeQuery = { 
/**
 * Inclusive local dates, at most 31 days.
 */
from: string, to: string, };
export type RawEncoding = "base64";
export type ReadDocument = { key: DocKey, 
/**
 * Defaults to `note`.
 */
policy?: DocPolicy, };
export type ReadOnly = { reason: ReadOnlyReason, };
export type ReadOnlyReason = "binary" | "encoding" | "too_large" | "leased_elsewhere";
export type RealtimeEvent = { "type": "open", protocol: string | null, } | { "type": "message", direction: Direction, kind: MessageKind, data: string | null, dataBase64: string | null, atMs: number, } | { "type": "sseEvent", id: string | null, event: string | null, data: string, retryMs: number | null, atMs: number, } | { "type": "reconnecting", attempt: number, lastEventId: string | null, } | { "type": "dropped", count: number, } | { "type": "closed", code: number | null, reason: string | null, } | { "type": "failed", error: WireError, };
export type RebaseAgent = { id: string, 
/**
 * The user confirmed ending what still runs (`agents.work_running`).
 */
stopRunning?: boolean, 
/**
 * `state` of the `agents.work_running` the user confirmed.
 */
confirmed?: string, };
export type RebaseResult = "done" | "conflict";
export type Recheck = "profile" | "folder" | "settings" | "project" | "permission";
export type RecheckRun = { runId: string, snapshot: string | null, expect: string, };
export type RecoverConversation = { id: string, updatedMs: number, action: ConversationAction, plan?: string, };
export type Recovery = { recovery: string, };
export type Redirect = { status: number, location: string, };
export type RefreshEnvResult = { restarting: boolean, };
export type RefusedStart = { name: string, child?: number, why: RefusedWhy, atMs: number, };
export type RefusedWhy = { "kind": "confirm", recheck: Recheck, } | { "kind": "permission", } | { "kind": "shared", task: TaskRef, };
export type RelayMessage = { json: string, leaseId?: string, };
export type RemoteExpect = { branch: string | null, headOid: string | null, upstream: Upstream | null, upstreamOid: string | null, };
export type RemotePage = { tasks: Array<RemoteTask>, next: string | null, };
export type RemoteTask = { id: string, contextId: string | null, state: ExternalState, label: string, };
export type RemoveProject = { id: string, };
export type RenameDocument = { leaseId: string | null, key: DocKey, to: DocKey, };
export type RenameIncomplete = { opId: string, 
/**
 * Notes left as they were.
 */
count: number, reason: IncompleteReason, };
export type RenameNote = { path: string, newPath: string, 
/**
 * Rewrite links in other notes (and the note's own relative links) that would break.
 */
rewriteLinks: boolean, };
export type RenameOp = { opId: string, };
export type RenameSession = { id: string, title: string, };
export type RenameStarted = { opId: string, };
export type RenameState = "running" | "done" | "incomplete";
export type RenameStatus = { state: RenameState, failed: Array<FailedRewrite>, truncated: boolean, 
/**
 * Why an `incomplete` rename stopped; `null` while running or when done.
 */
reason: IncompleteReason | null, };
export type Renamed = { key: DocKey, };
export type RenderNote = { 
/**
 * Note whose folder anchors relative images; read from disk when `text` is `null`.
 */
path: string | null, text: string | null, checkImages?: boolean, };
export type RenderedNote = { html: string, mermaid: Array<string>, imageToken?: string, };
export type RenewLeases = { leaseIds: Array<string>, };
export type Renewed = { lost: Array<string>, };
export type ReopenChat = { id: string, generation: number, 
/**
 * The user confirmed ending what still runs (`agents.work_running`).
 */
stopRunning?: boolean, 
/**
 * `state` of the `agents.work_running` the user confirmed.
 */
confirmed?: string, 
/**
 * The answer to `agents.folder_trust`, when this request may open the tool.
 */
trust?: TrustAnswer, 
/**
 * Ask about the folder's settings again, past the stored answer.
 */
askAgain?: boolean, };
export type ReplayTurn = { id: string, generation: number, turn: string, position: number, };
export type ReportedPermission = { 
/**
 * Set only when it is the same as one of our choices.
 */
value?: string, 
/**
 * In the tool's words.
 */
detail: string, };
export type ReportedSettings = { model?: string, effort?: string, permission?: ReportedPermission, };
export type RequestOrigin = { root: CollectionRoot, path: string, };
export type RequestSnapshot = { method: string, url: string, query: Array<Pair>, headers: Array<HeaderRow>, cookies: Array<HeaderRow>, body: Body, auth: Auth, tls: TlsOptions, timeoutMs: number, followRedirects: boolean, };
export type RequestState = { "type": "open" } | { "type": "answering", answer: ChatAnswer, } | { "type": "answered", answer: ChatAnswer, } | { "type": "gone" };
export type ResizeStream = { streamId: number, cols: number, rows: number, };
export type ResolveFileLocation = { source: LogSource, path: string, line: number, column: number | null, };
export type ResolveLink = { 
/**
 * `[[target]]` text (`#heading`, `|alias` allowed) or a Markdown link destination.
 */
target: string, kind: LinkKind, 
/**
 * The note that contains the link; nearer candidates win ties. `null` = vault root.
 */
from: string | null, };
export type ResolvedLink = { paths: Array<string>, ambiguous: boolean, };
export type ResourceAttribution = "scope" | "unit" | "session" | "none";
export type ResourceProcess = { pid: number, parentPid: number | null, 
/**
 * A fixed tool label from the allowlist. No command, user-defined title, path or arguments.
 */
name: string | null, startTimeMs: number, cpuPercent: number | null, memoryBytes: number, };
export type ResourceSample = { atMs: number, status: ResourceStatus, cpuPercent: number | null, memoryBytes: number | null, processCount: number | null, portCount: number | null, };
export type ResourceStatus = "observed" | "partial" | "inactive" | "unavailable";
export type RespondRequest = { id: string, generation: number, request: string, 
/**
 * `TimelineItem.shown` of the card that was answered.
 */
shown: string, answer: ChatAnswer, };
export type ResponseNoteAppended = { path: string, rev: DiskRev, operationId: string, };
export type ResponseNoteSelection = { selection: string, path: string, target: ResponseNoteTarget, };
export type ResponseNoteTarget = { "kind": "daily" } | { "kind": "existing", path: string, };
export type ResponseRule = { id: string, priority: number, method: string | null, path: string, status: number, headers: Array<[string, string]>, body: string, delayMs: number, sequence?: Array<ResponseSequenceStep>, };
export type ResponseSequenceStep = { status: number, headers: Array<[string, string]>, body: string, delayMs: number, };
export type RestartPolicy = "no" | "onFailure" | "always";
export type Restarted = { projectId: string, language: Language, failed: boolean, generation: number, };
export type RestoreNote = { trashPath: string, path: string, };
export type ResumeAgent = { id: string, plan?: string, };
export type ResumeText = { position: number, part: number, bytes: number, continuation: string, };
export type ReviewExpect = { headOid: string, baseOid?: string, unmergedCommits?: number, discardFingerprint?: string, };
export type ReviewFile = { root: CollectionRoot, path: string, digest: string, };
export type RevokeAutomation = { id: string, expect: number, };
export type RewriteFailure = "conflict" | "open" | "missing" | "unsupported" | "too_large";
export type RewriteReply = { opId: string, key: DocKey, 
/**
 * True after the window applied the edits and saved the note.
 */
applied: boolean, declinedLeaseId?: string, };
export type RewriteRequest = { opId: string, key: DocKey, leaseId: string, journalSeq: number, edits: Array<TextEdit>, };
export type Rights = "reads" | "edits" | "all";
export type Row = { 
/**
 * Documents' hash of the original file bytes, only for rows without an ID.
 */
rev: string | null, path: string, id: string | null, title: string, cells: { [key in string]: Cell }, problem: RowProblem | null, };
export type RowAt = { "by": "path", path: string, } | { "by": "id", database: string, id: string, };
export type RowChange = { "kind": "set", key: string, 
/**
 * `Cell.value` as it was shown.
 */
was: CellValue | null, value: CellValue | null, } | { "kind": "new_id" };
export type RowGroup = { option: string | null, count: number, rows: Array<Row>, nextCursor: string | null, };
export type RowMade = { path: string, id: string, };
export type RowOfNote = { rev: string, 
/**
 * `null` for a note that is not a row.
 */
row: Row | null, database: string | null, 
/**
 * `null` when no definition has the row's database ID.
 */
page: DatabasePage | null, definition: DatabaseDefinition | null, problem: DefinitionProblem | null, };
export type RowParams = { at: RowAt, };
export type RowPreview = { path: string, title: string, rev: string, values: Array<SeenValue>, };
export type RowProblem = { "kind": "twice", key: string, first: number, second: number, } | { "kind": "uncertain", line: number, } | { "kind": "bad_row_id" } | { "kind": "same_id", paths: Array<string>, };
export type RowUpdated = { path: string, row: string, 
/**
 * The property as `Cell.value` now. `null` for a new row ID.
 */
value: CellValue | null, 
/**
 * The first filter of `view` that the row does not pass now.
 */
left: Filter | null, };
export type RuleField = "excludedProcesses" | "excludedTitlePatterns" | "redactTitlePatterns";
export type RuleProblem = "empty" | "too_long" | "too_many" | "syntax";
export type RulesRev = { rev: string, };
export type RulesView = { rev: string, rules: PrivacyRules, idleThresholdMs: number, 
/**
 * `false`: the stored `[activity]` did not parse, so `rules` are not the user's and
 * mask every title. A save is refused until that file is fixed by hand.
 */
readable: boolean, 
/**
 * `true`: `config.local.toml` defines `[activity]`, which overrides `config.toml` on
 * restart even though saving in the UI writes to `config.toml`.
 */
localOverride: boolean, };
export type Run = { id: string, projectId: string | null, defId: string, kind: RunKind, state: RunState, exit: ExitRecord | null, startedMs: number, endedMs: number | null, restarts: number, unit: string, ready: boolean, pid: number | null, port: number | null, attemptId: string | null, graphFingerprint?: string, agentId?: string, windows?: WindowsRun, };
export type RunDef = { "kind": "task" } & TaskDef | { "kind": "service" } & ServiceDef | { "kind": "schedule" } & ScheduleDef;
export type RunDependency = { definition: string, runId: string, attemptId: string | null, reused: boolean, changedDefinition: boolean | null, };
export type RunDetail = { rev: string, run: Run, 
/**
 * The absolute folder a Linux run started in; absent for Windows runs and old records.
 */
cwd?: string, };
export type RunFolder = { "kind": "project", path: string, } | { "kind": "agent", id: string, } | { "kind": "outside" };
export type RunId = { runId: string, };
export type RunKind = "task" | "service" | "scheduled" | "agentTest";
export type RunLineage = { startedMs: number, blocked: Array<BlockedStart>, runId: string, origin: RunOrigin, previous: string | null, dependencies: Array<RunDependency>, blockedBy: string | null, };
export type RunOrigin = "direct" | "schedule" | "launch" | "agent" | "workflow" | "recheck" | "unknown";
export type RunOwner = { "kind": "personal" } | { "kind": "project", id: string, };
export type RunState = "starting" | "running" | "restarting" | "exited" | "failed" | "stopped";
export type RunStorage = { rows: number, recordBytes: number, logFiles: number, logBytes: number, partial: boolean, };
export type RunSummary = { rev: string, active: number, activeServices: number, storage?: RunStorage, };
export type RunSummaryQuery = { storage?: boolean, };
export type RunTarget = "linux" | "windows";
export type RunningSeat = { id: string, title: string, closed: boolean, generation?: number, stop?: InterruptWhat, };
export type RunsCursor = { "at": "newest" } | { "at": "after", startedMs: number, id: string, filter: string, };
export type RunsQuery = { owner?: RunOwner, projectId: string | null, agentId?: string, limit: number, 
/**
 * Runs of one definition; its ID is unique only within one owner.
 */
defId?: string, 
/**
 * Without one the call answers a single unpaged list.
 */
cursor?: RunsCursor, };
export type RunsResult = { rev: string, items: Array<Run>, 
/**
 * Present only when a cursor was sent and older rows remain.
 */
nextCursor?: RunsCursor, };
export type RuntimeChange = { rev: string, projectId: string | null, };
export type RuntimeError = { "code": "runtime.definition_exists", "detail": { id: string, } } | { "code": "runtime.outcome_unknown" } | { "code": "runtime.state_changed" } | { "code": "runtime.definition_changed" } | { "code": "runtime.def_invalid", "detail": { id: string, reason: string, } } | { "code": "runtime.project_not_found", "detail": { id: string, } } | { "code": "projects.trust_required", "detail": { id: string, } } | { "code": "projects.trust_preview_stale", "detail": { id: string, } } | { "code": "runtime.project_config_invalid", "detail": { message: string, } } | { "code": "runtime.run_not_found", "detail": { id: string, } } | { "code": "runtime.run_unreadable", "detail": { id: string, } } | { "code": "runtime.not_ready", "detail": { id: string, run_id: string, attempt_id: string | null, } } | { "code": "runtime.dependency_failed", "detail": { id: string, run_id: string, attempt_id: string | null, } } | { "code": "runtime.detect_parse", "detail": { file: string, message: string, } } | { "code": "runtime.detect_limit", "detail": { subject: string, limit: number, } } | { "code": "runtime.detect_io", "detail": { file: string, message: string, } } | { "code": "runtime.invalid_cursor" } | { "code": "runtime.owner_required" } | { "code": "runtime.owner_conflict" } | { "code": "runtime.windows_copy_busy" } | { "code": "runtime.windows_copy_unavailable" } | { "code": "secrets_locked" } | { "code": "secrets.key_mismatch" } | { "code": "runtime.secret_missing", "detail": { names: Array<string>, } } | { "code": "windows.config_invalid", "detail": { message: string, } } | { "code": "windows.observer_unavailable" } | { "code": "runtime.folder_invalid", "detail": { path: string, } } | { "code": "runtime.folder_private", "detail": { path: string, } } | { "code": "runtime.folder_changed", "detail": { id: string, path: string, } } | { "code": "runtime.definition_limit", "detail": { limit: number, } } | { "code": "runtime.schedule_changed", "detail": { id: string, } } | { "code": "runtime.schedule_too_large" };
export type SaveConnection = { id: string, expect: number, config: ConnectionConfig, };
export type SaveDocument = { leaseId: string, seq: number, baseRev: DiskRev | null, expect: Expect, text: string, };
export type SavePreset = { 
/**
 * With `version`, only to change a stored one.
 */
id?: string, version?: number, name: string, profile: string, mode: AgentMode, settings: ChosenSettings, };
export type SaveSearch = { name: string, query: SearchQuery, };
export type SaveTo = "project" | "thisPc";
export type Saved = { rev: DiskRev, };
export type SavedId = { id: string, };
export type SavedRef = { id: string, rev: string, };
export type SavedSearch = { id: string, name: string, query: SearchQuery, };
export type SavedSearches = { rev: string, items: Array<SavedSearch>, };
export type ScanProjects = Record<symbol, never>;
export type ScanResult = { candidates: Array<Candidate>, };
export type ScheduleDef = { id: string, task: string, cron: string, tz: string | null, missed: MissedPolicy, };
export type ScheduleLast = { at: string, result: ScheduleOutcome, };
export type ScheduleOutcome = "claimed" | "running" | "succeeded" | "failed" | "stopped" | "skippedMissed" | "skippedTrust" | "unknown";
export type SchedulePreviewed = { 
/**
 * The same paths now name different directories.
 */
folderChanged?: boolean, digest: string, state: ScheduleUse, schedule: ScheduleDef, 
/**
 * In start order; the last one is the scheduled task.
 */
steps: Array<RunDef>, 
/**
 * The next three times.
 */
nextMs: Array<number>, };
export type ScheduleStatus = { id: string, cron: string, next: string | null, last: ScheduleLast | null, 
/**
 * Only a personal schedule has one; without `on` it has no next time.
 */
consent?: ScheduleUse, };
export type ScheduleUse = "unavailable" | "off" | "on" | "changed";
export type SchedulesQuery = { owner?: RunOwner, projectId?: string, };
export type SchedulesResult = { items: Array<ScheduleStatus>, };
export type Scope = "notes" | "files" | "code";
export type SearchChanged = { rev: string, };
export type SearchChunk = { scope: Scope, 
/**
 * Search index revision when the query started.
 */
rev: string, items: Array<SearchHit>, 
/**
 * The last chunk of the stream.
 */
done: boolean, 
/**
 * This scope stopped at `limit` (or a size cap).
 */
truncated: boolean, warnings?: Array<SearchWarning>, };
export type SearchCursor = { sources: Array<SourceCursor>, };
export type SearchError = { "code": "search.invalid_regex", "detail": { position: number, } } | { "code": "search.invalid_input" } | { "code": "search.project_not_found" } | { "code": "search.not_found" } | { "code": "search.stream_unsupported" } | { "code": "search.disabled" } | { "code": "search.notes_disabled" };
export type SearchHit = { root: string, path: string, 
/**
 * Note title (notes scope).
 */
title: string | null, 
/**
 * 1-based line (code scope).
 */
line: number | null, 
/**
 * 줄에서 처음 맞은 글자의 자리, 0부터(코드).
 */
columnUtf16?: number, 
/**
 * A single-line excerpt (notes, code) or the path (files).
 */
snippet: string, 
/**
 * `[from, to)` UTF-16 offsets into `snippet`.
 */
rangesUtf16: Array<[number, number]>, 
/**
 * `title` 안의 강조. 제목이 맞지 않았으면 비어 있다.
 */
titleRangesUtf16?: Array<[number, number]>, 
/**
 * 본문에서 처음 맞은 자리. 제목만 맞았으면 없다.
 */
found?: NoteFound, };
export type SearchLogs = { sources: Array<LogSource>, query: string, regex: boolean, before?: SearchCursor, limit: number, };
export type SearchQuery = { text: string, 
/**
 * Results always arrive notes → files → code, whatever the order here.
 */
scopes: Array<Scope>, 
/**
 * `null`: every registered project (code and file names).
 */
projectIds: Array<string> | null, regex: boolean, caseSensitive: boolean, 
/**
 * Per scope, `1..=500`.
 */
limit: number, };
export type SearchResult = { items: Array<LogLine>, nextCursor: SearchCursor | null, };
export type SearchWarning = "indexUnavailable" | "listingUnavailable" | "notesDisabled" | "projectsUnavailable" | "scanIncomplete";
export type SecretInfo = { name: string, hasValue: boolean, };
export type SecretsError = { "code": "secrets_locked" } | { "code": "secrets.key_mismatch" } | { "code": "secrets.invalid_input" } | { "code": "secrets.missing", "detail": { names: Array<string>, } } | { "code": "secrets.unavailable" } | { "code": "secrets.config_invalid", "detail": { file: string, } };
export type SectionEffect = "disabled" | "ignored";
export type SeenPair = { recheck: Recheck | null, label: string, note: string, others: Array<TaskRef>, id: string, name: string, profile: string, settings: ChosenSettings, place: PairPlace, shared: boolean, step: Rights, cap: Rights, };
export type SeenValue = { key: string, 
/**
 * `null` when it is not read.
 */
value: CellValue | null, 
/**
 * As it is written, its first 200 characters.
 */
raw: string, };
export type SelectResponseNote = { target: ResponseNoteTarget, };
export type SemanticChange = { kind: number, name: string, beforeName: string | null, container: string, beforeContainer: string | null, change: SemanticChangeKind, oldLine: number | null, line: number | null, definitions: Array<SemanticLocation>, references: Array<SemanticLocation>, };
export type SemanticChangeKind = "added" | "removed" | "changed" | "moved" | "renamed";
export type SemanticLocation = { path: string, 
/**
 * One-based line within this precise working copy.
 */
line: number, 
/**
 * SHA-256 of the UTF-8 text delivered by folders.read, computed by the daemon.
 */
digest: string, };
export type SemanticQuery = { id: string, path: string, expect: string, };
export type SemanticReason = "missingServer" | "unsupported" | "untrusted" | "unavailable" | "changed" | "outsideProject" | "limited" | "timedOut" | "invalidResponse" | "busy";
export type SemanticReport = { id: string, path: string, projectId: string | null, workPath: string | null, workDigest: string | null, base: string | null, basePath: string | null, reason: SemanticReason | null, symbols: Array<SemanticChange>, definition: boolean, references: boolean, limited: boolean, };
export type SendEvent = { "type": "started", historyId: string, sentAtMs: number, } | { "type": "authorize", url: string, } | { "type": "head", status: number, reason: string, httpVersion: string, headers: Array<Pair>, elapsedMs: number, redirects: Array<Redirect>, } | { "type": "body", dataBase64: string, } | { "type": "end", sizeBytes: number, elapsedMs: number, binary: boolean, historyTruncated: boolean, } | { "type": "failed", error: WireError, };
export type SendRequest = { sourceRoot?: CollectionRoot, snapshot: RequestSnapshot, env: EnvSnapshot, runId: string | null, origin: RequestOrigin | null, cookieJar: string | null, };
export type SendToAgent = { id: string, text: string, };
export type ServerInfo = { language: Language, command: string, args: Array<string>, install: string | null, state: ServerState, generation: number, pid: number | null, memoryBytes: number | null, clients: number, };
export type ServerState = "missing" | "starting" | "ready" | "failed" | "idle_stopped";
export type ServersQuery = { projectId: string, };
export type ServersResult = { items: Array<ServerInfo>, inotify: InotifyInfo, };
export type ServiceDef = { id: string, command: string, cwd: string | null, env: { [key in string]: string }, target: RunTarget, dependsOn: Array<string>, worktree: string | null, secrets: Array<string>, restart: RestartPolicy, restartSec: number, startLimit: StartLimit, portsHint: Array<number>, readyTimeoutSec: number, };
export type SessionDirectory = { id: string, };
export type SessionKind = "shell" | "agent";
export type SessionLink = { projectId: string | null, };
export type SessionList = { rev: string, items: Array<TerminalSession>, nextAfterId?: string, };
export type SessionOrigin = "direct" | "launch";
export type SetActivityAliases = { id: string, expected: Array<string>, aliases: Array<string>, };
export type SetAgentTitle = { id: string, title: string, expect: TitleExpect, };
export type SetDelegation = { id: string, generation: number, version: number, enabled: boolean, pairs: Array<PairChoice>, stopRunning?: boolean, confirmed?: string, trust?: TrustAnswer, };
export type SetFavorite = { id: string, favorite: boolean, };
export type SetKeep = { 
/**
 * 30, 90 or 180. `None`: until the user deletes them.
 */
days: number | null, expect: number | null, count?: number, };
export type SetRules = { rules: PrivacyRules, 
/**
 * `60_000..=86_400_000`.
 */
idleThresholdMs: number, };
export type SetSecret = { name: string, value: string, };
export type SetSessionProject = { id: string, 
/**
 * `null` removes the link.
 */
projectId: string | null, 
/**
 * The link the caller was looking at.
 */
expect: SessionLink, 
/**
 * The user confirmed a shell whose origin is unknown.
 */
confirmed: boolean, };
export type SettingChange = { "type": "set", key: SettingKey, 
/**
 * `None` leaves it to the tool's own settings.
 */
value: string | null, } | { "type": "cancel", key: SettingKey, };
export type SettingKey = "model" | "effort" | "permission";
export type ShownDatabase = { path: string, id: string, fieldsRev: string, };
export type SignIn = "file" | "noFile" | "signedIn" | "signedOut" | "notChecked";
export type SnoozeTask = { id: string, mark: string, 
/**
 * None brings a previously deferred task back now.
 */
untilMs: number | null, };
export type Sort = { key: string, dir: Dir, };
export type SourceBranch = { name: string, oid: string, current: boolean, remote: boolean, upstream: string | null, };
export type SourceCursor = { source: LogSource, identity: string, stream: LogStream, offset: number, };
export type SourceEditor = "code" | "cursor" | "zed";
export type SourceEditorOpened = { opened: boolean, path: string, };
export type SourceExpect = { state: RemoteExpect, indexHash: string, worktreeHash: string, };
export type SourceFile = { path: string, oldPath: string | null, indexStatus: string, worktreeStatus: string, conflicted: boolean, };
export type SourceGitError = { "code": "git.conflict_stale", "detail": { target: SourceTarget, path: string, } } | { "code": "git.conflict_partial", "detail": { target: SourceTarget, path: string, } } | { "code": "git.invalid_target" } | { "code": "git.source_invalid_input" } | { "code": "git.source_failed" } | { "code": "git.source_limit_exceeded" } | { "code": "git.source_timed_out" } | { "code": "git.state_changed", "detail": { current: RemoteExpect, } } | { "code": "git.source_busy" } | { "code": "git.unsafe_source" };
export type SourceOverview = { branch: string | null, ahead: number, behind: number, changed: number, conflicted: boolean, };
export type SourcePreview = { "kind": "markdown", rendered: RenderedNote, } | { "kind": "svg", text: string, };
export type SourceStatus = { expect: SourceExpect, summary: StatusSummary, files: Array<SourceFile>, warnings: Array<GitConfigWarning>, };
export type SourceTarget = { projectId: string, worktreeId?: string, };
export type SourceWorktree = { path: string, headOid: string | null, branch: string | null, locked: boolean, prunable: boolean, main: boolean, };
export type SseOpen = { 
/**
 * `http://`·`https://` 절대 URL.
 */
url: string, headers: Array<HeaderRow>, tls: TlsOptions, env: EnvSnapshot, 
/**
 * 첫 연결부터 보낼 `Last-Event-ID`(재연결은 마지막으로 받은 id를 쓴다).
 */
lastEventId: string | null, origin: RequestOrigin | null, };
export type StartAgentTask = { 
/**
 * A handover requires a fresh conversation at the exact destination shown.
 */
handover?: boolean, 
/**
 * CLI handover to a profile in AgentProfiles.terminalFolderWarning only.
 */
confirmFolderSettings?: boolean, 
/**
 * Chosen by the app: 1 to 128 bytes of letters, digits, `-` and `_`.
 */
requestId: string, target: StartTarget, 
/**
 * Left out or blank, the daemon names the task from the instruction.
 */
title: string | null, profile: string, prompt: string, 
/**
 * How the tool is run.
 */
mode?: AgentMode, 
/**
 * What the user chose for a conversation; only for `mode` chat.
 */
settings?: ChosenSettings, delegation?: Array<PairChoice>, 
/**
 * The answer to `agents.folder_trust`, when this request may open the tool.
 */
trust?: TrustAnswer, };
export type StartLimit = { burst: number, intervalSec: number, };
export type StartRun = { owner?: RunOwner, projectId?: string, id: string, worktree: string | null, };
export type StartTarget = { "kind": "project", projectId: string, } | { "kind": "worktree", projectId: string, baseBranch: string | null, branch: string | null, } | { "kind": "managed", projectId: string | null, } | { "kind": "directory", path: string, projectId: string | null, } | { "kind": "past", task: string, 
/**
 * The user has said that no other program has the conversation open.
 */
alone?: boolean, };
export type StartWorkflow = { id: string, 
/**
 * Also the run id. Generated by the caller once per reviewed request.
 */
requestId: string, expect: string, };
export type StartedTask = { id: string, same: boolean, };
export type StartupProblem = { "kind": "configFile", file: string, message: string, } | { "kind": "configSection", file: string, section: string, message: string, effect: SectionEffect, } | { "kind": "agentsReconcile", message: string, } | { "kind": "activityRules", file: string, message: string, local: boolean, };
export type StashEntry = { oid: string, reference: string, subject: string, };
export type Status = "ok" | "warn" | "fail";
export type StatusSummary = { branch: string | null, ahead: number, behind: number, staged: number, unstaged: number, untracked: number, conflicted: Array<string>, clean: boolean, };
export type StepState = "pending" | "awaiting" | "dispatching" | "running" | "success" | "failure" | "unknown" | "skipped" | "unconfirmed";
export type StorageProblem = "disk_full" | "database";
export type StorageState = "ok" | "storage_failed";
export type StreamOpened = { streamId: number, };
export type SubmitHow = { "type": "send" } | { "type": "queue" } | { "type": "steer", turn: string, };
export type SubmitInstruction = { id: string, 
/**
 * Chosen by the app: one number stands for one instruction for ever.
 */
requestId: string, generation: number, content: ChatContent, how: SubmitHow, 
/**
 * The answer to `agents.folder_trust`, when this request may open the tool.
 */
trust?: TrustAnswer, 
/**
 * The user confirmed ending what still runs (`agents.work_running`).
 */
stopRunning?: boolean, 
/**
 * `state` of the `agents.work_running` the user confirmed.
 */
confirmed?: string, };
export type SubmoduleState = "none" | "present" | "unknown";
export type Suggestion = { id: string, command: string, kind: DefinitionKind, from: SuggestionSource, };
export type SuggestionSource = "package.json" | "Makefile" | "justfile" | "Cargo.toml" | "compose.yaml" | "docker-compose.yml";
export type SummaryInserted = { path: string, rev: DiskRev, };
export type SummaryProjects = Record<symbol, never>;
export type Support = "yes" | "no" | "unknown";
export type SupportBundle = { path: string, sizeBytes: number, logsOmitted?: string, };
export type SupportItem = "approval" | "question" | "interrupt" | "steer" | "resume" | "history" | "commands" | "context" | "compact" | "work" | "delegation";
export type SystemError = { "code": "system.unavailable" } | { "code": "system.env_refresh_failed" } | { "code": "daemon_restarting" };
export type SystemInfo = { memoryTotalBytes: number, memoryAvailableBytes: number, swapTotalBytes: number, swapUsedBytes: number, cpuPressure: Pressure | null, memoryPressure: Pressure | null, ioPressure: Pressure | null, homeFilesystem: FilesystemInfo | null, };
export type TagCount = { tag: string, count: number, };
export type TaggedNote = { path: string, title: string, };
export type TaggedNotes = { rev: string, items: Array<TaggedNote>, nextCursor: string | null, };
export type Tags = { rev: string, items: Array<TagCount>, truncated: boolean, };
export type Tail = "tail";
export type TakeDocument = { key: DocKey, windowId: string, 
/**
 * Defaults to `note`.
 */
policy?: DocPolicy, };
export type TakeNews = { id: string, news: Array<number>, };
export type TaskComparison = { id: string, archived: boolean, 
/**
 * Opaque equivalence keys. Neither contains an absolute path.
 */
repository: string | null, worktree: string | null, 
/**
 * The effective common ancestor, not the tip of the base branch.
 */
baseOid: string | null, headOid: string | null, expect: string | null, dirty: boolean | null, files: Array<ComparedFile>, reason: CompareReason | null, };
export type TaskCriteria = { id: string, version: number, items: Array<CompletionCriterion>, };
export type TaskDef = { id: string, command: string, cwd: string | null, env: { [key in string]: string }, target: RunTarget, dependsOn: Array<string>, worktree: string | null, secrets: Array<string>, };
export type TaskInbox = { rev: string, items: Array<AttentionItem>, nextAfterId: string | null, };
export type TaskLink = { id: string, origin: string, kind: TaskLinkKind, };
export type TaskLinkKind = "side" | "handover";
export type TaskLinks = { origin: TaskLink | null, children: Array<TaskLink>, };
export type TaskLocation = "managed" | "directory" | "project" | "worktree";
export type TaskPlan = { position: number | null, generation: number | null, id: string, source: PlanSource, version: number, atMs: number, steps: Array<PlanStep>, };
export type TaskRecipe = { instruction: string, profile: string | null, criteria: Array<CompletionCriterion>, workflowId: string | null, };
export type TaskRef = { id: string, title: string, closed: boolean, };
export type TaskResourceKind = "agent" | "run" | "terminal" | "unit";
export type TaskResources = { attribution: ResourceAttribution, samples: Array<ResourceSample>, processes: Array<ResourceProcess>, ports: Array<number>, portsComplete: boolean, limited: boolean, };
export type TaskResourcesQuery = { kind: TaskResourceKind, id: string, };
export type TemplateItem = { name: string, path: string, };
export type TemplateProblem = "not_found" | "unknown_placeholder" | "invalid_content" | "invalid_target" | "invalid_title" | "invalid_date" | "invalid_time" | "output_too_large";
export type Templates = { items: Array<TemplateItem>, 
/**
 * The folder that holds them. What is below it is neither a database nor a row.
 */
folder: string, };
export type TerminalAttached = { streamId: number, cols: number, rows: number, 
/**
 * This attachment accepts input and its tmux server is 3.5 or newer, so the app may
 * send Shift+Enter as an extended key: a program that did not ask for extended keys still
 * gets Enter. Older tmux drops it there, so the app then leaves Shift+Enter as plain Enter.
 */
extendedKeys: boolean, inputDrain?: boolean, };
export type TerminalChanged = { rev: string, };
export type TerminalError = { "code": "terminal.command_too_long", "detail": { limit_bytes: number, } } | { "code": "terminal.command_invalid" } | { "code": "terminal.invalid_cursor" } | { "code": "terminal.list_changed" } | { "code": "terminal.title_too_long", "detail": { limit: number, } } | { "code": "terminal.invalid_size", "detail": { cols: number, rows: number, } } | { "code": "terminal.stream_unavailable", "detail": Record<symbol, never> } | { "code": "terminal.not_found", "detail": { id: string, } } | { "code": "terminal.project_not_found", "detail": { id: string, } } | { "code": "terminal.cwd_invalid", "detail": { path: string, } } | { "code": "terminal.agent_owned" } | { "code": "terminal.launch_owned" } | { "code": "terminal.origin_unconfirmed" } | { "code": "terminal.state_changed", "detail": { project_id: string | null, } };
export type TerminalFolderSettings = "allow" | "exclude" | "confirm";
export type TerminalInputDrained = { drained: boolean, };
export type TerminalPlan = { 
/**
 * Confirm requires separate consent before submitting this plan.
 */
folderSettings?: TerminalFolderSettings, needsConfirmation?: boolean, session?: string, folderFiles?: Array<string>, moreFolderFiles?: number, generation: number, settingsVersion: number, used: boolean, plan: string, rights: Array<string>, rightsKnown: boolean, chosenPermission?: string, currentPermission?: string, currentDetail?: string, carriedPermission?: string, uncarriedPermission?: string, };
export type TerminalProfile = { name: string, command: string, };
export type TerminalProfiles = { items: Array<TerminalProfile>, };
export type TerminalSession = { id: string, projectId: string | null, title: string, cwd: string, kind: SessionKind, alive: boolean, command: string, createdMs: number, origin?: SessionOrigin, 
/**
 * Where a live shell is now, for display; `cwd` stays where it started.
 */
currentPath?: string, };
export type TerminationQuery = { pid: number, startTimeMs: number, 
/**
 * None when the process's sockets could not be established before the signal.
 */
ports: Array<number> | null, bindings?: Array<PortBinding>, };
export type TerminationStatus = { process: ProcessResolution, ports: Array<PortResolution> | null, observedMs: number, };
export type TextEdit = { fromUtf16: number, toUtf16: number, text: string, };
export type TimelineChanged = { id: string, change: number, 
/**
 * Grows when the state around the items changed.
 */
head: number, 
/**
 * Only the new pieces of text.
 */
live: Array<LiveText>, };
export type TimelineItem = { 
/**
 * The order on the screen. It never changes.
 */
position: number, atMs: number, turn: string | null, open: boolean, body: ChatItemBody, 
/**
 * The number of the last piece of text in the body.
 */
part: number, continuation?: string, afterPart?: number, shown: string | null, own?: true, byParent?: boolean, };
export type TitleExpect = { title: string, };
export type TitleMs = { app: string, title: string, ms: number, };
export type TlsOptions = { verify: boolean, caPath: string | null, clientCertPath: string | null, clientKeyPath: string | null, };
export type ToTerminal = { id: string, 
/**
 * The one the window shows.
 */
generation: number, 
/**
 * Only a confirmation that showed what still runs sends true. A turn is not ended for it.
 */
stopRunning: boolean, 
/**
 * `state` of the `agents.work_running` the user confirmed.
 */
confirmed?: string, reservations?: Array<[string, number]>, plan: string, };
export type TokenCount = { 
/**
 * All input, including what was read from and written to a cache.
 */
input: number, output: number, cacheRead: number, cacheWrite: number, };
export type Tokens = { input: number, output: number, cacheRead: number, cacheWrite: number, 
/**
 * Total reported by the tool for this session, in billionths of a US dollar.
 * A tool can provide a catalog estimate. No local rate or billing assumption.
 */
reportedCostNanoUsd?: number, };
export type ToolCheck = { result: ToolResult, 
/**
 * Only with [`ToolResult::Unknown`].
 */
reason?: UnknownReason, 
/**
 * The daemon's `PATH`, which setup or a shell environment reload saved from the login shell.
 */
login: ToolPlace, 
/**
 * What the interactive shell (`bash -lic`) answered.
 */
interactive: ToolPlace, 
/**
 * Which of the two Devbox starts this tool from.
 */
runs?: ToolShell, version?: string, 
/**
 * The version an old tool has to reach.
 */
needs?: string, 
/**
 * Only for tools whose sign-in can be checked.
 */
signIn?: SignIn, };
export type ToolOption = { 
/**
 * What an answer names it by.
 */
value: string, label: string, 
/**
 * The tool says that it refuses. What it does not say may allow, also for good.
 */
refuses: boolean, };
export type ToolPlace = { "state": "found", path: string, } | { "state": "missing" } | { "state": "noAnswer" } | { "state": "notAsked" };
export type ToolProfile = { id: string, label: string, command: string, hooks: Hooks, waitingPatterns: Array<string>, 
/**
 * How a profile with `hooks = "none"` or `"omp"` gets the task's prompt as an argument (see
 * `prompt_arg`).
 * Without it the prompt is not passed.
 */
promptArg: string | null, 
/**
 * How a conversation starts a tool that speaks the Agent Client Protocol: its program and
 * arguments (see `acp_command`). Without it the tool runs only in a terminal.
 */
acp?: Array<string>, };
export type ToolResult = "ok" | "old" | "missing" | "unknown" | "problem";
export type ToolShell = "login" | "interactive";
export type ToolsDiagnosticsInfo = { logDir: string, };
export type ToolsEmpty = Record<symbol, never>;
export type ToolsError = { "code": "tools.invalid_input" } | { "code": "tools.support_failed" } | { "code": "tools.support_too_large" } | { "code": "daemon_restarting" };
export type Trashed = { trashPath: string, };
export type TreeItem = { 
/**
 * Vault-relative `/` path.
 */
path: string, dir: boolean, title: string, };
export type TreeParams = { 
/**
 * `null` starts a new listing; otherwise the previous page's `nextCursor`.
 */
cursor: string | null, };
export type TrustAnswer = { 
/**
 * `digest` of that error: the answer holds only for the files that were shown.
 */
digest: string, answer: TrustChoice, };
export type TrustApprove = { id: string, expectedCanonicalPath: string, expectedDigest: string, expectedScopeVersion: number, };
export type TrustChoice = "use" | "without";
export type TrustOperation = "create" | "run" | "test" | "launch" | "discard" | "merge" | "pr" | "cleanup";
export type TrustPreview = { status: TrustPreviewStatus, projectId: string, projectName: string, canonicalPath: string, configPath: string, digest: string | null, scopeVersion: number, approved: boolean, requiresApproval: boolean, config: ProjectConfig | null, executionDirectories: Array<string>, runDefinitions: Array<RunDef>, };
export type TrustPreviewParams = { id: string, operation: TrustOperation, agentId: string | null, worktrees: Array<string>, worktree: boolean | null, };
export type TrustPreviewStatus = "not_required" | "approval_required" | "approved";
export type TurnBy = "user" | "tool";
export type TurnChanges = { turn: string | null, startedMs: number | null, running: boolean, previous: string | null, next: string | null, files: Array<TurnFile>, more: number, commands: number, cut: boolean, };
export type TurnFile = { path: string, steps: Array<TurnStep>, };
export type TurnStep = { position: number, atMs: number, change: ChatFileChange, diff: string, leftOut: number, };
export type UnavailableOwner = { owner: RunOwner, reason: UnavailableReason, 
/**
 * When the definitions shown for it were read.
 */
lastReadMs?: number, };
export type UnavailableReason = { "kind": "folder" } | { "kind": "config" } | { "kind": "failed" } | { "kind": "definition", id: string, reason: string, } | { "kind": "timeout" } | { "kind": "notReached" };
export type UndefineRun = { owner?: RunOwner, projectId?: string, id: string, expected?: Definition, };
export type UndoStop = { runId: string, attemptId: string | null, graphFingerprint: string | null, };
export type UnitsResult = { available: boolean, 
/**
 * The project list could not be read. Items can still be listed without attribution.
 */
projectsUnavailable: boolean, reason?: UnitsUnavailableReason, items: Array<UserUnitInfo>, 
/**
 * More distinct user-owned services and timers matched than fit in the result.
 */
truncated: boolean, };
export type UnitsUnavailableReason = "cliMissing" | "managerUnavailable";
export type UnknownReason = "shellNoAnswer" | "versionNoAnswer" | "notChecked";
export type UpdateDatabase = { path: string, id: string, 
/**
 * `rev` of the definition that was shown.
 */
rev: string, change: DatabaseChange, };
export type UpdateRow = { 
/**
 * The shown Row.rev, required without an ID.
 */
rev: string | null, database: ShownDatabase, path: string, 
/**
 * The row ID that was shown. `null` when the row had none.
 */
row: string | null, change: RowChange, 
/**
 * The view that was shown: the answer says when its filters leave the row out.
 */
view: string | null, };
export type Upstream = { remote: string, destinationRef: string, };
export type UseSchedule = { id: string, 
/**
 * The one of the preview the user confirms.
 */
digest: string, };
export type UsedFolder = { path: string, users: Array<FolderUser>, total: number, };
export type UserUnitInfo = { name: string, description: string, loadState: string, activeState: string, subState: string, kind: UserUnitKind, 
/**
 * A timer's next run. One that counts from boot or from its last run is converted to
 * wall-clock time with the daemon's clocks. Absent when nothing is scheduled.
 */
nextElapseMs?: number, 
/**
 * The unit a timer starts.
 */
triggers?: string, 
/**
 * The registered project whose folder holds a service's `WorkingDirectory`. A timer has
 * the project of the listed unit it triggers.
 */
projectId?: string, };
export type UserUnitKind = "service" | "timer";
export type ValueProblem = { "kind": "number" } | { "kind": "date" } | { "kind": "checkbox" } | { "kind": "option", value: string, } | { "kind": "long" } | { "kind": "shape" };
export type VarOrigin = "environment" | "capture";
export type VerificationEvidence = { run: Run, before: CodeSnapshot | null, after: CodeSnapshot | null, current: CodeSnapshot | null, validity: EvidenceValidity, previous: string | null, rechecks: Array<string>, unresolved: Array<FailedCheck>, historyLimited: boolean, recheck: RecheckRun | null, };
export type View = { id: string, name: string, type: ViewType, columns: Array<string>, groupBy?: string, filters: Array<Filter>, sort: Array<Sort>, };
export type ViewOrigins = { filters: Array<number | null>, sort: Array<number | null>, };
export type ViewParams = { at: DatabaseAt, view: string | null, cursor: string | null, };
export type ViewType = "table" | "board";
export type WaitTerminalInput = { streamId: number, };
export type WaitingImages = { images: Array<string>, };
export type WebhookEmpty = Record<symbol, never>;
export type WebhookFixture = { id: string, name: string, request: WebhookReceivedDetail, };
export type WebhookHistoryQuery = { listenerId: string, before: string | null, limit: number, };
export type WebhookListener = { id: string, port: number, lan: boolean, addresses: Array<string>, running: boolean, };
export type WebhookListenerId = { id: string, };
export type WebhookListenerList = { items: Array<WebhookListener>, };
export type WebhookReceived = { listenerId: string, id: string, method: string, path: string, sizeBytes: number, atMs: number, truncated: boolean, };
export type WebhookReceivedDetail = { received: WebhookReceived, query: string, headers: Array<[string, string]>, bodyBase64: string, previewTruncated: boolean, };
export type WebhookReceivedId = { id: string, };
export type WebhookReceivedPage = { items: Array<WebhookReceived>, };
export type WebhookRuleList = { items: Array<ResponseRule>, };
export type WebhookRuleRef = { listenerId: string, id: string, };
export type WebhookSaveFixture = { receivedId: string, name: string, };
export type WebhookStartListener = { port: number, lan: boolean, };
export type WebhookUpsertRule = { listenerId: string, rule: ResponseRule, };
export type WebhooksError = { "code": "webhooks.invalid_input" } | { "code": "webhooks.not_found" } | { "code": "webhooks.bind_failed" } | { "code": "webhooks.limit_reached" } | { "code": "webhooks.storage" };
export type WindowsPackage = "dockerDesktop";
export type WindowsRun = { directory: string, notice: string, };
export type WireError = { code: string, detail?: unknown, };
export type WithTag = { 
/**
 * The text `notes.tags` gave. Its case is kept.
 */
tag: string, 
/**
 * `null` starts at the first note; otherwise the previous page's `nextCursor`.
 */
cursor: string | null, };
export type WorkflowAction = { "type": "agent", projectId: string, baseBranch: string | null, profile: string, instruction: string, share: Array<string>, } | { "type": "followUp", task: string, instruction: string, share: Array<string>, } | { "type": "check", projectId: string, definition: string, agentStep: string | null, } | { "type": "wait", target: WorkflowWait, } | { "type": "branch", source: string, } | { "type": "parallel", } | { "type": "confirm", question: string, } | { "type": "record", share: Array<string>, };
export type WorkflowBinding = { step: string, marker: string, projectId: string | null, path: string | null, branch: string | null, profile: string | null, model: string | null, permission: string | null, detail: string, };
export type WorkflowChanged = { id: string, rev: string, };
export type WorkflowDefinition = { id: string, 
/**
 * The expected version on save. Zero creates a new definition.
 */
version: number, name: string, steps: Array<WorkflowStep>, };
export type WorkflowEdge = { step: string, on: WorkflowWhen, };
export type WorkflowError = { "code": "workflows.invalid_input" } | { "code": "workflows.cycle" } | { "code": "workflows.not_found" } | { "code": "workflows.changed" } | { "code": "workflows.busy" } | { "code": "workflows.limit" } | { "code": "workflows.not_ready" } | { "code": "workflows.sensitive" } | { "code": "workflows.unconfirmed" };
export type WorkflowHeader = { id: string, name: string, version: number, };
export type WorkflowKey = { id: string, };
export type WorkflowList = { definitions: Array<WorkflowHeader>, runs: Array<WorkflowRunHeader>, next: string | null, rev: string, };
export type WorkflowPreview = { definition: WorkflowDefinition, bindings: Array<WorkflowBinding>, expect: string, };
export type WorkflowProgress = { step: string, state: StepState, requestId: string | null, cause: string | null, task: string | null, runId: string | null, attemptId: string | null, detail: string | null, draft: string | null, };
export type WorkflowQuery = { task: string | null, before: string | null, };
export type WorkflowRevision = { id: string, version: number, };
export type WorkflowRun = { id: string, change: number, definition: WorkflowDefinition, bindings: Array<WorkflowBinding>, state: WorkflowState, steps: Array<WorkflowProgress>, createdMs: number, updatedMs: number, };
export type WorkflowRunHeader = { id: string, definition: WorkflowHeader, change: number, state: WorkflowState, awaiting: number, updatedMs: number, };
export type WorkflowState = "active" | "paused" | "completed" | "failed" | "cancelled" | "unconfirmed";
export type WorkflowStep = { id: string, label: string, needs: Array<WorkflowEdge>, action: WorkflowAction, };
export type WorkflowWait = { "type": "task", id: string, } | { "type": "run", id: string, };
export type WorkflowWhen = "success" | "failure" | "unknown" | "settled";
export type Workspace = { id: string, name: string, version: number, updatedMs: number, plan: Array<WorkspaceStep>, members: Array<WorkspaceMember>, };
export type WorkspaceAction = { id: string, expect: string, projects: Array<string>, };
export type WorkspaceAssignment = { projectId: string, role: string, baseBranch: string, profile: string, mode: WorkspaceMode, 
/**
 * An omitted field must not detach an existing task.
 */
task: string | null, };
export type WorkspaceBaseline = { uri: string, diskRev: DiskRev | null, textHash: string, leaseId?: string, version?: number, };
export type WorkspaceChanged = { id: string, version: number, rev: string, };
export type WorkspaceCheck = { projectId: string, name: string | null, path: string | null, baseOid: string | null, configDigest: string | null, 
/**
 * Display name only. No command line or setup content.
 */
command: string | null, setupCount: number, copyCount: number, task: string | null, workdir: string | null, branch: string | null, state: string | null, issue: WorkspaceIssue | null, };
export type WorkspaceDelete = { id: string, expect: number, };
export type WorkspaceDraft = { id: string, name: string, plan: Array<WorkspaceStep>, members: Array<WorkspaceAssignment>, expect: number, };
export type WorkspaceError = { "code": "workspaces.invalid_input" } | { "code": "workspaces.not_found" } | { "code": "workspaces.changed" } | { "code": "workspaces.busy" } | { "code": "workspaces.limit" } | { "code": "workspaces.not_ready" } | { "code": "workspaces.unsafe_member" };
export type WorkspaceHeader = { id: string, name: string, version: number, updatedMs: number, count: number, };
export type WorkspaceIdentity = { token: string, requestId: string, rootUri: string, generation: string, };
export type WorkspaceIssue = "missing" | "untrusted" | "moved" | "base" | "profile" | "disabled" | "rejected" | "changed" | "unconfirmed" | "mismatch" | "failed" | "readying";
export type WorkspaceKey = { id: string, };
export type WorkspaceList = { rev: string, items: Array<WorkspaceHeader>, };
export type WorkspaceMember = { projectId: string, role: string, baseBranch: string, profile: string, mode: WorkspaceMode, task: string | null, 
/**
 * The daemon's request receipt, independent of whether the response reached the app.
 */
request: string | null, issue: WorkspaceIssue | null, };
export type WorkspaceMode = "chat" | "cli";
export type WorkspaceProof = { token: string, requestId: string, rootUri: string, generation: string, targets: Array<WorkspaceBaseline>, };
export type WorkspaceStatus = { workspace: Workspace, members: Array<WorkspaceCheck>, expect: string, rev: string, };
export type WorkspaceStep = { text: string, done: boolean, };
export type WorkspaceValidation = { targets: Array<WorkspaceBaseline>, token: string, requestId: string, rootUri: string, generation: string, };
export type WriteFile = { root: CollectionRoot, path: string, text: string, expect: CollectionExpect, };
export type WriteJournal = { leaseId: string, seq: number, baseRev: DiskRev | null, text: string, };
export type Written = { digest: string, rev: string, };
export type WsInput = { "type": "text", data: string, } | { "type": "binary", dataBase64: string, } | { "type": "close", code: number | null, reason: string | null, };
export type WsOpen = { 
/**
 * `ws://`·`wss://` 절대 URL(변수·비밀 참조 가능).
 */
url: string, headers: Array<HeaderRow>, 
/**
 * `Sec-WebSocket-Protocol` 후보(RFC 9110 token, 치환하지 않음).
 */
subprotocols: Array<string>, tls: TlsOptions, env: EnvSnapshot, origin: RequestOrigin | null, };
export type ZellijSessions = { items: Array<string>, };

export interface Methods {
  "activity.day": { kind: "query"; confirm: "none"; params: DayQuery; result: DayActivity; error: ActivityError };
  "activity.export": { kind: "mutation"; confirm: "none"; params: ExportQuery; result: Exported; error: ActivityError };
  "activity.ingest": { kind: "mutation"; confirm: "none"; params: Ingest; result: Ingested; error: ActivityError };
  "activity.range": { kind: "query"; confirm: "none"; params: RangeQuery; result: RangeActivity; error: ActivityError };
  "activity.rules": { kind: "query"; confirm: "none"; params: NoParams; result: RulesView; error: ActivityError };
  "activity.set_rules": { kind: "mutation"; confirm: "none"; params: SetRules; result: RulesRev; error: ActivityError };
  "activity.status": { kind: "query"; confirm: "none"; params: NoParams; result: ActivityStatus; error: ActivityError };
  "agents.attach": { kind: "mutation"; confirm: "none"; params: AttachPiece; result: AttachState; error: AgentsError };
  "agents.attachment": { kind: "query"; confirm: "none"; params: GetAttachment; result: AttachmentData; error: AgentsError };
  "agents.attachment_remove": { kind: "mutation"; confirm: "none"; params: GetAttachment; result: Done; error: AgentsError };
  "agents.attachments": { kind: "query"; confirm: "none"; params: GetAgent; result: WaitingImages; error: AgentsError };
  "agents.attention": { kind: "query"; confirm: "none"; params: ListAgents; result: TaskInbox; error: AgentsError };
  "agents.bundle": { kind: "query"; confirm: "none"; params: GetAgent; result: ContextBundle; error: AgentsError };
  "agents.bundles": { kind: "query"; confirm: "none"; params: NoParams; result: BundleList; error: AgentsError };
  "agents.capabilities": { kind: "query"; confirm: "none"; params: GetCapabilities; result: ChatSupport; error: AgentsError };
  "agents.change_pin": { kind: "mutation"; confirm: "none"; params: ChangePin; result: Done; error: AgentsError };
  "agents.changes": { kind: "query"; confirm: "none"; params: GetAgent; result: AgentChanges | null; error: AgentsError };
  "agents.child_result": { kind: "query"; confirm: "none"; params: GetChild; result: ChildResult; error: AgentsError };
  "agents.children": { kind: "query"; confirm: "none"; params: GetAgent; result: AgentChildren; error: AgentsError };
  "agents.cleanup": { kind: "mutation"; confirm: "always"; params: CleanupAgents; result: Done; error: AgentsError };
  "agents.cleanup_candidates": { kind: "query"; confirm: "none"; params: CleanupCandidates; result: CleanupOptions; error: AgentsError };
  "agents.close": { kind: "mutation"; confirm: "always"; params: CloseAgent; result: AgentTask; error: AgentsError };
  "agents.commits": { kind: "query"; confirm: "none"; params: GetAgent; result: AgentCommits; error: AgentsError };
  "agents.compact": { kind: "mutation"; confirm: "none"; params: CompactChat; result: Done; error: AgentsError };
  "agents.compare": { kind: "query"; confirm: "none"; params: CompareTasks; result: Comparison; error: AgentsError };
  "agents.configure": { kind: "mutation"; confirm: "none"; params: ConfigureChat; result: ChatConversation; error: AgentsError };
  "agents.conversation": { kind: "query"; confirm: "none"; params: GetAgent; result: ChatConversation; error: AgentsError };
  "agents.create": { kind: "mutation"; confirm: "none"; params: CreateAgentTask; result: AgentTask; error: AgentsError };
  "agents.criteria": { kind: "query"; confirm: "none"; params: GetAgent; result: CriteriaView; error: AgentsError };
  "agents.delegation": { kind: "query"; confirm: "none"; params: GetAgent; result: Delegation; error: AgentsError };
  "agents.delete_bundle": { kind: "mutation"; confirm: "always"; params: DeleteBundle; result: Done; error: AgentsError };
  "agents.deleted": { kind: "query"; confirm: "none"; params: GetDeleted; result: DeletedIds; error: AgentsError };
  "agents.discard": { kind: "mutation"; confirm: "always"; params: DiscardAgent; result: AgentTask; error: AgentsError };
  "agents.discard_check": { kind: "query"; confirm: "none"; params: GetAgent; result: DiscardCheck; error: AgentsError };
  "agents.event": { kind: "mutation"; confirm: "none"; params: AgentEventParams; result: Done; error: AgentsError };
  "agents.folder_workers": { kind: "query"; confirm: "none"; params: GetFolderWorkers; result: Array<TaskRef>; error: AgentsError };
  "agents.get": { kind: "query"; confirm: "none"; params: GetAgent; result: AgentTask; error: AgentsError };
  "agents.git_stats": { kind: "query"; confirm: "none"; params: PingParams; result: AgentGitStats; error: AgentsError };
  "agents.handover_changes": { kind: "query"; confirm: "none"; params: GetAgent; result: Array<HandoverFile> | null; error: AgentsError };
  "agents.history": { kind: "query"; confirm: "none"; params: GetAgentHistory; result: AgentHistoryPage; error: AgentsError };
  "agents.history_delete": { kind: "mutation"; confirm: "always"; params: DeleteHistory; result: DeletedHistory; error: AgentsError };
  "agents.history_keep": { kind: "query"; confirm: "none"; params: GetKeep; result: HistoryKeep; error: AgentsError };
  "agents.history_keep_set": { kind: "mutation"; confirm: "always"; params: SetKeep; result: HistoryKeep; error: AgentsError };
  "agents.import_candidates": { kind: "query"; confirm: "none"; params: GetImportCandidates; result: ImportCandidates; error: AgentsError };
  "agents.import_session": { kind: "mutation"; confirm: "none"; params: ImportSession; result: ImportedSession; error: AgentsError };
  "agents.interrupt": { kind: "mutation"; confirm: "none"; params: InterruptChat; result: Done; error: AgentsError };
  "agents.link_task": { kind: "mutation"; confirm: "none"; params: TaskLink; result: Done; error: AgentsError };
  "agents.list": { kind: "query"; confirm: "none"; params: ListAgents; result: AgentsList; error: AgentsError };
  "agents.mark_read": { kind: "mutation"; confirm: "none"; params: MarkRead; result: Done; error: AgentsError };
  "agents.merge": { kind: "mutation"; confirm: "always"; params: MergeAgent; result: AgentTask; error: AgentsError };
  "agents.news_taken": { kind: "mutation"; confirm: "none"; params: TakeNews; result: Done; error: AgentsError };
  "agents.outline": { kind: "query"; confirm: "none"; params: GetOutline; result: Outline; error: AgentsError };
  "agents.past": { kind: "query"; confirm: "none"; params: GetAgent; result: PastTask; error: AgentsError };
  "agents.patch": { kind: "query"; confirm: "none"; params: GetAgentPatch; result: AgentPatch; error: AgentsError };
  "agents.pin_detail": { kind: "query"; confirm: "none"; params: PinTarget; result: PinRow; error: AgentsError };
  "agents.pins": { kind: "query"; confirm: "none"; params: NoParams; result: PinsPage; error: AgentsError };
  "agents.plan": { kind: "query"; confirm: "none"; params: GetPlan; result: PlanView; error: AgentsError };
  "agents.pr": { kind: "mutation"; confirm: "always"; params: PrAgent; result: AgentTask; error: AgentsError };
  "agents.preset_delete": { kind: "mutation"; confirm: "reversible"; params: DeletePreset; result: Done; error: AgentsError };
  "agents.preset_save": { kind: "mutation"; confirm: "none"; params: SavePreset; result: AgentPreset; error: AgentsError };
  "agents.presets": { kind: "query"; confirm: "none"; params: NoParams; result: AgentPresets; error: AgentsError };
  "agents.profiles": { kind: "query"; confirm: "none"; params: PingParams; result: AgentProfiles; error: AgentsError };
  "agents.queue": { kind: "mutation"; confirm: "none"; params: ChangeQueue; result: ChatQueue; error: AgentsError };
  "agents.rebase": { kind: "mutation"; confirm: "none"; params: RebaseAgent; result: AgentRebase; error: AgentsError };
  "agents.rebase_abort": { kind: "mutation"; confirm: "none"; params: GetAgent; result: AgentTask; error: AgentsError };
  "agents.rebase_status": { kind: "query"; confirm: "none"; params: GetAgent; result: AgentRebaseStatus; error: AgentsError };
  "agents.recover_conversation": { kind: "mutation"; confirm: "none"; params: RecoverConversation; result: AgentTask; error: AgentsError };
  "agents.reopen": { kind: "mutation"; confirm: "none"; params: ReopenChat; result: AgentTask; error: AgentsError };
  "agents.resources": { kind: "query"; confirm: "none"; params: PingParams; result: AgentResources; error: AgentsError };
  "agents.respond": { kind: "mutation"; confirm: "none"; params: RespondRequest; result: Done; error: AgentsError };
  "agents.resume": { kind: "mutation"; confirm: "none"; params: ResumeAgent; result: AgentTask; error: AgentsError };
  "agents.review": { kind: "mutation"; confirm: "none"; params: GetAgent; result: AgentTask; error: AgentsError };
  "agents.save_bundle": { kind: "mutation"; confirm: "none"; params: ContextBundle; result: BundleHeader; error: AgentsError };
  "agents.send": { kind: "mutation"; confirm: "none"; params: SendToAgent; result: AgentTask; error: AgentsError };
  "agents.set_criteria": { kind: "mutation"; confirm: "none"; params: TaskCriteria; result: Done; error: AgentsError };
  "agents.set_delegation": { kind: "mutation"; confirm: "none"; params: SetDelegation; result: Delegation; error: AgentsError };
  "agents.set_plan": { kind: "mutation"; confirm: "none"; params: EditPlan; result: Done; error: AgentsError };
  "agents.set_title": { kind: "mutation"; confirm: "none"; params: SetAgentTitle; result: AgentTask; error: AgentsError };
  "agents.snooze": { kind: "mutation"; confirm: "none"; params: SnoozeTask; result: Done; error: AgentsError };
  "agents.start": { kind: "mutation"; confirm: "none"; params: StartAgentTask; result: AgentTask; error: AgentsError };
  "agents.started": { kind: "query"; confirm: "none"; params: StartAgentTask; result: StartedTask | null; error: AgentsError };
  "agents.submit": { kind: "mutation"; confirm: "none"; params: SubmitInstruction; result: QueuedInstruction; error: AgentsError };
  "agents.task_links": { kind: "query"; confirm: "none"; params: GetAgent; result: TaskLinks; error: AgentsError };
  "agents.terminal_plan": { kind: "query"; confirm: "none"; params: GetAgent; result: TerminalPlan; error: AgentsError };
  "agents.test": { kind: "mutation"; confirm: "none"; params: GetAgent; result: AgentTest; error: AgentsError };
  "agents.timeline": { kind: "query"; confirm: "none"; params: GetTimeline; result: ChatTimeline; error: AgentsError };
  "agents.to_terminal": { kind: "mutation"; confirm: "none"; params: ToTerminal; result: MovedToTerminal; error: AgentsError };
  "agents.turn_changes": { kind: "query"; confirm: "none"; params: GetTurnChanges; result: TurnChanges; error: AgentsError };
  "agents.usage": { kind: "query"; confirm: "none"; params: GetAgent; result: AgentUsage; error: AgentsError };
  "api.collection_delete": { kind: "mutation"; confirm: "always"; params: DeleteFile; result: Done; error: ApiError };
  "api.collection_read": { kind: "query"; confirm: "none"; params: FileRef; result: FileText; error: ApiError };
  "api.collection_review": { kind: "mutation"; confirm: "none"; params: ReviewFile; result: Done; error: ApiError };
  "api.collection_write": { kind: "mutation"; confirm: "none"; params: WriteFile; result: Written; error: ApiError };
  "api.collections": { kind: "query"; confirm: "none"; params: CollectionsQuery; result: CollectionList; error: ApiError };
  "api.cookies": { kind: "query"; confirm: "none"; params: CookieJarRef; result: CookieList; error: ApiError };
  "api.cookies_clear": { kind: "mutation"; confirm: "always"; params: CookieJarRef; result: Done; error: ApiError };
  "api.grpc_call": { kind: "stream"; confirm: "none"; params: GrpcCall; result: StreamOpened; error: ApiError };
  "api.grpc_describe": { kind: "query"; confirm: "none"; params: GrpcTarget; result: GrpcCatalog; error: ApiError };
  "api.history": { kind: "query"; confirm: "none"; params: HistoryQuery; result: HistoryPage; error: ApiError };
  "api.history_get": { kind: "query"; confirm: "none"; params: HistoryId; result: HistoryEntry; error: ApiError };
  "api.mcp_apps_connect": { kind: "stream"; confirm: "none"; params: McpConnect; result: StreamOpened; error: ApiError };
  "api.mcp_connect": { kind: "stream"; confirm: "none"; params: McpConnect; result: StreamOpened; error: ApiError };
  "api.send": { kind: "stream"; confirm: "none"; params: SendRequest; result: StreamOpened; error: ApiError };
  "api.sse_open": { kind: "stream"; confirm: "none"; params: SseOpen; result: StreamOpened; error: ApiError };
  "api.ws_open": { kind: "stream"; confirm: "none"; params: WsOpen; result: StreamOpened; error: ApiError };
  "connections.cancel": { kind: "mutation"; confirm: "always"; params: ConnectionCommit; result: ExternalTask; error: ConnectionError };
  "connections.fetch": { kind: "mutation"; confirm: "always"; params: ExternalFetch; result: ExternalTask; error: ConnectionError };
  "connections.history": { kind: "query"; confirm: "none"; params: ConnectionHistory; result: ExternalHistory; error: ConnectionError };
  "connections.list": { kind: "query"; confirm: "none"; params: ListConnections; result: ConnectionList; error: ConnectionError };
  "connections.preview": { kind: "query"; confirm: "none"; params: ConnectionIntent; result: ConnectionPreview; error: ConnectionError };
  "connections.probe": { kind: "mutation"; confirm: "always"; params: ConnectionKey; result: AgentConnection; error: ConnectionError };
  "connections.remote": { kind: "query"; confirm: "none"; params: ConnectionRead; result: RemotePage; error: ConnectionError };
  "connections.remove": { kind: "mutation"; confirm: "always"; params: ConnectionKey; result: Done; error: ConnectionError };
  "connections.replay": { kind: "query"; confirm: "none"; params: ReplayTurn; result: AgUiReplay; error: ConnectionError };
  "connections.save": { kind: "mutation"; confirm: "always"; params: SaveConnection; result: AgentConnection; error: ConnectionError };
  "connections.send": { kind: "mutation"; confirm: "always"; params: ConnectionCommit; result: ExternalTask; error: ConnectionError };
  "connections.task": { kind: "query"; confirm: "none"; params: ExternalKey; result: ExternalTask; error: ConnectionError };
  "debug.echo": { kind: "stream"; confirm: "none"; params: EchoParams; result: StreamOpened; error: DebugError };
  "deps.audit": { kind: "mutation"; confirm: "none"; params: ProjectQuery; result: AuditJob; error: DepsError };
  "deps.audit_status": { kind: "query"; confirm: "none"; params: JobQuery; result: AuditJob; error: DepsError };
  "deps.list": { kind: "query"; confirm: "none"; params: ProjectQuery; result: DependencyInventory; error: DepsError };
  "documents.claim": { kind: "mutation"; confirm: "none"; params: ClaimDocument; result: Claimed; error: DocumentsError };
  "documents.journal": { kind: "mutation"; confirm: "none"; params: WriteJournal; result: Done; error: DocumentsError };
  "documents.journal_drop": { kind: "mutation"; confirm: "none"; params: DropJournal; result: Done; error: DocumentsError };
  "documents.journal_read": { kind: "query"; confirm: "none"; params: LeaseRef; result: JournalText; error: DocumentsError };
  "documents.read": { kind: "query"; confirm: "none"; params: ReadDocument; result: DiskDocument; error: DocumentsError };
  "documents.release": { kind: "mutation"; confirm: "none"; params: LeaseRef; result: Done; error: DocumentsError };
  "documents.rename": { kind: "mutation"; confirm: "none"; params: RenameDocument; result: Renamed; error: DocumentsError };
  "documents.renew": { kind: "mutation"; confirm: "none"; params: RenewLeases; result: Renewed; error: DocumentsError };
  "documents.save": { kind: "mutation"; confirm: "none"; params: SaveDocument; result: Saved; error: DocumentsError };
  "documents.take": { kind: "mutation"; confirm: "none"; params: TakeDocument; result: Claimed; error: DocumentsError };
  "files.create": { kind: "mutation"; confirm: "none"; params: FileKey; result: EntryInfo; error: FilesError };
  "files.delete": { kind: "mutation"; confirm: "always"; params: DeleteSourceFile; result: Done; error: FilesError };
  "files.external_editor": { kind: "mutation"; confirm: "none"; params: OpenSourceEditor; result: SourceEditorOpened; error: FilesError };
  "files.preview": { kind: "query"; confirm: "none"; params: PreviewFile; result: SourcePreview; error: FilesError };
  "files.stat": { kind: "query"; confirm: "none"; params: FileKey; result: EntryInfo; error: FilesError };
  "files.tree": { kind: "query"; confirm: "none"; params: FileTreeQuery; result: FileTree; error: FilesError };
  "folders.changes": { kind: "query"; confirm: "none"; params: FolderViewRef; result: FolderChanges; error: FoldersError };
  "folders.find": { kind: "query"; confirm: "none"; params: FolderFind; result: FolderHits; error: FoldersError };
  "folders.open": { kind: "query"; confirm: "none"; params: FolderTarget; result: FolderView; error: FoldersError };
  "folders.patch": { kind: "query"; confirm: "none"; params: FolderFileQuery; result: FolderPatch; error: FoldersError };
  "folders.read": { kind: "query"; confirm: "none"; params: FolderFileQuery; result: FolderFile; error: FoldersError };
  "folders.tree": { kind: "query"; confirm: "none"; params: FolderTreeQuery; result: FolderTree; error: FoldersError };
  "git.blame": { kind: "query"; confirm: "none"; params: GitPathQuery; result: Array<BlameLine>; error: SourceGitError };
  "git.branch_delete": { kind: "mutation"; confirm: "always"; params: GitBranchDeleteParams; result: Done; error: SourceGitError };
  "git.branches": { kind: "query"; confirm: "none"; params: GitTargetQuery; result: Array<SourceBranch>; error: SourceGitError };
  "git.checkout": { kind: "mutation"; confirm: "none"; params: GitCheckoutParams; result: Done; error: SourceGitError };
  "git.cleanup": { kind: "mutation"; confirm: "always"; params: GitCleanupParams; result: Done; error: SourceGitError };
  "git.cleanup_candidates": { kind: "query"; confirm: "none"; params: GitTargetQuery; result: Array<CleanupCandidate>; error: SourceGitError };
  "git.commit": { kind: "mutation"; confirm: "none"; params: GitCommitParams; result: Done; error: SourceGitError };
  "git.conflict_apply": { kind: "mutation"; confirm: "reversible"; params: ConflictApply; result: Done; error: SourceGitError };
  "git.conflict_preview": { kind: "query"; confirm: "none"; params: GitPathQuery; result: ConflictPreview; error: SourceGitError };
  "git.conflicts": { kind: "query"; confirm: "none"; params: GitTargetQuery; result: Array<ConflictEntry>; error: SourceGitError };
  "git.diff": { kind: "query"; confirm: "none"; params: GitDiffQuery; result: DiffSnapshot; error: SourceGitError };
  "git.discard": { kind: "mutation"; confirm: "always"; params: GitFileChange; result: Done; error: SourceGitError };
  "git.fetch": { kind: "mutation"; confirm: "none"; params: GitTargetQuery; result: GitOperation; error: SourceGitError };
  "git.log": { kind: "query"; confirm: "none"; params: GitLogQuery; result: Array<Commit>; error: SourceGitError };
  "git.operation_cancel": { kind: "mutation"; confirm: "none"; params: GitOperationQuery; result: GitOperation; error: SourceGitError };
  "git.operation_status": { kind: "query"; confirm: "none"; params: GitOperationQuery; result: GitOperation; error: SourceGitError };
  "git.overview": { kind: "query"; confirm: "none"; params: GitTargetQuery; result: SourceOverview; error: SourceGitError };
  "git.pull": { kind: "mutation"; confirm: "always"; params: GitPullParams; result: GitOperation; error: SourceGitError };
  "git.push": { kind: "mutation"; confirm: "always"; params: GitPushParams; result: GitOperation; error: SourceGitError };
  "git.stage": { kind: "mutation"; confirm: "reversible"; params: GitFileChange; result: Done; error: SourceGitError };
  "git.stash": { kind: "mutation"; confirm: "none"; params: GitStashParams; result: Done; error: SourceGitError };
  "git.stash_drop": { kind: "mutation"; confirm: "always"; params: GitStashDropParams; result: Done; error: SourceGitError };
  "git.stash_list": { kind: "query"; confirm: "none"; params: GitTargetQuery; result: Array<StashEntry>; error: SourceGitError };
  "git.status": { kind: "query"; confirm: "none"; params: GitTargetQuery; result: SourceStatus; error: SourceGitError };
  "git.unstage": { kind: "mutation"; confirm: "reversible"; params: GitFileChange; result: Done; error: SourceGitError };
  "git.worktrees": { kind: "query"; confirm: "none"; params: GitTargetQuery; result: Array<SourceWorktree>; error: SourceGitError };
  "logs.open": { kind: "stream"; confirm: "none"; params: OpenLogs; result: StreamOpened; error: ObserveError };
  "logs.quote": { kind: "query"; confirm: "none"; params: QuoteLogs; result: LogQuote; error: ObserveError };
  "logs.search": { kind: "query"; confirm: "none"; params: SearchLogs; result: SearchResult; error: ObserveError };
  "lsp.install": { kind: "mutation"; confirm: "none"; params: InstallLsp; result: Installed; error: LspError };
  "lsp.open": { kind: "stream"; confirm: "none"; params: OpenLsp; result: StreamOpened; error: LspError };
  "lsp.restart": { kind: "mutation"; confirm: "none"; params: OpenLsp; result: Done; error: LspError };
  "lsp.semantic": { kind: "query"; confirm: "none"; params: SemanticQuery; result: SemanticReport; error: LspError };
  "lsp.servers": { kind: "query"; confirm: "none"; params: ServersQuery; result: ServersResult; error: LspError };
  "notes.append": { kind: "mutation"; confirm: "none"; params: AppendNote; result: Appended; error: NotesError };
  "notes.append_response": { kind: "mutation"; confirm: "none"; params: AppendResponseNote; result: ResponseNoteAppended; error: NotesError };
  "notes.attach": { kind: "mutation"; confirm: "none"; params: AttachImage; result: Attached; error: NotesError };
  "notes.backlinks": { kind: "query"; confirm: "none"; params: NotePath; result: Backlinks; error: NotesError };
  "notes.capture_status": { kind: "query"; confirm: "none"; params: CaptureCheck; result: CaptureStatus; error: NotesError };
  "notes.create": { kind: "mutation"; confirm: "none"; params: CreateNote; result: CreatedNote; error: NotesError };
  "notes.daily": { kind: "mutation"; confirm: "none"; params: DailyParams; result: DailyNote; error: NotesError };
  "notes.database_create": { kind: "mutation"; confirm: "none"; params: CreateDatabase; result: DatabaseCreated; error: NotesError };
  "notes.database_update": { kind: "mutation"; confirm: "none"; params: UpdateDatabase; result: DatabaseUpdated; error: NotesError };
  "notes.database_view": { kind: "query"; confirm: "none"; params: ViewParams; result: DatabaseView; error: NotesError };
  "notes.delete": { kind: "mutation"; confirm: "reversible"; params: NotePath; result: Trashed; error: NotesError };
  "notes.images_current": { kind: "query"; confirm: "none"; params: CheckNoteImages; result: ImageCheck; error: NotesError };
  "notes.insert": { kind: "mutation"; confirm: "none"; params: InsertNote; result: InsertedNote; error: NotesError };
  "notes.insert_preview": { kind: "query"; confirm: "none"; params: PreviewInsert; result: InsertPreview; error: NotesError };
  "notes.insert_summary": { kind: "mutation"; confirm: "none"; params: InsertSummary; result: SummaryInserted; error: NotesError };
  "notes.read": { kind: "query"; confirm: "none"; params: NotePath; result: NoteContent; error: NotesError };
  "notes.rename": { kind: "mutation"; confirm: "none"; params: RenameNote; result: RenameStarted; error: NotesError };
  "notes.rename_status": { kind: "query"; confirm: "none"; params: RenameOp; result: RenameStatus; error: NotesError };
  "notes.render": { kind: "query"; confirm: "none"; params: RenderNote; result: RenderedNote; error: NotesError };
  "notes.resolve": { kind: "query"; confirm: "none"; params: ResolveLink; result: ResolvedLink; error: NotesError };
  "notes.restore": { kind: "mutation"; confirm: "none"; params: RestoreNote; result: Done; error: NotesError };
  "notes.rewrite_reply": { kind: "mutation"; confirm: "none"; params: RewriteReply; result: Done; error: NotesError };
  "notes.row": { kind: "query"; confirm: "none"; params: RowParams; result: RowOfNote; error: NotesError };
  "notes.row_attach": { kind: "mutation"; confirm: "none"; params: AttachRow; result: RowMade; error: NotesError };
  "notes.row_create": { kind: "mutation"; confirm: "none"; params: CreateRow; result: RowMade; error: NotesError };
  "notes.row_preview": { kind: "query"; confirm: "none"; params: PreviewRow; result: RowPreview; error: NotesError };
  "notes.row_update": { kind: "mutation"; confirm: "none"; params: UpdateRow; result: RowUpdated; error: NotesError };
  "notes.select_response_target": { kind: "mutation"; confirm: "none"; params: SelectResponseNote; result: ResponseNoteSelection; error: NotesError };
  "notes.tags": { kind: "query"; confirm: "none"; params: NoParams; result: Tags; error: NotesError };
  "notes.templates": { kind: "query"; confirm: "none"; params: NoParams; result: Templates; error: NotesError };
  "notes.tree": { kind: "query"; confirm: "none"; params: TreeParams; result: NoteTree; error: NotesError };
  "notes.with_tag": { kind: "query"; confirm: "none"; params: WithTag; result: TaggedNotes; error: NotesError };
  "observe.kill": { kind: "mutation"; confirm: "always"; params: KillProcess; result: KillResult; error: ObserveError };
  "observe.port_list": { kind: "query"; confirm: "none"; params: PortListQuery; result: PortList; error: ObserveError };
  "observe.problems": { kind: "query"; confirm: "none"; params: ProblemsQuery; result: ProblemsResult; error: ObserveError };
  "observe.processes": { kind: "query"; confirm: "none"; params: ProcessesQuery; result: Array<ProcessInfo>; error: ObserveError };
  "observe.resolve_location": { kind: "query"; confirm: "none"; params: ResolveFileLocation; result: FileLocation; error: ObserveError };
  "observe.system": { kind: "query"; confirm: "none"; params: ObserveQuery; result: SystemInfo; error: ObserveError };
  "observe.task_resources": { kind: "query"; confirm: "none"; params: TaskResourcesQuery; result: TaskResources; error: ObserveError };
  "observe.termination_status": { kind: "query"; confirm: "none"; params: TerminationQuery; result: TerminationStatus; error: ObserveError };
  "observe.units": { kind: "query"; confirm: "none"; params: ObserveQuery; result: UnitsResult; error: ObserveError };
  "projects.activity_profiles": { kind: "query"; confirm: "none"; params: ListProjects; result: ActivityProjects; error: ProjectsError };
  "projects.add": { kind: "mutation"; confirm: "none"; params: AddProject; result: Project; error: ProjectsError };
  "projects.clone": { kind: "mutation"; confirm: "none"; params: CloneProject; result: Project; error: ProjectsError };
  "projects.config": { kind: "query"; confirm: "none"; params: GetProjectConfig; result: ProjectConfigResult; error: ProjectsError };
  "projects.launch": { kind: "mutation"; confirm: "none"; params: LaunchProject; result: LaunchResult; error: ProjectsError };
  "projects.list": { kind: "query"; confirm: "none"; params: ListProjects; result: ProjectList; error: ProjectsError };
  "projects.prompts": { kind: "query"; confirm: "none"; params: ProjectPrompts; result: PromptList; error: ProjectsError };
  "projects.remove": { kind: "mutation"; confirm: "always"; params: RemoveProject; result: Done; error: ProjectsError };
  "projects.scan": { kind: "query"; confirm: "none"; params: ScanProjects; result: ScanResult; error: ProjectsError };
  "projects.set_activity_aliases": { kind: "mutation"; confirm: "none"; params: SetActivityAliases; result: Done; error: ProjectsError };
  "projects.set_favorite": { kind: "mutation"; confirm: "none"; params: SetFavorite; result: Done; error: ProjectsError };
  "projects.summary": { kind: "query"; confirm: "none"; params: SummaryProjects; result: ProjectSummaryList; error: ProjectsError };
  "projects.trust_approve": { kind: "mutation"; confirm: "none"; params: TrustApprove; result: Done; error: ProjectsError };
  "projects.trust_preview": { kind: "query"; confirm: "none"; params: TrustPreviewParams; result: TrustPreview; error: ProjectsError };
  "runtime.container_action": { kind: "mutation"; confirm: "reversible"; params: ContainerActionParams; result: ContainerActionResult; error: ContainerError };
  "runtime.containers": { kind: "query"; confirm: "none"; params: ContainersQuery; result: ContainersResult; error: ContainerError };
  "runtime.define": { kind: "mutation"; confirm: "none"; params: DefineRun; result: DefineResult; error: RuntimeError };
  "runtime.detect": { kind: "query"; confirm: "none"; params: DetectRuns; result: Array<Suggestion>; error: RuntimeError };
  "runtime.evidence": { kind: "query"; confirm: "none"; params: RunId; result: VerificationEvidence; error: RuntimeError };
  "runtime.exited": { kind: "mutation"; confirm: "always"; params: Exited; result: Done; error: RuntimeError };
  "runtime.get": { kind: "query"; confirm: "none"; params: RunId; result: RunDetail; error: RuntimeError };
  "runtime.lineage": { kind: "query"; confirm: "none"; params: RunId; result: RunLineage; error: RuntimeError };
  "runtime.list": { kind: "query"; confirm: "none"; params: ListRuns; result: DefinitionList; error: RuntimeError };
  "runtime.overview": { kind: "query"; confirm: "none"; params: OverviewQuery; result: Overview; error: RuntimeError };
  "runtime.pending_schedule_notices": { kind: "query"; confirm: "none"; params: PendingScheduleNoticesQuery; result: PendingScheduleNotices; error: RuntimeError };
  "runtime.recheck": { kind: "mutation"; confirm: "always"; params: RecheckRun; result: Run; error: RuntimeError };
  "runtime.resolve_folder": { kind: "query"; confirm: "none"; params: ExecutionFolder; result: ExecutionFolder; error: RuntimeError };
  "runtime.restart": { kind: "mutation"; confirm: "none"; params: RunId; result: Run; error: RuntimeError };
  "runtime.runs": { kind: "query"; confirm: "none"; params: RunsQuery; result: RunsResult; error: RuntimeError };
  "runtime.schedule_preview": { kind: "query"; confirm: "none"; params: PersonalScheduleId; result: SchedulePreviewed; error: RuntimeError };
  "runtime.schedule_use": { kind: "mutation"; confirm: "none"; params: UseSchedule; result: Done; error: RuntimeError };
  "runtime.schedules": { kind: "query"; confirm: "none"; params: SchedulesQuery; result: SchedulesResult; error: RuntimeError };
  "runtime.start": { kind: "mutation"; confirm: "none"; params: StartRun; result: Run; error: RuntimeError };
  "runtime.stop": { kind: "mutation"; confirm: "reversible"; params: RunId; result: Run; error: RuntimeError };
  "runtime.summary": { kind: "query"; confirm: "none"; params: RunSummaryQuery; result: RunSummary; error: RuntimeError };
  "runtime.undefine": { kind: "mutation"; confirm: "always"; params: UndefineRun; result: Done; error: RuntimeError };
  "runtime.undo_stop": { kind: "mutation"; confirm: "none"; params: UndoStop; result: Run; error: RuntimeError };
  "search.notes": { kind: "query"; confirm: "none"; params: NotesQuery; result: NoteHits; error: SearchError };
  "search.query": { kind: "stream"; confirm: "none"; params: SearchQuery; result: StreamOpened; error: SearchError };
  "search.save": { kind: "mutation"; confirm: "none"; params: SaveSearch; result: SavedRef; error: SearchError };
  "search.saved": { kind: "query"; confirm: "none"; params: NoParams; result: SavedSearches; error: SearchError };
  "search.unsave": { kind: "mutation"; confirm: "reversible"; params: SavedId; result: Done; error: SearchError };
  "secrets.delete": { kind: "mutation"; confirm: "always"; params: Name; result: Done; error: SecretsError };
  "secrets.export_key": { kind: "query"; confirm: "none"; params: Empty; result: Recovery; error: SecretsError };
  "secrets.import_key": { kind: "mutation"; confirm: "none"; params: Recovery; result: Done; error: SecretsError };
  "secrets.list": { kind: "query"; confirm: "none"; params: Empty; result: Array<SecretInfo>; error: SecretsError };
  "secrets.mask": { kind: "query"; confirm: "none"; params: MaskText; result: MaskedText; error: SecretsError };
  "secrets.reset": { kind: "mutation"; confirm: "always"; params: Empty; result: Done; error: SecretsError };
  "secrets.set": { kind: "mutation"; confirm: "none"; params: SetSecret; result: Done; error: SecretsError };
  "secrets.status": { kind: "query"; confirm: "none"; params: Empty; result: PublicKeyStatus; error: SecretsError };
  "system.doctor": { kind: "query"; confirm: "none"; params: DoctorQuery; result: DoctorReport; error: SystemError };
  "system.info": { kind: "query"; confirm: "none"; params: PingParams; result: DaemonInfo; error: SystemError };
  "system.performance": { kind: "query"; confirm: "none"; params: PingParams; result: DaemonPerformance; error: SystemError };
  "system.ping": { kind: "query"; confirm: "none"; params: PingParams; result: Pong; error: SystemError };
  "system.refresh_env": { kind: "mutation"; confirm: "none"; params: PingParams; result: RefreshEnvResult; error: SystemError };
  "terminal.attach": { kind: "stream"; confirm: "none"; params: AttachSession; result: TerminalAttached; error: TerminalError };
  "terminal.close": { kind: "mutation"; confirm: "always"; params: CloseSession; result: Done; error: TerminalError };
  "terminal.create": { kind: "mutation"; confirm: "none"; params: CreateSession; result: TerminalSession; error: TerminalError };
  "terminal.current_directory": { kind: "query"; confirm: "none"; params: SessionDirectory; result: CurrentDirectory; error: TerminalError };
  "terminal.list": { kind: "query"; confirm: "none"; params: ListSessions; result: SessionList; error: TerminalError };
  "terminal.profiles": { kind: "query"; confirm: "none"; params: PingParams; result: TerminalProfiles; error: TerminalError };
  "terminal.rename": { kind: "mutation"; confirm: "none"; params: RenameSession; result: Done; error: TerminalError };
  "terminal.resize": { kind: "mutation"; confirm: "none"; params: ResizeStream; result: Done; error: TerminalError };
  "terminal.set_project": { kind: "mutation"; confirm: "none"; params: SetSessionProject; result: Done; error: TerminalError };
  "terminal.wait_input": { kind: "query"; confirm: "none"; params: WaitTerminalInput; result: TerminalInputDrained; error: TerminalError };
  "terminal.zellij_list": { kind: "query"; confirm: "none"; params: PingParams; result: ZellijSessions; error: TerminalError };
  "tools.diagnostics": { kind: "query"; confirm: "none"; params: ToolsEmpty; result: ToolsDiagnosticsInfo; error: ToolsError };
  "tools.install_command": { kind: "query"; confirm: "none"; params: CheckRef; result: InstallPlan; error: ToolsError };
  "tools.support_bundle": { kind: "mutation"; confirm: "none"; params: ToolsEmpty; result: SupportBundle; error: ToolsError };
  "webhooks.fixture_save": { kind: "mutation"; confirm: "none"; params: WebhookSaveFixture; result: WebhookFixture; error: WebhooksError };
  "webhooks.history": { kind: "query"; confirm: "none"; params: WebhookHistoryQuery; result: WebhookReceivedPage; error: WebhooksError };
  "webhooks.history_get": { kind: "query"; confirm: "none"; params: WebhookReceivedId; result: WebhookReceivedDetail; error: WebhooksError };
  "webhooks.listeners": { kind: "query"; confirm: "none"; params: WebhookEmpty; result: WebhookListenerList; error: WebhooksError };
  "webhooks.rule_delete": { kind: "mutation"; confirm: "always"; params: WebhookRuleRef; result: Done; error: WebhooksError };
  "webhooks.rule_upsert": { kind: "mutation"; confirm: "none"; params: WebhookUpsertRule; result: ResponseRule; error: WebhooksError };
  "webhooks.rules": { kind: "query"; confirm: "none"; params: WebhookListenerId; result: WebhookRuleList; error: WebhooksError };
  "webhooks.start": { kind: "mutation"; confirm: "none"; params: WebhookStartListener; result: WebhookListener; error: WebhooksError };
  "webhooks.stop": { kind: "mutation"; confirm: "none"; params: WebhookListenerId; result: Done; error: WebhooksError };
  "workflows.automation_preview": { kind: "query"; confirm: "none"; params: AutomationRequest; result: AutomationPreview; error: WorkflowError };
  "workflows.automation_status": { kind: "query"; confirm: "none"; params: AutomationStatusQuery; result: AutomationStatus; error: WorkflowError };
  "workflows.cancel": { kind: "mutation"; confirm: "always"; params: ControlWorkflow; result: WorkflowRun; error: WorkflowError };
  "workflows.confirm": { kind: "mutation"; confirm: "always"; params: ConfirmWorkflow; result: WorkflowRun; error: WorkflowError };
  "workflows.definition": { kind: "query"; confirm: "none"; params: WorkflowKey; result: WorkflowDefinition; error: WorkflowError };
  "workflows.grant": { kind: "mutation"; confirm: "always"; params: AutomationApproval; result: AutomationGrant; error: WorkflowError };
  "workflows.grants": { kind: "query"; confirm: "none"; params: AutomationQuery; result: AutomationList; error: WorkflowError };
  "workflows.list": { kind: "query"; confirm: "none"; params: WorkflowQuery; result: WorkflowList; error: WorkflowError };
  "workflows.pause": { kind: "mutation"; confirm: "always"; params: ControlWorkflow; result: WorkflowRun; error: WorkflowError };
  "workflows.preview": { kind: "query"; confirm: "none"; params: WorkflowKey; result: WorkflowPreview; error: WorkflowError };
  "workflows.resume": { kind: "mutation"; confirm: "always"; params: ControlWorkflow; result: WorkflowRun; error: WorkflowError };
  "workflows.revision": { kind: "query"; confirm: "none"; params: WorkflowRevision; result: WorkflowDefinition; error: WorkflowError };
  "workflows.revoke": { kind: "mutation"; confirm: "always"; params: RevokeAutomation; result: AutomationGrant; error: WorkflowError };
  "workflows.run": { kind: "query"; confirm: "none"; params: WorkflowKey; result: WorkflowRun; error: WorkflowError };
  "workflows.save": { kind: "mutation"; confirm: "always"; params: WorkflowDefinition; result: WorkflowDefinition; error: WorkflowError };
  "workflows.start": { kind: "mutation"; confirm: "always"; params: StartWorkflow; result: WorkflowRun; error: WorkflowError };
  "workspaces.list": { kind: "query"; confirm: "none"; params: ListProjects; result: WorkspaceList; error: WorkspaceError };
  "workspaces.prepare": { kind: "mutation"; confirm: "always"; params: WorkspaceAction; result: WorkspaceStatus; error: WorkspaceError };
  "workspaces.remove": { kind: "mutation"; confirm: "always"; params: WorkspaceDelete; result: Done; error: WorkspaceError };
  "workspaces.save": { kind: "mutation"; confirm: "always"; params: WorkspaceDraft; result: Workspace; error: WorkspaceError };
  "workspaces.status": { kind: "query"; confirm: "none"; params: WorkspaceKey; result: WorkspaceStatus; error: WorkspaceError };
}

export interface Topics {
  "activity.changed": ActivityChanged;
  "activity.status_changed": ActivityStatus;
  "agents.attention": AgentsAttention;
  "agents.bundles_changed": Done;
  "agents.changed": AgentsChanged;
  "agents.history_deleted": DeletedIds;
  "agents.pins_changed": Done;
  "agents.timeline_changed": TimelineChanged;
  "api.collections_changed": CollectionsChange;
  "connections.changed": ConnectionChange;
  "deps.audit_changed": AuditProgress;
  "documents.changed": DocumentChanged;
  "documents.lease_lost": LeaseLost;
  "documents.moved": DocumentMoved;
  "git.changed": GitChanged;
  "git.operation_changed": GitOperation;
  "lsp.restarted": Restarted;
  "notes.changed": NotesChanged;
  "notes.rename_incomplete": RenameIncomplete;
  "notes.rewrite_request": RewriteRequest;
  "notify.raised": Notification;
  "observe.problems.changed": ProblemsChange;
  "projects.changed": ProjectsChanged;
  "runtime.changed": RuntimeChange;
  "search.changed": SearchChanged;
  "terminal.changed": TerminalChanged;
  "webhooks.received": WebhookReceived;
  "workflows.changed": WorkflowChanged;
  "workspaces.changed": WorkspaceChanged;
}

export const METHOD_INFO = {
  "activity.day": { kind: "query", confirm: "none" },
  "activity.export": { kind: "mutation", confirm: "none" },
  "activity.ingest": { kind: "mutation", confirm: "none" },
  "activity.range": { kind: "query", confirm: "none" },
  "activity.rules": { kind: "query", confirm: "none" },
  "activity.set_rules": { kind: "mutation", confirm: "none" },
  "activity.status": { kind: "query", confirm: "none" },
  "agents.attach": { kind: "mutation", confirm: "none" },
  "agents.attachment": { kind: "query", confirm: "none" },
  "agents.attachment_remove": { kind: "mutation", confirm: "none" },
  "agents.attachments": { kind: "query", confirm: "none" },
  "agents.attention": { kind: "query", confirm: "none" },
  "agents.bundle": { kind: "query", confirm: "none" },
  "agents.bundles": { kind: "query", confirm: "none" },
  "agents.capabilities": { kind: "query", confirm: "none" },
  "agents.change_pin": { kind: "mutation", confirm: "none" },
  "agents.changes": { kind: "query", confirm: "none" },
  "agents.child_result": { kind: "query", confirm: "none" },
  "agents.children": { kind: "query", confirm: "none" },
  "agents.cleanup": { kind: "mutation", confirm: "always" },
  "agents.cleanup_candidates": { kind: "query", confirm: "none" },
  "agents.close": { kind: "mutation", confirm: "always" },
  "agents.commits": { kind: "query", confirm: "none" },
  "agents.compact": { kind: "mutation", confirm: "none" },
  "agents.compare": { kind: "query", confirm: "none" },
  "agents.configure": { kind: "mutation", confirm: "none" },
  "agents.conversation": { kind: "query", confirm: "none" },
  "agents.create": { kind: "mutation", confirm: "none" },
  "agents.criteria": { kind: "query", confirm: "none" },
  "agents.delegation": { kind: "query", confirm: "none" },
  "agents.delete_bundle": { kind: "mutation", confirm: "always" },
  "agents.deleted": { kind: "query", confirm: "none" },
  "agents.discard": { kind: "mutation", confirm: "always" },
  "agents.discard_check": { kind: "query", confirm: "none" },
  "agents.event": { kind: "mutation", confirm: "none" },
  "agents.folder_workers": { kind: "query", confirm: "none" },
  "agents.get": { kind: "query", confirm: "none" },
  "agents.git_stats": { kind: "query", confirm: "none" },
  "agents.handover_changes": { kind: "query", confirm: "none" },
  "agents.history": { kind: "query", confirm: "none" },
  "agents.history_delete": { kind: "mutation", confirm: "always" },
  "agents.history_keep": { kind: "query", confirm: "none" },
  "agents.history_keep_set": { kind: "mutation", confirm: "always" },
  "agents.import_candidates": { kind: "query", confirm: "none" },
  "agents.import_session": { kind: "mutation", confirm: "none" },
  "agents.interrupt": { kind: "mutation", confirm: "none" },
  "agents.link_task": { kind: "mutation", confirm: "none" },
  "agents.list": { kind: "query", confirm: "none" },
  "agents.mark_read": { kind: "mutation", confirm: "none" },
  "agents.merge": { kind: "mutation", confirm: "always" },
  "agents.news_taken": { kind: "mutation", confirm: "none" },
  "agents.outline": { kind: "query", confirm: "none" },
  "agents.past": { kind: "query", confirm: "none" },
  "agents.patch": { kind: "query", confirm: "none" },
  "agents.pin_detail": { kind: "query", confirm: "none" },
  "agents.pins": { kind: "query", confirm: "none" },
  "agents.plan": { kind: "query", confirm: "none" },
  "agents.pr": { kind: "mutation", confirm: "always" },
  "agents.preset_delete": { kind: "mutation", confirm: "reversible" },
  "agents.preset_save": { kind: "mutation", confirm: "none" },
  "agents.presets": { kind: "query", confirm: "none" },
  "agents.profiles": { kind: "query", confirm: "none" },
  "agents.queue": { kind: "mutation", confirm: "none" },
  "agents.rebase": { kind: "mutation", confirm: "none" },
  "agents.rebase_abort": { kind: "mutation", confirm: "none" },
  "agents.rebase_status": { kind: "query", confirm: "none" },
  "agents.recover_conversation": { kind: "mutation", confirm: "none" },
  "agents.reopen": { kind: "mutation", confirm: "none" },
  "agents.resources": { kind: "query", confirm: "none" },
  "agents.respond": { kind: "mutation", confirm: "none" },
  "agents.resume": { kind: "mutation", confirm: "none" },
  "agents.review": { kind: "mutation", confirm: "none" },
  "agents.save_bundle": { kind: "mutation", confirm: "none" },
  "agents.send": { kind: "mutation", confirm: "none" },
  "agents.set_criteria": { kind: "mutation", confirm: "none" },
  "agents.set_delegation": { kind: "mutation", confirm: "none" },
  "agents.set_plan": { kind: "mutation", confirm: "none" },
  "agents.set_title": { kind: "mutation", confirm: "none" },
  "agents.snooze": { kind: "mutation", confirm: "none" },
  "agents.start": { kind: "mutation", confirm: "none" },
  "agents.started": { kind: "query", confirm: "none" },
  "agents.submit": { kind: "mutation", confirm: "none" },
  "agents.task_links": { kind: "query", confirm: "none" },
  "agents.terminal_plan": { kind: "query", confirm: "none" },
  "agents.test": { kind: "mutation", confirm: "none" },
  "agents.timeline": { kind: "query", confirm: "none" },
  "agents.to_terminal": { kind: "mutation", confirm: "none" },
  "agents.turn_changes": { kind: "query", confirm: "none" },
  "agents.usage": { kind: "query", confirm: "none" },
  "api.collection_delete": { kind: "mutation", confirm: "always" },
  "api.collection_read": { kind: "query", confirm: "none" },
  "api.collection_review": { kind: "mutation", confirm: "none" },
  "api.collection_write": { kind: "mutation", confirm: "none" },
  "api.collections": { kind: "query", confirm: "none" },
  "api.cookies": { kind: "query", confirm: "none" },
  "api.cookies_clear": { kind: "mutation", confirm: "always" },
  "api.grpc_call": { kind: "stream", confirm: "none" },
  "api.grpc_describe": { kind: "query", confirm: "none" },
  "api.history": { kind: "query", confirm: "none" },
  "api.history_get": { kind: "query", confirm: "none" },
  "api.mcp_apps_connect": { kind: "stream", confirm: "none" },
  "api.mcp_connect": { kind: "stream", confirm: "none" },
  "api.send": { kind: "stream", confirm: "none" },
  "api.sse_open": { kind: "stream", confirm: "none" },
  "api.ws_open": { kind: "stream", confirm: "none" },
  "connections.cancel": { kind: "mutation", confirm: "always" },
  "connections.fetch": { kind: "mutation", confirm: "always" },
  "connections.history": { kind: "query", confirm: "none" },
  "connections.list": { kind: "query", confirm: "none" },
  "connections.preview": { kind: "query", confirm: "none" },
  "connections.probe": { kind: "mutation", confirm: "always" },
  "connections.remote": { kind: "query", confirm: "none" },
  "connections.remove": { kind: "mutation", confirm: "always" },
  "connections.replay": { kind: "query", confirm: "none" },
  "connections.save": { kind: "mutation", confirm: "always" },
  "connections.send": { kind: "mutation", confirm: "always" },
  "connections.task": { kind: "query", confirm: "none" },
  "debug.echo": { kind: "stream", confirm: "none" },
  "deps.audit": { kind: "mutation", confirm: "none" },
  "deps.audit_status": { kind: "query", confirm: "none" },
  "deps.list": { kind: "query", confirm: "none" },
  "documents.claim": { kind: "mutation", confirm: "none" },
  "documents.journal": { kind: "mutation", confirm: "none" },
  "documents.journal_drop": { kind: "mutation", confirm: "none" },
  "documents.journal_read": { kind: "query", confirm: "none" },
  "documents.read": { kind: "query", confirm: "none" },
  "documents.release": { kind: "mutation", confirm: "none" },
  "documents.rename": { kind: "mutation", confirm: "none" },
  "documents.renew": { kind: "mutation", confirm: "none" },
  "documents.save": { kind: "mutation", confirm: "none" },
  "documents.take": { kind: "mutation", confirm: "none" },
  "files.create": { kind: "mutation", confirm: "none" },
  "files.delete": { kind: "mutation", confirm: "always" },
  "files.external_editor": { kind: "mutation", confirm: "none" },
  "files.preview": { kind: "query", confirm: "none" },
  "files.stat": { kind: "query", confirm: "none" },
  "files.tree": { kind: "query", confirm: "none" },
  "folders.changes": { kind: "query", confirm: "none" },
  "folders.find": { kind: "query", confirm: "none" },
  "folders.open": { kind: "query", confirm: "none" },
  "folders.patch": { kind: "query", confirm: "none" },
  "folders.read": { kind: "query", confirm: "none" },
  "folders.tree": { kind: "query", confirm: "none" },
  "git.blame": { kind: "query", confirm: "none" },
  "git.branch_delete": { kind: "mutation", confirm: "always" },
  "git.branches": { kind: "query", confirm: "none" },
  "git.checkout": { kind: "mutation", confirm: "none" },
  "git.cleanup": { kind: "mutation", confirm: "always" },
  "git.cleanup_candidates": { kind: "query", confirm: "none" },
  "git.commit": { kind: "mutation", confirm: "none" },
  "git.conflict_apply": { kind: "mutation", confirm: "reversible" },
  "git.conflict_preview": { kind: "query", confirm: "none" },
  "git.conflicts": { kind: "query", confirm: "none" },
  "git.diff": { kind: "query", confirm: "none" },
  "git.discard": { kind: "mutation", confirm: "always" },
  "git.fetch": { kind: "mutation", confirm: "none" },
  "git.log": { kind: "query", confirm: "none" },
  "git.operation_cancel": { kind: "mutation", confirm: "none" },
  "git.operation_status": { kind: "query", confirm: "none" },
  "git.overview": { kind: "query", confirm: "none" },
  "git.pull": { kind: "mutation", confirm: "always" },
  "git.push": { kind: "mutation", confirm: "always" },
  "git.stage": { kind: "mutation", confirm: "reversible" },
  "git.stash": { kind: "mutation", confirm: "none" },
  "git.stash_drop": { kind: "mutation", confirm: "always" },
  "git.stash_list": { kind: "query", confirm: "none" },
  "git.status": { kind: "query", confirm: "none" },
  "git.unstage": { kind: "mutation", confirm: "reversible" },
  "git.worktrees": { kind: "query", confirm: "none" },
  "logs.open": { kind: "stream", confirm: "none" },
  "logs.quote": { kind: "query", confirm: "none" },
  "logs.search": { kind: "query", confirm: "none" },
  "lsp.install": { kind: "mutation", confirm: "none" },
  "lsp.open": { kind: "stream", confirm: "none" },
  "lsp.restart": { kind: "mutation", confirm: "none" },
  "lsp.semantic": { kind: "query", confirm: "none" },
  "lsp.servers": { kind: "query", confirm: "none" },
  "notes.append": { kind: "mutation", confirm: "none" },
  "notes.append_response": { kind: "mutation", confirm: "none" },
  "notes.attach": { kind: "mutation", confirm: "none" },
  "notes.backlinks": { kind: "query", confirm: "none" },
  "notes.capture_status": { kind: "query", confirm: "none" },
  "notes.create": { kind: "mutation", confirm: "none" },
  "notes.daily": { kind: "mutation", confirm: "none" },
  "notes.database_create": { kind: "mutation", confirm: "none" },
  "notes.database_update": { kind: "mutation", confirm: "none" },
  "notes.database_view": { kind: "query", confirm: "none" },
  "notes.delete": { kind: "mutation", confirm: "reversible" },
  "notes.images_current": { kind: "query", confirm: "none" },
  "notes.insert": { kind: "mutation", confirm: "none" },
  "notes.insert_preview": { kind: "query", confirm: "none" },
  "notes.insert_summary": { kind: "mutation", confirm: "none" },
  "notes.read": { kind: "query", confirm: "none" },
  "notes.rename": { kind: "mutation", confirm: "none" },
  "notes.rename_status": { kind: "query", confirm: "none" },
  "notes.render": { kind: "query", confirm: "none" },
  "notes.resolve": { kind: "query", confirm: "none" },
  "notes.restore": { kind: "mutation", confirm: "none" },
  "notes.rewrite_reply": { kind: "mutation", confirm: "none" },
  "notes.row": { kind: "query", confirm: "none" },
  "notes.row_attach": { kind: "mutation", confirm: "none" },
  "notes.row_create": { kind: "mutation", confirm: "none" },
  "notes.row_preview": { kind: "query", confirm: "none" },
  "notes.row_update": { kind: "mutation", confirm: "none" },
  "notes.select_response_target": { kind: "mutation", confirm: "none" },
  "notes.tags": { kind: "query", confirm: "none" },
  "notes.templates": { kind: "query", confirm: "none" },
  "notes.tree": { kind: "query", confirm: "none" },
  "notes.with_tag": { kind: "query", confirm: "none" },
  "observe.kill": { kind: "mutation", confirm: "always" },
  "observe.port_list": { kind: "query", confirm: "none" },
  "observe.problems": { kind: "query", confirm: "none" },
  "observe.processes": { kind: "query", confirm: "none" },
  "observe.resolve_location": { kind: "query", confirm: "none" },
  "observe.system": { kind: "query", confirm: "none" },
  "observe.task_resources": { kind: "query", confirm: "none" },
  "observe.termination_status": { kind: "query", confirm: "none" },
  "observe.units": { kind: "query", confirm: "none" },
  "projects.activity_profiles": { kind: "query", confirm: "none" },
  "projects.add": { kind: "mutation", confirm: "none" },
  "projects.clone": { kind: "mutation", confirm: "none" },
  "projects.config": { kind: "query", confirm: "none" },
  "projects.launch": { kind: "mutation", confirm: "none" },
  "projects.list": { kind: "query", confirm: "none" },
  "projects.prompts": { kind: "query", confirm: "none" },
  "projects.remove": { kind: "mutation", confirm: "always" },
  "projects.scan": { kind: "query", confirm: "none" },
  "projects.set_activity_aliases": { kind: "mutation", confirm: "none" },
  "projects.set_favorite": { kind: "mutation", confirm: "none" },
  "projects.summary": { kind: "query", confirm: "none" },
  "projects.trust_approve": { kind: "mutation", confirm: "none" },
  "projects.trust_preview": { kind: "query", confirm: "none" },
  "runtime.container_action": { kind: "mutation", confirm: "reversible" },
  "runtime.containers": { kind: "query", confirm: "none" },
  "runtime.define": { kind: "mutation", confirm: "none" },
  "runtime.detect": { kind: "query", confirm: "none" },
  "runtime.evidence": { kind: "query", confirm: "none" },
  "runtime.exited": { kind: "mutation", confirm: "always" },
  "runtime.get": { kind: "query", confirm: "none" },
  "runtime.lineage": { kind: "query", confirm: "none" },
  "runtime.list": { kind: "query", confirm: "none" },
  "runtime.overview": { kind: "query", confirm: "none" },
  "runtime.pending_schedule_notices": { kind: "query", confirm: "none" },
  "runtime.recheck": { kind: "mutation", confirm: "always" },
  "runtime.resolve_folder": { kind: "query", confirm: "none" },
  "runtime.restart": { kind: "mutation", confirm: "none" },
  "runtime.runs": { kind: "query", confirm: "none" },
  "runtime.schedule_preview": { kind: "query", confirm: "none" },
  "runtime.schedule_use": { kind: "mutation", confirm: "none" },
  "runtime.schedules": { kind: "query", confirm: "none" },
  "runtime.start": { kind: "mutation", confirm: "none" },
  "runtime.stop": { kind: "mutation", confirm: "reversible" },
  "runtime.summary": { kind: "query", confirm: "none" },
  "runtime.undefine": { kind: "mutation", confirm: "always" },
  "runtime.undo_stop": { kind: "mutation", confirm: "none" },
  "search.notes": { kind: "query", confirm: "none" },
  "search.query": { kind: "stream", confirm: "none" },
  "search.save": { kind: "mutation", confirm: "none" },
  "search.saved": { kind: "query", confirm: "none" },
  "search.unsave": { kind: "mutation", confirm: "reversible" },
  "secrets.delete": { kind: "mutation", confirm: "always" },
  "secrets.export_key": { kind: "query", confirm: "none" },
  "secrets.import_key": { kind: "mutation", confirm: "none" },
  "secrets.list": { kind: "query", confirm: "none" },
  "secrets.mask": { kind: "query", confirm: "none" },
  "secrets.reset": { kind: "mutation", confirm: "always" },
  "secrets.set": { kind: "mutation", confirm: "none" },
  "secrets.status": { kind: "query", confirm: "none" },
  "system.doctor": { kind: "query", confirm: "none" },
  "system.info": { kind: "query", confirm: "none" },
  "system.performance": { kind: "query", confirm: "none" },
  "system.ping": { kind: "query", confirm: "none" },
  "system.refresh_env": { kind: "mutation", confirm: "none" },
  "terminal.attach": { kind: "stream", confirm: "none" },
  "terminal.close": { kind: "mutation", confirm: "always" },
  "terminal.create": { kind: "mutation", confirm: "none" },
  "terminal.current_directory": { kind: "query", confirm: "none" },
  "terminal.list": { kind: "query", confirm: "none" },
  "terminal.profiles": { kind: "query", confirm: "none" },
  "terminal.rename": { kind: "mutation", confirm: "none" },
  "terminal.resize": { kind: "mutation", confirm: "none" },
  "terminal.set_project": { kind: "mutation", confirm: "none" },
  "terminal.wait_input": { kind: "query", confirm: "none" },
  "terminal.zellij_list": { kind: "query", confirm: "none" },
  "tools.diagnostics": { kind: "query", confirm: "none" },
  "tools.install_command": { kind: "query", confirm: "none" },
  "tools.support_bundle": { kind: "mutation", confirm: "none" },
  "webhooks.fixture_save": { kind: "mutation", confirm: "none" },
  "webhooks.history": { kind: "query", confirm: "none" },
  "webhooks.history_get": { kind: "query", confirm: "none" },
  "webhooks.listeners": { kind: "query", confirm: "none" },
  "webhooks.rule_delete": { kind: "mutation", confirm: "always" },
  "webhooks.rule_upsert": { kind: "mutation", confirm: "none" },
  "webhooks.rules": { kind: "query", confirm: "none" },
  "webhooks.start": { kind: "mutation", confirm: "none" },
  "webhooks.stop": { kind: "mutation", confirm: "none" },
  "workflows.automation_preview": { kind: "query", confirm: "none" },
  "workflows.automation_status": { kind: "query", confirm: "none" },
  "workflows.cancel": { kind: "mutation", confirm: "always" },
  "workflows.confirm": { kind: "mutation", confirm: "always" },
  "workflows.definition": { kind: "query", confirm: "none" },
  "workflows.grant": { kind: "mutation", confirm: "always" },
  "workflows.grants": { kind: "query", confirm: "none" },
  "workflows.list": { kind: "query", confirm: "none" },
  "workflows.pause": { kind: "mutation", confirm: "always" },
  "workflows.preview": { kind: "query", confirm: "none" },
  "workflows.resume": { kind: "mutation", confirm: "always" },
  "workflows.revision": { kind: "query", confirm: "none" },
  "workflows.revoke": { kind: "mutation", confirm: "always" },
  "workflows.run": { kind: "query", confirm: "none" },
  "workflows.save": { kind: "mutation", confirm: "always" },
  "workflows.start": { kind: "mutation", confirm: "always" },
  "workspaces.list": { kind: "query", confirm: "none" },
  "workspaces.prepare": { kind: "mutation", confirm: "always" },
  "workspaces.remove": { kind: "mutation", confirm: "always" },
  "workspaces.save": { kind: "mutation", confirm: "always" },
  "workspaces.status": { kind: "query", confirm: "none" },
} as const;

export const RPC_ERROR_CODES = [
  "activity.config_invalid",
  "activity.config_unavailable",
  "activity.invalid_input",
  "activity.invalid_range",
  "activity.invalid_rules",
  "agents.answer_invalid",
  "agents.awaiting_input",
  "agents.bad_state",
  "agents.base_dirty",
  "agents.base_not_checked_out",
  "agents.branch_exists",
  "agents.chat_changed",
  "agents.chat_off",
  "agents.chat_open",
  "agents.chat_settings_path",
  "agents.chat_task",
  "agents.chat_tool_changed",
  "agents.chat_unreadable",
  "agents.chat_unsupported",
  "agents.children_changed",
  "agents.claude_conversation_unavailable",
  "agents.close_unavailable",
  "agents.command_unknown",
  "agents.compact_unavailable",
  "agents.confirm_alone",
  "agents.confirm_folder_settings",
  "agents.conflict",
  "agents.control_characters",
  "agents.conversation_held",
  "agents.copy_failed",
  "agents.delegation_changed",
  "agents.delegation_child",
  "agents.delegation_empty",
  "agents.delegation_step",
  "agents.delegation_unavailable",
  "agents.delivery_unknown",
  "agents.discard_snapshot_unavailable",
  "agents.exit_command_blocked",
  "agents.first_instruction_command",
  "agents.folder_in_use",
  "agents.folder_invalid",
  "agents.folder_private",
  "agents.folder_shared",
  "agents.folder_trust",
  "agents.folder_use_unknown",
  "agents.gh_missing",
  "agents.handover_blocked",
  "agents.hooks_folder_exists",
  "agents.image_missing",
  "agents.image_offset",
  "agents.image_refused",
  "agents.images_unsupported",
  "agents.import_refused",
  "agents.input_too_large",
  "agents.instruction_changed",
  "agents.instruction_reused",
  "agents.invalid_input",
  "agents.list_changed",
  "agents.move_refused",
  "agents.no_base_branch",
  "agents.not_chat",
  "agents.not_found",
  "agents.not_in_project",
  "agents.not_repo",
  "agents.old_process",
  "agents.operation_in_progress",
  "agents.pair_invalid",
  "agents.pane_capture_unavailable",
  "agents.past_unavailable",
  "agents.pin_limit",
  "agents.pr_title_too_long",
  "agents.preset_changed",
  "agents.preset_limit",
  "agents.preset_name_taken",
  "agents.profile_not_found",
  "agents.project_not_found",
  "agents.project_trust_required",
  "agents.prompt_option",
  "agents.request_changed",
  "agents.request_closed",
  "agents.request_reused",
  "agents.resume_unavailable",
  "agents.review_unavailable",
  "agents.seats_full",
  "agents.secrets_locked",
  "agents.session_metadata",
  "agents.session_missing",
  "agents.setting_unknown",
  "agents.setting_widens",
  "agents.settings_changed",
  "agents.slug_exhausted",
  "agents.squash_message_too_long",
  "agents.state_changed",
  "agents.steer_unavailable",
  "agents.task_deleted",
  "agents.teardown_command_invalid",
  "agents.teardown_command_too_long",
  "agents.teardown_failed",
  "agents.text_may_be_command",
  "agents.title_changed",
  "agents.title_invalid",
  "agents.tool_missing",
  "agents.tool_running",
  "agents.tool_starting",
  "agents.tool_unavailable",
  "agents.turn_over",
  "agents.turn_running",
  "agents.unmerged_commits",
  "agents.unsafe_worktree",
  "agents.work_running",
  "agents.worktree_add_partial",
  "agents.worktree_changes_hidden",
  "agents.worktree_dirty",
  "agents.worktree_gone",
  "agents.worktree_has_submodules",
  "api.collection_conflict",
  "api.collection_not_found",
  "api.collection_path_invalid",
  "api.collection_too_large",
  "api.file_missing",
  "api.grpc",
  "api.history_not_found",
  "api.invalid_body",
  "api.invalid_cookie",
  "api.invalid_header",
  "api.invalid_input",
  "api.invalid_method",
  "api.invalid_url",
  "api.mcp",
  "api.network",
  "api.oauth_failed",
  "api.project_not_found",
  "api.redaction_failed",
  "api.response_export_failed",
  "api.review_required",
  "api.secret_missing",
  "api.storage_sensitive_body",
  "api.stream_rejected",
  "api.stream_unsupported",
  "api.tls_invalid",
  "api.too_large",
  "api.too_many_streams",
  "api.variable_missing",
  "cancelled",
  "connections.refused",
  "daemon_restarting",
  "debug.unsupported",
  "deps.busy",
  "deps.invalid_project",
  "deps.job_not_found",
  "deps.limit_exceeded",
  "deps.malformed_lock",
  "deps.missing_manifest",
  "deps.no_lockfile",
  "deps.read_failed",
  "deps.unsafe_path",
  "deps.unsupported_lock",
  "documents.conflict",
  "documents.exists",
  "documents.invalid_input",
  "documents.lease_lost",
  "documents.not_empty",
  "documents.not_found",
  "documents.out_of_scope",
  "documents.stale_journal",
  "documents.too_large",
  "documents.unsupported",
  "files.editor_unavailable",
  "files.exists",
  "files.invalid_input",
  "files.limit_exceeded",
  "files.not_empty",
  "files.not_found",
  "files.out_of_scope",
  "files.state_changed",
  "folders.diff_not_text",
  "folders.diff_too_large",
  "folders.entry_not_found",
  "folders.git_failed",
  "folders.git_unsupported",
  "folders.gone",
  "folders.invalid_input",
  "folders.limit_exceeded",
  "folders.no_permission",
  "folders.not_found",
  "folders.not_repo",
  "folders.private",
  "folders.source_not_found",
  "folders.state_changed",
  "git.conflict_partial",
  "git.conflict_stale",
  "git.invalid_target",
  "git.source_busy",
  "git.source_failed",
  "git.source_invalid_input",
  "git.source_limit_exceeded",
  "git.source_timed_out",
  "git.state_changed",
  "git.unsafe_source",
  "hello_required",
  "internal",
  "invalid_params",
  "lsp.failed",
  "lsp.install_unavailable",
  "lsp.invalid_input",
  "lsp.lease_lost",
  "lsp.limit_exceeded",
  "lsp.missing_server",
  "lsp.outside_project",
  "lsp.project_not_found",
  "lsp.protocol",
  "lsp.stream_unavailable",
  "method_not_found",
  "not_found",
  "notes.already_row",
  "notes.append_operation_mismatch",
  "notes.append_uncertain",
  "notes.busy",
  "notes.conflict",
  "notes.definition_problem",
  "notes.disabled",
  "notes.exists",
  "notes.field_in_use",
  "notes.front_problem",
  "notes.id_taken",
  "notes.insert_has_secret",
  "notes.insert_target_changed",
  "notes.insert_title_has_secret",
  "notes.insert_vault_changed",
  "notes.invalid_image",
  "notes.invalid_input",
  "notes.invalid_name",
  "notes.invalid_template",
  "notes.invalid_value",
  "notes.link_scan_incomplete",
  "notes.not_found",
  "notes.not_writable",
  "notes.note_limit",
  "notes.open_unsaved",
  "notes.out_of_vault",
  "notes.response_target_changed",
  "notes.response_unavailable",
  "notes.row_has_values",
  "notes.row_problem",
  "notes.scanning",
  "notes.stale_cursor",
  "notes.state_changed",
  "notes.summary_broken",
  "notes.target_unsaved",
  "notes.through_link",
  "notes.too_large",
  "observe.file_outside_roots",
  "observe.invalid_cursor",
  "observe.invalid_input",
  "observe.invalid_regex",
  "observe.limit_exceeded",
  "observe.permission_denied",
  "observe.project_not_found",
  "observe.run_not_found",
  "observe.source_unavailable",
  "observe.source_without_project",
  "observe.state_changed",
  "observe.stream_unsupported",
  "projects.activity_aliases_changed",
  "projects.already_exists",
  "projects.clone_failed",
  "projects.clone_invalid_url",
  "projects.clone_target_exists",
  "projects.configuration_invalid",
  "projects.in_use",
  "projects.invalid_activity_aliases",
  "projects.launch_failed",
  "projects.launch_profile_not_found",
  "projects.launch_tool_missing",
  "projects.not_directory",
  "projects.not_found",
  "projects.path_invalid",
  "projects.prompt_invalid_encoding",
  "projects.prompt_limit_exceeded",
  "projects.trust_context_invalid",
  "projects.trust_preview_stale",
  "projects.trust_required",
  "projects.unsafe_prompt_path",
  "request_capacity",
  "result_unknown",
  "runtime.container_cancelled",
  "runtime.container_changed",
  "runtime.container_failed",
  "runtime.container_gone",
  "runtime.container_invalid_id",
  "runtime.container_invalid_output",
  "runtime.container_output_limit",
  "runtime.container_timeout",
  "runtime.container_unavailable",
  "runtime.def_invalid",
  "runtime.definition_changed",
  "runtime.definition_exists",
  "runtime.definition_limit",
  "runtime.dependency_failed",
  "runtime.detect_io",
  "runtime.detect_limit",
  "runtime.detect_parse",
  "runtime.folder_changed",
  "runtime.folder_invalid",
  "runtime.folder_private",
  "runtime.invalid_cursor",
  "runtime.not_ready",
  "runtime.outcome_unknown",
  "runtime.owner_conflict",
  "runtime.owner_required",
  "runtime.project_config_invalid",
  "runtime.project_not_found",
  "runtime.run_not_found",
  "runtime.run_unreadable",
  "runtime.schedule_changed",
  "runtime.schedule_too_large",
  "runtime.secret_missing",
  "runtime.state_changed",
  "runtime.windows_copy_busy",
  "runtime.windows_copy_unavailable",
  "search.disabled",
  "search.invalid_input",
  "search.invalid_regex",
  "search.not_found",
  "search.notes_disabled",
  "search.project_not_found",
  "search.stream_unsupported",
  "secrets.config_invalid",
  "secrets.invalid_input",
  "secrets.key_mismatch",
  "secrets.missing",
  "secrets.unavailable",
  "secrets_locked",
  "system.env_refresh_failed",
  "system.unavailable",
  "terminal.agent_owned",
  "terminal.command_invalid",
  "terminal.command_too_long",
  "terminal.cwd_invalid",
  "terminal.invalid_cursor",
  "terminal.invalid_size",
  "terminal.launch_owned",
  "terminal.list_changed",
  "terminal.not_found",
  "terminal.origin_unconfirmed",
  "terminal.project_not_found",
  "terminal.state_changed",
  "terminal.stream_unavailable",
  "terminal.title_too_long",
  "tools.invalid_input",
  "tools.support_failed",
  "tools.support_too_large",
  "webhooks.bind_failed",
  "webhooks.invalid_input",
  "webhooks.limit_reached",
  "webhooks.not_found",
  "webhooks.storage",
  "windows.config_invalid",
  "windows.observer_unavailable",
  "workflows.busy",
  "workflows.changed",
  "workflows.cycle",
  "workflows.invalid_input",
  "workflows.limit",
  "workflows.not_found",
  "workflows.not_ready",
  "workflows.sensitive",
  "workflows.unconfirmed",
  "workspaces.busy",
  "workspaces.changed",
  "workspaces.invalid_input",
  "workspaces.limit",
  "workspaces.not_found",
  "workspaces.not_ready",
  "workspaces.unsafe_member",
] as const;
export type RpcErrorCode = (typeof RPC_ERROR_CODES)[number];
