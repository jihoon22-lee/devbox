import type { Methods } from "../../rpc/gen/rpc";
export const profiles: Methods["agents.profiles"]["result"]["items"] = [
  { id: "claude", label: "Claude Code", command: "claude", hooks: "claude", waitingPatterns: [], promptArg: null },
  { id: "codex", label: "Codex", command: "codex", hooks: "codex", waitingPatterns: [], promptArg: null },
];
export function task(
  id: string,
  state: Methods["agents.get"]["result"]["state"] = "running",
  updatedMs = 1,
): Methods["agents.get"]["result"] {
  return {
    id,
    projectId: "a",
    title: `작업 ${id}`,
    profile: "claude",
    baseBranch: "main",
    branch: `agent/${id}`,
    worktreePath: "/fixture/worktree",
    mode: "cli",
    location: "worktree",
    workdir: "/fixture/worktree",
    sessionId: "s",
    terminalId: "t",
    toolExited: false,
    state,
    reason: null,
    attention: null,
    port: 3000,
    prompt: "",
    followUps: [],
    tokens: null,
    tokensTruncated: false,
    activitySeq: 0,
    prUrl: null,
    closedHow: null,
    createdMs: updatedMs,
    updatedMs,
    closedMs: state === "closed" ? updatedMs : null,
    closedCommits: null,
    closedHeadOid: null,
    closedMergeOid: null,
    cleanupError: null,
    startingSinceMs: null,
  };
}

export function chatTask(id: string, state: Methods["agents.get"]["result"]["state"] = "idle") {
  return {
    ...task(id, state),
    mode: "chat" as const,
    sessionId: null,
    terminalId: null,
    chat: { generation: 1, process: "on" as const, waiting: 0, unknown: false },
  };
}

/** A tool that can hold a conversation and was seen to hold one. */
export function chatReady(
  over: Partial<Extract<Methods["agents.capabilities"]["result"], { state: "ready" }>> = {},
): Extract<Methods["agents.capabilities"]["result"], { state: "ready" }> {
  return {
    state: "ready",
    version: "0.180.0",
    worked: "0.180.0",
    steps: [],
    models: [],
    permissions: [],
    features: { steer: true, compact: true, slashText: false, work: true, images: false },
    support: [],
    ignored: [],
    ...over,
  };
}

/** A conversation at rest, its tool running. */
export function conversation(
  id: string,
  over: Partial<Methods["agents.conversation"]["result"]> = {},
): Methods["agents.conversation"]["result"] {
  const next = "withInstruction" as const;
  return {
    id,
    generation: 1,
    head: 1,
    process: "on",
    tool: "claude",
    turn: null,
    sending: null,
    stopping: null,
    interrupting: false,
    compacting: null,
    requests: [],
    queue: { paused: null, direct: null, items: [] },
    failure: null,
    chosen: {},
    reported: {},
    settingsVersion: 0,
    pending: [],
    carried: null,
    permissions: [],
    models: null,
    applies: { model: next, effort: next, permission: [], permissionDefault: next },
    features: { steer: false, compact: false, slashText: false, work: false, images: false },
    commands: null,
    context: null,
    tokens: null,
    work: null,
    folderSettings: null,
    permissionLockedBy: null,
    delegates: false,
    delegatedBy: null,
    ...over,
  };
}
