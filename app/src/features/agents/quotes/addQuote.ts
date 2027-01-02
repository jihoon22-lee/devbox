// The one way a quote gets into a draft: masked by the daemon, or not at all.
import { create } from "zustand";
import { type RpcClient, RpcError } from "../../../rpc/client";
import type { MaskedText } from "../../../rpc/gen/rpc";
import { partsOf, sameChildAnswer, savedChildAnswer, useParts, wasDeleted } from "../chat/parts/parts";
import { appendQuote, checkedDraft } from "../detail/drafts";
import { writing } from "../detail/writing";
import { INPUT_BYTES, MASK_BYTES, QUOTES } from "../limits";
import { type AgentTask, isChat } from "../model";
import { bytesOf, canChange, hashOf, type Quote, type QuoteSource, sameFile, terminalText } from "./quote";

export type QuoteAnswer = "added" | "closed" | "tooLong" | "storage" | "full" | "locked" | "path" | "failed";

/** What the caller shows for an answer. After `failed` it can be tried again. */
export const QUOTE_REFUSED: Record<Exclude<QuoteAnswer, "added" | "closed">, string> = {
  tooLong: "글과 인용을 합쳐 64 KiB까지 보낼 수 있습니다.",
  storage: "공유 초안에 인용을 저장하지 못했습니다. 저장 공간을 확인한 뒤 다시 하세요.",
  full: "인용은 20개까지 넣을 수 있습니다.",
  locked: "비밀 저장소가 잠겨 있어 인용하지 않았습니다. 설정의 [비밀]에서 잠금을 푼 뒤 다시 하세요.",
  path: "파일이나 폴더의 경로에 가려야 할 내용이 있어 인용하지 않았습니다.",
  failed: "비밀이 있는지 확인하지 못해 인용하지 않았습니다.",
};

type Picked = { source: QuoteSource; raw: string } | { source: QuoteSource; masked: MaskedText };

const bytes = (text: string) => bytesOf(text, []);

/** A selected range can carry the original text as an extra field. Copy only the source itself. */
function sourceOf(source: QuoteSource): QuoteSource {
  const { kind } = source;
  switch (kind) {
    case "file": {
      const { path, from, to, task, view } = source;
      return { kind, path, from, to, task, view };
    }
    case "diff": {
      const { path, side, from, to, task, view, prefix } = source;
      return { kind, path, side, from, to, task, view, prefix };
    }
    case "turn": {
      const { path, turn, task, side, from, to } = source;
      return { kind, path, turn, task, side, from, to };
    }
    case "note": {
      const { path, root, from, to, startColumn, endColumn } = source;
      return { kind, path, root, from, to, startColumn, endColumn };
    }
    case "child":
      return { kind, title: source.title, number: source.number };
    case "terminal":
    case "reference":
    case "log":
      return { kind, title: source.title };
  }
}

/** A fresh boundary outside token alphabets. If masking consumes a boundary the whole request fails. */
export function maskSeparator(): string {
  const random = crypto.getRandomValues(new Uint16Array(8));
  return String.fromCharCode(...random.map((n) => 0xe000 + (n % 0x1900)));
}

async function quoteOf(
  client: RpcClient,
  from: Picked,
  preview: boolean,
): Promise<Quote | "path" | "failed" | "tooLong"> {
  if (from.source.kind === "reference") return "failed";
  const source = sourceOf(from.source);
  const fields = ["title" in source ? source.title : source.path];
  if (source.kind === "note") fields.push(source.root);
  if (source.kind === "diff" && source.prefix) fields.push(source.prefix);
  const raw = "raw" in from ? from.raw : undefined;
  if (raw !== undefined) fields.push(raw);
  else if (preview && "masked" in from) fields.push(from.masked.text);
  const boundary = maskSeparator();
  const request = fields.join(boundary);
  if (bytes(request) > MASK_BYTES) return "tooLong";
  const answer = await client.call("secrets.mask", { text: request });
  const checked = answer.text.split(boundary);
  if (checked.length !== fields.length) return "failed";
  const label = checked[0]!;
  if ("title" in source) source.title = label;
  else if (source.kind === "file" && source.from === undefined && source.to === undefined && source.task === undefined)
    source.path = label;
  else if (
    source.path !== label ||
    (source.kind === "note" && source.root !== checked[1]) ||
    (source.kind === "diff" && source.prefix && source.prefix !== checked[1])
  )
    return "path";

  const quote: Quote = {
    id: crypto.randomUUID(),
    source,
    text: !preview && "masked" in from ? from.masked.text : checked.at(-1)!,
    masked: answer.count + ("masked" in from ? from.masked.count : 0),
    note: "",
    atMs: Date.now(),
  };
  // A hash of the original could disclose a short value even after its text was masked.
  if (canChange(source)) {
    if (quote.masked || raw === undefined) quote.changed = "unknown";
    else quote.hash = await hashOf(raw);
  }
  return quote;
}

/** Recheck just what will be sent. Never use a masked display path to reopen a file. */
export async function maskStored(client: RpcClient, quote: Quote, signal: AbortSignal) {
  const source = sourceOf(quote.source);
  const label = "title" in source ? source.title : source.path;
  const boundary = maskSeparator();
  const result = await client.call("secrets.mask", { text: label + boundary + quote.text }, { signal });
  const fields = result.text.split(boundary);
  if (fields.length !== 2 || !fields[1]?.trim()) throw new Error("Invalid mask result");
  if (fields[0] === label && fields[1] === quote.text) return quote;
  if ("title" in source) source.title = fields[0]!;
  else source.path = fields[0]!;
  return { ...quote, source, text: fields[1], masked: quote.masked + result.count, hash: undefined };
}

export const usePendingQuotes = create<Record<string, number>>(() => ({}));
type Replacement = { id: string; active(): boolean };

/**
 * `masked`: a text the daemon has masked already. A task in a terminal gets the quote as text at the end of its draft.
 */
export async function addQuote(
  client: RpcClient,
  task: AgentTask,
  from: Picked,
  replace?: Replacement,
): Promise<QuoteAnswer> {
  if (task.state === "closed") return "closed";
  const pending = (by: number) =>
    usePendingQuotes.setState((now) => {
      const next = { ...now, [task.id]: (now[task.id] ?? 0) + by };
      if (!next[task.id]) delete next[task.id];
      return next;
    }, true);
  pending(1);
  try {
    const quote = await prepareQuote(client, from);
    if (typeof quote === "string") return quote;
    return (
      (await writing(() => {
        if (replace && !replace.active()) return "closed";
        return putQuote(task, quote, replace?.id);
      })) ?? "storage"
    );
  } finally {
    pending(-1);
  }
}

export async function prepareQuote(
  client: RpcClient,
  from: Picked,
  preview = false,
): Promise<Quote | Exclude<QuoteAnswer, "closed" | "added" | "full">> {
  let quote: Quote;
  try {
    const result = await quoteOf(client, from, preview);
    if (typeof result === "string") return result;
    quote = result;
  } catch (error) {
    return error instanceof RpcError && error.code === "secrets_locked" ? "locked" : "failed";
  }
  return quote.text.trim() ? quote : "failed";
}

/** Under the shared writing lock, insert exactly the masked selection that was previewed. */
export function putQuote(task: AgentTask, quote: Quote, replaceId?: string): QuoteAnswer {
  if (task.state === "closed") return "closed";
  // The draft and its quotes as they are now, not as they were when the text was picked.
  if (wasDeleted(task.id)) return "closed";

  if (!isChat(task))
    return appendQuote(task.id, terminalText(quote.source, quote.text), (next) => bytes(next) <= INPUT_BYTES);
  const draft = checkedDraft(task.id);
  if (draft === undefined) return "storage";
  // Nobody is asked for a task whose record was deleted meanwhile.
  let answer: QuoteAnswer = "closed";
  useParts.getState().change(
    task.id,
    (now) => {
      if (now.quotes.some((q) => sameChildAnswer(q, quote))) {
        answer = "added";
        return now;
      }
      const replace = now.quotes.find((q) => q.id === replaceId && sameFile(q.source, quote.source));
      if (replaceId !== undefined && !replace) return now;
      const quotes = replace
        ? now.quotes.map((q) => (q === replace ? { ...quote, note: q.note } : q))
        : [...now.quotes, quote];
      if (quotes.length > QUOTES) answer = "full";
      else if (bytesOf(draft, quotes) > INPUT_BYTES) answer = "tooLong";
      else answer = "added";
      return answer === "added" ? { ...now, quotes } : now;
    },
    true,
  );
  if ((answer as QuoteAnswer) !== "added") return answer;
  const saved =
    quote.source.kind === "child"
      ? savedChildAnswer(task.id, quote)
      : partsOf(task.id).quotes.some((q) => q.id === quote.id);
  return saved ? "added" : "storage";
}
