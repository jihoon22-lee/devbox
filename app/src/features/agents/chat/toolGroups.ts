import type { TimelineItem } from "../../../rpc/gen/rpc";

type Kind = "읽기" | "검색" | "명령";
type Call = { kind: Kind; failed: boolean };
type Changes = { paths: Set<string>; partial: boolean };

// The raw tail retained by feedReader at "end", before any grouping.
const TAIL = 300;

/** Keep the actual last position while the preceding page is visible or near enough
 * to read automatically. Otherwise returning to "end" would immediately trim it. */
export function tailPlace(
  held: readonly number[],
  shown: readonly number[],
  top: number,
  near: number,
): number | "end" {
  const last = held.at(-1)!;
  return held.length > shown.length && (top < near || last - shown[top - near]! >= TAIL) ? last : "end";
}

/** Only recognized built-in tools. Names of tools from another server do not describe their effects. */
function operation({ turn, body, open, own }: TimelineItem): Call | undefined {
  if (!turn || open || own || (body.kind !== "command" && body.kind !== "tool")) return;
  if (body.status !== "done" && body.status !== "failed") return;
  const failed = body.status === "failed";
  if (body.kind === "command") return { kind: "명령", failed: failed || !!body.exitCode };
  if (body.server) return;
  const name = body.name.toLowerCase();
  if (/^(?:read|read_?files?|list_?(?:files|directory)|ls)$/.test(name)) return { kind: "읽기", failed };
  if (/^(?:search|web_?search|search_?(?:files|code)|grep|glob|find_?files?)$/.test(name))
    return { kind: "검색", failed };
}

/** Only finished edits in the loaded part of this turn. Never infer edits from a shell command. */
function changes(rows: readonly TimelineItem[]) {
  const byTurn = new Map<string, Changes>();
  for (const { turn, body, open } of rows) {
    if (!turn || open || body.kind !== "files" || body.status !== "done") continue;
    const edits = byTurn.get(turn) ?? { paths: new Set<string>(), partial: false };
    for (const file of body.files) edits.paths.add(file.change.type === "move" ? file.change.to : file.path);
    edits.partial ||= body.more > 0;
    byTurn.set(turn, edits);
  }
  return byTurn;
}

export interface ToolGroup {
  key: string;
  members: number[];
  label: string;
  expanded: boolean;
}

/** Store just the reader's decision, with each member so that loading another page may move the first one. */
export function rememberGroup(opened: Map<string, unknown>, group: ToolGroup, expanded: boolean) {
  for (const position of group.members) opened.set(`${position}:${group.key}`, expanded);
}

function interval(ms: number) {
  return ms < 1000 ? `${ms}ms` : `${Number((ms / 1000).toFixed(1))}초`;
}

/** A projection of the held window. Feed positions, open rows and partial text stay untouched. */
export function groupTools(
  rows: readonly TimelineItem[],
  opened: ReadonlyMap<string, unknown>,
  protectedRows: ReadonlySet<number> = new Set(),
  reading?: number,
) {
  const edits = changes(rows);
  const positions: number[] = [];
  const groups = new Map<number, ToolGroup>();
  // For copy across virtualized rows: the visible heading replaces the first folded row.
  const folded = new Map<number, string>();
  for (let at = 0; at < rows.length; ) {
    const first = rows[at]!;
    const start = operation(first);
    if (!start) {
      positions.push(first.position);
      at++;
      continue;
    }
    const members: number[] = [];
    const successful: number[] = [];
    let previous = first.atMs;
    let timed = previous > 0;
    let expanded = false;
    const key = `group:${first.turn}:${start.kind}`;
    while (at < rows.length) {
      const item = rows[at]!;
      const call = operation(item);
      if (item.position !== first.position + members.length || item.turn !== first.turn || call?.kind !== start.kind)
        break;
      members.push(item.position);
      timed &&= Number.isSafeInteger(item.atMs) && item.atMs >= previous;
      previous = item.atMs;
      if (!call.failed) {
        successful.push(item.position);
        const decision = opened.get(`${item.position}:${key}`);
        expanded ||=
          protectedRows.has(item.position) ||
          decision === true ||
          (decision === undefined && opened.get(`${item.position}:${item.body.kind}`) === true);
      }
      at++;
    }
    const head = successful[0];
    if (members.length < 2 || head === undefined) {
      positions.push(...members);
      continue;
    }
    // Keep a row under the reader even when an earlier page extends a group above it.
    if (reading !== undefined && reading !== head && successful.includes(reading)) expanded = true;
    const parts = [`${start.kind} ${members.length}회`, `실패 ${members.length - successful.length}회`];
    if (timed && previous > first.atMs) parts.push(`기록 간격 ${interval(previous - first.atMs)}`);
    const files = edits.get(first.turn!);
    if (files) parts.push(`현재 불러온 변경 파일 ${files.paths.size}개${files.partial ? " 이상" : ""}`);
    const label = parts.join(" · ");
    groups.set(head, { key, members, expanded, label });
    if (!expanded) {
      for (const position of successful) folded.set(position, position === head ? label : "");
    }
    for (const position of members) if (folded.get(position) !== "") positions.push(position);
  }
  // One automatic page beyond a compact tail is enough. Invisible calls must not
  // keep advancing both edges of the bounded feed while the viewport stands still.
  const manual = rows.length >= TAIL + 100 && rows.length - positions.length >= TAIL;
  return { positions, groups, folded, manual };
}
