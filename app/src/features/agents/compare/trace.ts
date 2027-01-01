import type { RpcClient } from "../../../rpc/client";
import type { ChangeRange, TaskComparison } from "../../../rpc/gen/rpc";
import { shown } from "../chat/unseen";
import { MASK_BYTES } from "../limits";

export interface TraceIdentity {
  id: string;
  projectId: string | null;
  tool?: string;
  model?: string;
  generation?: number;
}
type Attribution = "ai" | "human" | "mixed" | "unknown";
export type Annotation = Exclude<Attribution, "ai">;
interface TraceOptions {
  when: Date;
  stamp: string;
  compact: boolean;
  annotations: ReadonlyMap<string, Annotation>;
}
type Lines = { start_line: number; end_line: number };
type Conversation = { url?: string; contributor: { type: Attribution }; ranges: Lines[] };

const identifier = (s: string) => /^[a-zA-Z0-9_][a-zA-Z0-9_.-]{0,127}$/.test(s);
const revision = (s?: string | null): s is string => !!s && /^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(s);
const modelName = (s?: string) => (s && s.split("/").every(identifier) && s.split("/").length <= 2 ? s : undefined);
function safePath(path: string) {
  if (
    !path ||
    path !== shown(path) ||
    path.includes("\\") ||
    path.includes(":") ||
    path.startsWith("~") ||
    path.split("/").some((part) => !part || part === "." || part === "..") ||
    /[\x00-\x1f\x7f-\x9f]/.test(path)
  )
    throw new Error("상대 경로를 확인할 수 없는 파일이 있습니다.");
  return path;
}
function lines(first: number, count: number): Lines {
  const end = first + count - 1;
  if (!Number.isSafeInteger(first) || first <= 0 || !Number.isSafeInteger(count) || count <= 0 || end > 0xffff_ffff)
    throw new Error("변경 구간을 확인할 수 없습니다.");
  return { start_line: first, end_line: end };
}

export const traceIndex = (task: TaskComparison, file: number, range: number) =>
  JSON.stringify([task.id, task.expect, file, range]);

export function attributed(range: ChangeRange): Attribution {
  return range.contribution === "ai" &&
    range.turn &&
    identifier(range.turn) &&
    range.generation != null &&
    Number.isSafeInteger(range.generation) &&
    range.generation > 0
    ? "ai"
    : "unknown";
}

export function asTrace(item: TaskComparison, identity: TraceIdentity, options: TraceOptions) {
  if (
    item.id !== identity.id ||
    !identifier(item.id) ||
    item.reason ||
    !item.expect ||
    !revision(item.headOid) ||
    !revision(item.baseOid)
  )
    throw new Error("변경 근거를 새로 확인하세요.");
  if (!item.files.length || !identity.projectId || !identifier(identity.projectId))
    throw new Error("저장소나 변경 파일을 확인할 수 없습니다.");
  if (!Number.isFinite(options.when.getTime()) || !/^[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12}$/.test(options.stamp))
    throw new Error("기록 번호와 시각을 확인하세요.");
  const deletions: (Lines & { path: string; contributor: Attribution; turn?: string; generation?: number })[] = [];
  const contributions: { path: string; index: number; turn?: string; generation?: number; confirmed: boolean }[] = [];
  const working =
    !item.archived &&
    (item.dirty !== false || item.files.some((f) => f.staged || f.unstaged || f.untracked || f.conflicted));
  const facts: { path: string; previous?: string; revision?: string; incomplete: boolean }[] = [];
  const seen = new Set<string>();
  const files = item.files.map((file, i) => {
    const path = safePath(file.path),
      previous = file.oldPath ? safePath(file.oldPath) : undefined;
    if (seen.has(path)) throw new Error("같은 파일이 여러 번 나왔습니다.");
    seen.add(path);
    const incomplete = !!file.reason || file.conflicted || (!file.ranges.length && file.status !== "renamed");
    facts.push({ path, previous, revision: revision(file.revision) ? file.revision : undefined, incomplete });
    const groups = new Map<string, Conversation>();
    let end = 0;
    for (const [j, range] of file.ranges.entries()) {
      const choice = options.annotations.get(traceIndex(item, i, j));
      const confirmed = choice === "human" || choice === "mixed" || choice === "unknown";
      const auto = incomplete ? "unknown" : attributed(range);
      const contributor = confirmed ? choice : auto;
      const turn =
        auto === "ai" && contributor !== "human" && contributor !== "unknown" ? (range.turn ?? undefined) : undefined;
      const generation = turn ? (range.generation ?? undefined) : undefined;
      if (range.oldCount > 0) lines(range.oldStart, range.oldCount);
      if (range.newCount === 0) {
        // A deletion has no lines at HEAD. Do not invent a location in the new file.
        deletions.push({
          path: previous ?? path,
          ...lines(range.oldStart, range.oldCount),
          contributor,
          turn,
          generation,
        });
        continue;
      }
      const span = lines(range.newStart, range.newCount);
      if (span.start_line <= end) throw new Error("중복된 줄 범위가 있어 내보낼 수 없습니다.");
      end = span.end_line;
      const key = JSON.stringify([contributor, generation, turn, confirmed]);
      let group = groups.get(key);
      if (!group) {
        contributions.push({ path, index: groups.size, turn, generation, confirmed });
        group = { contributor: { type: contributor }, ranges: [] };
        if (turn) group.url = `urn:devbox:agent:${identity.id}:${generation}:${turn}`;
        groups.set(key, group);
      }
      group.ranges.push(span);
    }
    return { path, conversations: [...groups.values()] };
  });
  // The RFC examples use a patch version. The regex in its embedded JSON
  // Schema accepts only major.minor. Both choices retain the RFC identifier.
  return {
    version: options.compact ? "0.1" : "0.1.0",
    id: options.stamp,
    timestamp: options.when.toISOString(),
    ...(!working && { vcs: { type: "git" as const, revision: item.headOid } }),
    tool: { name: "Devbox" },
    files,
    metadata: {
      devbox: {
        specification: "0.1.0",
        task: identity.id,
        project: identity.projectId,
        base: item.baseOid,
        head: item.headOid,
        working_copy: working,
        files: facts,
        tool: identity.tool && identifier(identity.tool) ? identity.tool : undefined,
        // Session settings may change between turns. Never assign today's model
        // to yesterday's edit without evidence from that turn.
        observed_model: modelName(identity.model),
        conversation:
          Number.isSafeInteger(identity.generation) && identity.generation! > 0 ? identity.generation : undefined,
        conversations: contributions,
        deletions,
      },
    },
  };
}
export type Trace = ReturnType<typeof asTrace>;

export async function checkExport(client: RpcClient, original: TaskComparison, trace: Trace, signal: AbortSignal) {
  const body = JSON.stringify(trace, null, 2) + "\n";
  if (new TextEncoder().encode(body).length > MASK_BYTES)
    throw new Error("기록이 커서 안전하게 비밀 값을 확인할 수 없습니다.");
  const { items } = await client.call("agents.compare", { ids: [original.id] }, { signal });
  if (items.length !== 1 || !items[0]?.expect || JSON.stringify(items[0]) !== JSON.stringify(original))
    throw new Error("작업이 변경됐습니다. 다시 비교하세요.");
  // Screen both the unescaped strings and the exact bytes to download.
  const metadata = trace.metadata.devbox;
  const strings = [
    metadata.task,
    metadata.project,
    metadata.tool,
    metadata.observed_model,
    ...metadata.files.flatMap((row) => [row.path, row.previous]),
    ...metadata.conversations.map((row) => row.turn),
    ...metadata.deletions.map((row) => row.turn),
  ];
  for (const text of [strings.filter(Boolean).join("\n"), body]) {
    const safe = await client.call("secrets.mask", { text }, { signal });
    if (safe.count > 0 || safe.text !== text) throw new Error("비밀 값이 포함되어 내보내지 않았습니다.");
  }
  signal.throwIfAborted();
  return body;
}
