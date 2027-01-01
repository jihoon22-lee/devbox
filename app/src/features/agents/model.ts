import type { AttentionItem, Methods } from "../../rpc/gen/rpc";
import { shortFolder } from "../../shell/homePath";
import type { Scope } from "../projects/store";
import { hold } from "./chat/markdown/hold";
import { plainText } from "./chat/markdown/plain";
import { bucket } from "./inbox";

export type AgentTask = Methods["agents.get"]["result"] & { inbox?: AttentionItem };
export type ToolProfile = Methods["agents.profiles"]["result"]["items"][number];
const inProject = (location: AgentTask["location"]) => location === "project" || location === "worktree";
/** The project whose rules apply to the task. A folder task, linked or not, has none. */
export function ownerProject(task: Pick<AgentTask, "location" | "projectId">): string | undefined {
  return inProject(task.location) ? (task.projectId ?? undefined) : undefined;
}
/** The tool is talked to through a conversation, not through a terminal. */
export function isChat(task: AgentTask): boolean {
  return task.mode === "chat";
}
/** A conversation whose tool may be running. */
export function chatRuns(task: AgentTask): boolean {
  return isChat(task) && !!task.chat && task.chat.process !== "off";
}
/** The work folder of a task that runs in one; its folder question says more. */
export function ownWorktree(task: AgentTask): { workdir: string } | undefined {
  return task.location === "worktree" ? { workdir: task.workdir } : undefined;
}
/** A running time, in its two largest parts. */
export function elapsed(seconds: number) {
  const minutes = Math.floor(seconds / 60);
  const hours = Math.floor(minutes / 60);
  if (hours >= 24) return `${Math.floor(hours / 24)}일 ${hours % 24}시간`;
  if (hours > 0) return `${hours}시간 ${minutes % 60}분`;
  return minutes > 0 ? `${minutes}분` : `${seconds}초`;
}
/** The task list can arrive before the list of projects. */
export function unresolvedProjectName(listed: boolean) {
  return listed ? "프로젝트를 찾을 수 없음" : "프로젝트 이름 확인 전";
}
/** The name lists show a task under: its project, or a folder task's folder without one. */
export function taskPlace(
  task: Pick<AgentTask, "projectId" | "location" | "workdir">,
  projects: { id: string; name: string }[] | undefined,
  home?: string,
): string {
  const name = projects?.find((project) => project.id === task.projectId)?.name;
  if (name) return name;
  return inProject(task.location) ? unresolvedProjectName(!!projects) : shortFolder(task.workdir, home);
}
/** A folder task's folder, for where no project names it. */
export function taskFolder(task: AgentTask, home?: string) {
  return inProject(task.location) ? undefined : shortFolder(task.workdir, home);
}
const GROUPS = [
  { key: "attention", label: "답할 일" },
  { key: "result", label: "새 결과" },
  { key: "estimated", label: "입력 대기 추정" },
  { key: "failed", label: "실패" },
  { key: "review", label: "검토 대기" },
  { key: "running", label: "실행 중" },
  { key: "preparing", label: "준비 중" },
  { key: "idle", label: "다음 지시 대기" },
  { key: "snoozed", label: "미룬 작업" },
  { key: "closed", label: "닫힘(24시간)" },
] as const;
type GroupKey = (typeof GROUPS)[number]["key"];
export function groupByUrgency(tasks: AgentTask[], nowMs: number) {
  // Read each sort key once. Comparisons touch only these small records, never the RPC rows.
  const groups = new Map<GroupKey, { task: AgentTask; id: string; at: number }[]>();
  for (const task of tasks) {
    const updated = task.updatedMs;
    if (task.state === "closed" && nowMs - (task.closedMs ?? updated) >= 24 * 3600_000) continue;
    const key = bucket(task);
    const at = key === "snoozed" ? (task.inbox?.untilMs ?? 0) : (task.inbox?.atMs ?? task.attention?.atMs ?? updated);
    const row = { task, id: task.id, at };
    const rows = groups.get(key);
    if (rows) rows.push(row);
    else groups.set(key, [row]);
  }
  return GROUPS.flatMap((group) => {
    const rows = groups.get(group.key);
    if (!rows) return [];
    const order = group.key === "attention" || group.key === "snoozed" ? 1 : -1;
    rows.sort((a, b) => order * (a.at - b.at) || a.id.localeCompare(b.id));
    return [{ ...group, items: rows.map((row) => row.task) }];
  });
}
export type AgentStateFilter = "all" | Exclude<GroupKey, "preparing">;
/** "": everywhere. "current": the scope of the lists, whatever it is now. */
export type AgentPlace = "" | "current" | "unlinked" | `project:${string}`;
export interface AgentFilter {
  place: AgentPlace;
  profile: string;
  state: AgentStateFilter;
}
export const DEFAULT_AGENT_FILTER: AgentFilter = {
  place: "",
  profile: "",
  state: "all",
};
export const projectPlace = (id: string): AgentPlace => `project:${id}`;
/** The project of a chosen place, also of one that is gone. */
export const placeProject = (place: AgentPlace): string | undefined =>
  place.startsWith("project:") ? place.slice("project:".length) : undefined;
/** What a choice leaves now; undefined: everything. The scope "all" holds every task, so "current" is no choice there. */
export function chosenPlace(
  place: AgentPlace,
  scope: Scope,
): { kind: "project"; projectId: string } | { kind: "unlinked" } | undefined {
  if (place === "current") {
    if (scope.kind === "project") return { kind: "project", projectId: scope.id };
    return scope.kind === "unlinked" ? scope : undefined;
  }
  if (place === "unlinked") return { kind: "unlinked" };
  const projectId = placeProject(place);
  return projectId === undefined ? undefined : { kind: "project", projectId };
}
/** A link to a project is what places a task there, also a folder task's. */
export function inPlace(task: Pick<AgentTask, "projectId">, place: AgentPlace, scope: Scope): boolean {
  const chosen = chosenPlace(place, scope);
  if (!chosen) return true;
  return chosen.kind === "project" ? task.projectId === chosen.projectId : !task.projectId;
}
export function isAgentFilterActive(filter: AgentFilter, scope: Scope): boolean {
  return !!chosenPlace(filter.place, scope) || filter.profile !== "" || filter.state !== "all";
}
export function filterTasks(tasks: AgentTask[], filter: AgentFilter, scope: Scope): AgentTask[] {
  return tasks.filter((task) => {
    if (!inPlace(task, filter.place, scope)) return false;
    if (filter.profile && task.profile !== filter.profile) return false;
    const group = bucket(task);
    if (filter.state === "running") return group === "running" || group === "preparing";
    if (filter.state !== "all" && group !== filter.state) return false;
    return true;
  });
}
export function nextWaiting(groups: ReturnType<typeof groupByUrgency>, current?: string): string | undefined {
  const items = groups.find((g) => g.key === "attention")?.items ?? groups.find((g) => g.key === "result")?.items ?? [];
  return items[(items.findIndex((t) => t.id === current) + 1) % items.length]?.id;
}
export function attentionCount(tasks: AgentTask[]) {
  return tasks.filter((t) => {
    const group = bucket(t);
    return group === "attention" || group === "result" || (group === "failed" && t.inbox?.unread !== false);
  }).length;
}
/** A task that reports nothing: of omp, which has no hooks in a terminal, or an Antigravity one without a work
 * folder, since devbox keeps its hooks beside one. */
export function hookless(kind: ToolProfile["hooks"] | undefined, task: AgentTask) {
  return kind === "omp" || (kind === "antigravity" && task.worktreePath === null);
}
/** A task of a profile devbox connects to that reported no session in its first 90 seconds (for
 * Antigravity, in the 90 seconds after its first instruction was delivered), or a pi launch that
 * has not said in its first 90 seconds that it is ready. */
export function hookMissing(tasks: AgentTask[], profiles: ToolProfile[], nowMs: number) {
  const hooks = new Map(profiles.map((p) => [p.id, p.hooks]));
  // Only Claude reports a session before a prompt; the others report it with the first one.
  const reports = (t: AgentTask) => {
    const kind = hooks.get(t.profile);
    return kind === "claude" || (kind !== undefined && kind !== "none" && t.prompt.trim() !== "");
  };
  // pi has its session from the start, and says on every launch, prompt or not, that it is ready.
  // Antigravity gets no prompt argument: its first prompt is the one devbox sends once it shows its input box,
  // or without one the first instruction sent to the task.
  const instructed = (t: AgentTask) =>
    t.firstInstruction?.delivery === "delivered" ? t.firstInstruction.atMs : t.followUps[0]?.atMs;
  const silent = (t: AgentTask) => {
    const kind = hooks.get(t.profile);
    if (hookless(kind, t)) return false;
    if (kind === "pi") return t.startingSinceMs !== null && nowMs - t.startingSinceMs > 90_000;
    const since = kind === "antigravity" ? instructed(t) : reports(t) ? t.createdMs : undefined;
    return since !== undefined && !t.sessionId && nowMs - since > 90_000;
  };
  // A conversation connects no hooks.
  return tasks.some((t) => t.state === "running" && !isChat(t) && silent(t));
}
export function fillTemplate(body: string, vars: { title: string; branch: string; project: string }) {
  return body.replace(/\{\{(title|branch|project)\}\}/g, (_, key: keyof typeof vars) => vars[key]);
}
/** Every task branch lives under this prefix; cleanup only ever touches branches that do. */
export const BRANCH_PREFIX = "agent/";
const MAX_BRANCH_NAME = 40;
/** The part after `agent/` that the daemon makes from a title: ASCII only, empty when there is none. */
export function titleSlug(title: string) {
  return title
    .replace(/[^a-zA-Z0-9]+/g, "-")
    .toLowerCase()
    .replace(/^-/, "")
    .slice(0, MAX_BRANCH_NAME)
    .replace(/-$/, "");
}
/** Approximate only: the daemon reserves the branch and may add a collision suffix. */
export function previewBranch(title: string, nowMs: number) {
  return `${BRANCH_PREFIX}${titleSlug(title) || `task-${Math.floor(nowMs / 1000)}`}`;
}
/**
 * Why a branch name (the part after `agent/`) cannot be used, or null. This is the daemon's slug
 * rule (`plan::checked_slug`), which the daemon applies again: lowercase ASCII letters and digits
 * with single hyphens between them, up to 40 characters. It is a strict subset of what
 * `git check-ref-format` accepts, so anything that passes here is also a valid ref name.
 */
export function branchNameProblem(name: string) {
  if (!/^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(name))
    return "브랜치 이름에는 영문 소문자, 숫자, 하이픈(-)만 쓸 수 있습니다. 하이픈은 처음이나 끝에 쓸 수 없고 연달아 쓸 수도 없습니다. 이름을 고쳐 주세요.";
  if (name.length > MAX_BRANCH_NAME) return "브랜치 이름이 40자를 넘었습니다. 40자 이내로 줄여 주세요.";
  return null;
}
export const STATE_LABEL: Record<AgentTask["state"], string> = {
  preparing: "준비 중",
  running: "실행 중",
  waiting: "입력 대기",
  idle: "다음 지시 대기",
  failed: "실패",
  review: "검토 대기",
  closed: "닫힘",
};
/** Display label distinguishing a tool still waiting to receive its held first instruction from an active turn. */
export function stateLabel(state: AgentTask["state"], firstInstruction?: AgentTask["firstInstruction"]) {
  if (state === "running" && (firstInstruction?.delivery === "queued" || firstInstruction?.delivery === "pending")) {
    return "첫 지시 대기";
  }
  return STATE_LABEL[state];
}
/** The state mark's icon colour. Only a waiting task is in the warning colour; the state name stays in text colours. */
export const STATE_TONE: Record<AgentTask["state"], string> = {
  preparing: "var(--progress)",
  running: "var(--progress)",
  waiting: "var(--warn)",
  idle: "var(--fg-muted)",
  failed: "var(--danger)",
  review: "var(--ok)",
  closed: "var(--fg-muted)",
};
/**
 * What the daemon writes when it knows no more than the state (`crates/agents/src/events.rs:84-99`). Next to the state
 * name it only repeats it, so the row and the header leave it out. Notifications keep it as their body.
 */
const RESTATED: Partial<Record<AgentTask["state"], string>> = {
  idle: "다음 지시를 기다립니다",
  waiting: "입력을 기다립니다",
};
/** How the daemon ends a line it cut. */
const CUT = "… (생략)";
/** The first line of an answer without its marks. A cut may lie between two of them. */
function answerNote(message: string) {
  const cut = message.endsWith(CUT);
  const text = plainText(cut ? hold(message.slice(0, -CUT.length)) : message, message.length);
  return text ? text + (cut ? CUT : "") : message;
}
/** The task's attention message, or nothing when it only restates the state. */
export function attentionNote(task: AgentTask) {
  const { kind, message } = task.attention ?? {};
  if (!message || message === RESTATED[task.state]) return undefined;
  // Only this kind is an answer. In another one a command stands as it will run.
  return kind === "idle" ? answerNote(message) : message;
}
/** The tool's name from the profile list, or the task's profile id while the list is missing or lacks it. */
export function toolLabel(profiles: ToolProfile[] | undefined, profile: string) {
  return profiles?.find((p) => p.id === profile)?.label ?? profile;
}
/** The place [같은 지시로 새 작업] proposes: the task's own, except after a work folder that could not be made. */
export function repeatKind(task: Pick<AgentTask, "location" | "baseBranch" | "reason">): AgentTask["location"] {
  // Such a task says `project`, and so does a real project start with its base branch: only the reason differs.
  const reason = task.reason ?? "";
  const unprepared =
    ["branch_exists", "worktree_add_partial", "preparation_failed"].includes(reason) ||
    reason.startsWith("copy_failed:");
  return task.location === "project" && task.baseBranch && unprepared ? "worktree" : task.location;
}
export function failureLabel(reason: string | null, chat?: boolean) {
  if (chat && reason === "session_lost") return "답변 중에 도구가 종료되었습니다";
  if (chat && (reason === "start_failed" || reason === "open_failed")) return "대화를 시작하지 못했습니다";
  if (reason === "claude_conversation_missing") return "이 작업에서 재개할 Claude Code 대화 기록을 찾지 못했습니다.";
  if (reason === "session_lost") return "WSL이 멈춰 세션이 끊겼습니다";
  if (reason?.startsWith("killed:")) return "외부에서 종료됨(메모리 부족이나 다른 도구가 끝냈을 수 있습니다)";
  if (reason?.startsWith("exit:")) return `도구가 오류로 끝났습니다(종료 코드 ${reason.slice(5)})`;
  if (reason?.startsWith("setup:")) return "준비 명령이 실패했습니다";
  if (reason === "session_mismatch")
    return "도구가 이 작업의 대화가 아닌 다른 대화를 열었습니다. 이 작업은 처음 대화만 따르므로, 이어 가려면 [같은 지시로 새 작업]으로 다시 시작하세요.";
  if (reason?.startsWith("copy_failed:")) {
    const rest = reason.slice("copy_failed:".length);
    const sep = rest.indexOf(":");
    const kind = sep === -1 ? rest : rest.slice(0, sep);
    const rel = sep === -1 ? "" : rest.slice(sep + 1);
    const target = rel ? `(${rel})` : "";
    const detail =
      kind === "exists"
        ? `복사 대상${target}이 작업 폴더에 이미 있습니다.`
        : kind === "unsafe_path"
          ? `복사 경로${target}가 프로젝트 밖이거나 심볼릭 링크를 포함합니다.`
          : `설정된 파일${target}을 작업 폴더로 복사하지 못했습니다.`;
    return `[agent] copy 실패: ${detail} .devbox/devbox.toml의 [agent] copy 경로와 파일 권한을 확인한 뒤 다시 시작하세요.`;
  }
  return "에이전트 작업이 실패했습니다";
}
