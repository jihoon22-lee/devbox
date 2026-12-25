// The one way a quote gets into a draft: masked by the daemon, or not at all.
import { type RpcClient, RpcError } from "../../../rpc/client";
import type { MaskedText } from "../../../rpc/gen/rpc";
import { useParts, wasDeleted } from "../chat/parts/parts";
import { appended, draftOf, useDrafts } from "../detail/drafts";
import { INPUT_BYTES, MASK_BYTES, QUOTES } from "../limits";
import { type AgentTask, isChat } from "../model";
import { bytesOf, canChange, hashOf, type Quote, type QuoteSource, sameFile, terminalText } from "./quote";

export type QuoteAnswer = "added" | "closed" | "tooLong" | "full" | "locked" | "path" | "failed";

/** What the caller shows for an answer. After `failed` it can be tried again. */
export const QUOTE_REFUSED: Record<Exclude<QuoteAnswer, "added" | "closed">, string> = {
  tooLong: "글과 인용을 합쳐 64 KiB까지 보낼 수 있습니다.",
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
    case "terminal":
    case "log":
      return { kind, title: source.title };
  }
}

/** A fresh boundary outside token alphabets. If masking consumes a boundary the whole request fails. */
function separator(): string {
  const random = crypto.getRandomValues(new Uint16Array(8));
  return String.fromCharCode(...random.map((n) => 0xe000 + (n % 0x1900)));
}

async function quoteOf(client: RpcClient, from: Picked): Promise<Quote | "path" | "failed" | "tooLong"> {
  const source = sourceOf(from.source);
  const fields = ["title" in source ? source.title : source.path];
  if (source.kind === "note") fields.push(source.root);
  if (source.kind === "diff" && source.prefix) fields.push(source.prefix);
  const raw = "raw" in from ? from.raw : undefined;
  if (raw !== undefined) fields.push(raw);
  const boundary = separator();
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
    text: "masked" in from ? from.masked.text : checked.at(-1)!,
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

/**
 * `masked`: a text the daemon has masked already. A task in a terminal gets the quote as text at the end of its draft.
 */
export async function addQuote(client: RpcClient, task: AgentTask, from: Picked): Promise<QuoteAnswer> {
  if (task.state === "closed") return "closed";
  const quote = await prepareQuote(client, from);
  return typeof quote === "string" ? quote : putQuote(task, quote);
}

export async function prepareQuote(
  client: RpcClient,
  from: Picked,
): Promise<Quote | Exclude<QuoteAnswer, "closed" | "added" | "full">> {
  let quote: Quote;
  try {
    const result = await quoteOf(client, from);
    if (typeof result === "string") return result;
    quote = result;
  } catch (error) {
    return error instanceof RpcError && error.code === "secrets_locked" ? "locked" : "failed";
  }
  return quote.text.trim() ? quote : "failed";
}

/** Insert exactly the masked selection that was previewed. */
export function putQuote(task: AgentTask, quote: Quote): QuoteAnswer {
  if (task.state === "closed") return "closed";
  // The draft and its quotes as they are now, not as they were when the text was picked.
  if (wasDeleted(task.id)) return "closed";

  if (!isChat(task)) {
    const text = terminalText(quote.source, quote.text);
    if (bytes(appended(useDrafts.getState().text[task.id] ?? "", text)) > INPUT_BYTES) return "tooLong";
    useDrafts.getState().append(task.id, text);
    return "added";
  }
  const draft = draftOf(task.id).text;
  // Nobody is asked for a task whose record was deleted meanwhile.
  let answer: QuoteAnswer = "closed";
  useParts.getState().change(task.id, (now) => {
    const replace = now.quotes.find((q) => q.reselect && sameFile(q.source, quote.source));
    const quotes = replace
      ? now.quotes.map((q) => (q === replace ? { ...quote, note: q.note } : q))
      : [...now.quotes, quote];
    if (quotes.length > QUOTES) answer = "full";
    else if (bytesOf(draft, quotes) > INPUT_BYTES) answer = "tooLong";
    else answer = "added";
    return answer === "added" ? { ...now, quotes } : now;
  });
  return answer;
}
