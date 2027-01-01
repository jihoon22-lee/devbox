import type { RpcClient } from "../../../rpc/client";
import type { ContextSource, Definition, MaskedText } from "../../../rpc/gen/rpc";
import { readRuntimeList } from "../../../rpc/runtimePages";
import { completeAnswer } from "../chat/chatText";
import { prepareQuote, QUOTE_REFUSED } from "../quotes/addQuote";
import { checkQuotes } from "../quotes/checkQuotes";
import { hashOf, type Quote, type QuoteSource } from "../quotes/quote";
import { bytes, definitionText, projectParams, runText, validSource } from "./model";

export type ReviewedSource = {
  source: ContextSource;
  status: "current" | "changed" | "gone" | "unknown";
  redacted: boolean;
};
type Input = Omit<ContextSource, "revision"> & { revision?: string };
type Selection = { source: QuoteSource; raw: string } | { source: QuoteSource; masked: MaskedText };

// Do not replace a path that has to be reopened. Only redacted text can
// enter the shelf, a persisted draft, or a note preview.
async function safe(client: RpcClient, input: ContextSource, signal: AbortSignal) {
  if (!validSource(input)) throw new Error("자료의 위치나 선택 범위를 다시 확인하세요.");
  const meta = [input.task, input.projectId, input.target, input.prefix, input.root, input.view, input.turn]
    .filter(Boolean)
    .join("\n");
  const identifiers = await client.call("secrets.mask", { text: meta }, { signal });
  if (identifiers.text !== meta || identifiers.count)
    throw new Error("출처 경로에 가려야 할 내용이 있습니다. 다른 범위를 선택하세요.");
  const masked = await client.call("secrets.mask", { text: input.excerpt }, { signal });
  if (!masked.text.trim() || bytes(masked.text) > 65536) throw new Error("자료 하나의 크기는 64 KiB 이내여야 합니다.");
  const count = (input.masked ?? 0) + masked.count;
  const redacted = masked.text !== input.excerpt || masked.count > 0;
  const source = {
    ...input,
    excerpt: masked.text,
    masked: count,
    revision: count || redacted ? "unknown" : input.revision,
  };
  return { source, redacted };
}

export async function verifySelection(
  client: RpcClient,
  sources: ContextSource[],
  recipe?: import("../../../rpc/gen/rpc").TaskRecipe,
) {
  const signal = AbortSignal.timeout(10000);
  for (const input of sources) {
    if ((await safe(client, input, signal)).redacted) throw new Error("changed");
  }
  if (recipe) {
    const fields = [
      recipe.instruction,
      recipe.profile,
      recipe.workflowId,
      ...recipe.criteria.flatMap((row) => [row.label, row.source.kind === "check" ? row.source.definition : undefined]),
    ];
    const text = fields.filter(Boolean).join("\n");
    const masked = await client.call("secrets.mask", { text }, { signal });
    if (masked.count || text !== masked.text) throw new Error("changed");
  }
  signal.throwIfAborted();
}
export async function capture(client: RpcClient, input: Input) {
  const { source } = await safe(client, { ...input, revision: input.revision ?? "unknown" }, AbortSignal.timeout(5000));
  if (source.masked || input.revision || source.kind === "log" || (source.kind === "answer" && !source.position))
    return source;
  return { ...source, revision: await hashOf(source.excerpt) };
}

export function fromQuote(quote: Quote, projectId?: string): ContextSource {
  if (quote.reference) return { ...quote.reference, excerpt: quote.text };
  const q = quote.source;
  const shared = {
    projectId,
    excerpt: quote.text,
    masked: quote.masked,
    revision: quote.masked ? "unknown" : (quote.hash ?? "unknown"),
  };
  const start = ("from" in q && q.from) || 1;
  const end = ("to" in q && q.to) || start + quote.text.split("\n").length - 1;
  if (q.kind === "note")
    return {
      ...shared,
      kind: "note",
      target: q.path,
      start,
      end,
      root: q.root,
      startColumn: q.startColumn,
      endColumn: q.endColumn,
    };
  if (q.kind === "file") return { ...shared, kind: "file", target: q.path, start, end, task: q.task, view: q.view };
  if (q.kind === "diff" || q.kind === "turn")
    return {
      ...shared,
      kind: "diff",
      target: q.path,
      start,
      end,
      task: q.task,
      side: q.side,
      ...(q.kind === "diff" ? { view: q.view, prefix: q.prefix || undefined } : { turn: q.turn }),
    };
  return { ...shared, kind: q.kind === "child" ? "answer" : "log", target: q.title, start, end };
}

export async function asReference(client: RpcClient, input: Selection, projectId?: string) {
  const quote = await prepareQuote(client, input, true);
  if (typeof quote === "string") throw new Error(QUOTE_REFUSED[quote]);
  return (await safe(client, fromQuote(quote, projectId), AbortSignal.timeout(5000))).source;
}

function comparable(s: ContextSource): QuoteSource | undefined {
  const p = { path: s.target, from: s.start, to: s.end };
  if (s.kind === "note" && s.root === "vault")
    return { ...p, kind: "note", root: s.root, startColumn: s.startColumn, endColumn: s.endColumn };
  if (!s.task && !s.view) return;
  if (s.kind === "file") return { ...p, kind: "file", task: s.task, view: s.view };
  if (s.kind === "diff" && s.side === "new" && !s.turn)
    return { ...p, kind: "diff", side: "new", task: s.task, view: s.view, prefix: s.prefix };
}

function selection(text: string, s: ContextSource) {
  const lines = text.split(/\r\n?|\n/);
  if (lines.length < s.end) return;
  const selected = lines.slice(s.start - 1, s.end);
  if (s.startColumn === undefined || s.endColumn === undefined) return selected.join("\n");
  const first = selected[0]!,
    last = selected[selected.length - 1]!;
  if (s.startColumn > first.length || s.endColumn > last.length + (s.end < lines.length ? 1 : 0)) return;
  const raw = selected.join("\n");
  return (raw + "\n").slice(s.startColumn, raw.length - last.length + s.endColumn);
}
async function current(
  client: RpcClient,
  s: ContextSource,
  signal: AbortSignal,
  defs: Map<string, Promise<Definition[]>>,
) {
  if (
    (s.kind === "file" || (s.kind === "diff" && s.side === "new")) &&
    s.projectId &&
    s.root === `project:${s.projectId}`
  ) {
    const key = { root: s.root, path: s.target };
    const item = await client.call("documents.read", { key, policy: { kind: "code" } }, { signal });
    if (item.key.root !== key.root || item.key.path !== key.path || item.text === null) return;
    return selection(item.text, s);
  }
  if (s.kind === "definition") {
    const key = s.projectId ?? "";
    const read = defs.get(key) ?? readRuntimeList(client, projectParams(s.projectId), signal).then((page) => page.defs);
    defs.set(key, read);
    const def = (await read).find((d) => d.def.id === s.target);
    return def && def.def.kind !== "schedule" ? definitionText(def) : undefined;
  }
  if (s.kind === "run") {
    const current = await client.call("runtime.evidence", { runId: s.target }, { signal });
    if (current.run.id !== s.target || current.run.projectId !== (s.projectId ?? null)) return;
    return runText(current);
  }
  if (s.kind === "answer" && s.position && s.task) {
    const page = await client.call("agents.timeline", { id: s.task, before: s.position + 1, limit: 1 }, { signal });
    const row = page.items.find((row) => row.position === s.position);
    if (row?.body.kind === "answer" && (!s.turn || row.turn === s.turn)) return completeAnswer(row.body);
  }
}

export async function reviewSources(
  client: RpcClient,
  sources: ContextSource[],
  external?: AbortSignal,
): Promise<ReviewedSource[]> {
  if (sources.length > 20 || sources.reduce((n, s) => n + bytes(s.excerpt), 0) > 256 * 1024)
    throw new Error("자료는 20개, 합계 256 KiB까지 확인할 수 있습니다.");
  const connection = client.welcomeCount;
  const deadline = AbortSignal.timeout(10_000);
  const signal = external ? AbortSignal.any([external, deadline]) : deadline;
  signal.throwIfAborted();
  const rows: ReviewedSource[] = [];
  const quotes: Quote[] = [];
  const defs = new Map<string, Promise<Definition[]>>();
  for (const input of sources) {
    const review = await safe(client, input, signal);
    const at = rows.length;
    const { source } = review;
    const row: ReviewedSource = { ...review, status: "unknown" };
    rows.push(row);
    if (source.revision === "unknown" || source.masked) continue;
    if ((await hashOf(source.excerpt)) !== source.revision) {
      row.source = { ...source, revision: "unknown" };
      continue;
    }
    const file = comparable(source);
    if (file) {
      quotes.push({
        source: file,
        id: String(at),
        atMs: 0,
        note: "",
        masked: 0,
        hash: source.revision,
        text: source.excerpt,
      });
    } else if (
      (source.root?.startsWith("project:") && source.kind !== "note") ||
      ["definition", "run"].includes(source.kind) ||
      (source.kind === "answer" && source.position)
    ) {
      try {
        const text = await current(client, source, signal, defs);
        row.status = text === undefined ? "gone" : (await hashOf(text)) === source.revision ? "current" : "changed";
      } catch {
        row.status = "unknown";
      }
    }
  }
  if (quotes.length)
    for (const q of await checkQuotes(client, quotes, signal)) rows[Number(q.id)]!.status = q.changed ?? "current";
  signal.throwIfAborted();
  if (client.welcomeCount !== connection) throw new Error("연결이 바뀌었습니다. 자료를 다시 확인하세요.");
  return rows;
}
