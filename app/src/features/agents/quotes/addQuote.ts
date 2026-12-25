// The one way a quote gets into a draft: masked by the daemon, or not at all.
import { type RpcClient, RpcError } from "../../../rpc/client";
import type { MaskedText } from "../../../rpc/gen/rpc";
import { useParts } from "../chat/parts/parts";
import { draftOf, useDrafts } from "../detail/drafts";
import { INPUT_BYTES, MASK_BYTES, QUOTES } from "../limits";
import { type AgentTask, isChat } from "../model";
import { bytesOf, canChange, hashOf, type Quote, type QuoteSource, terminalText } from "./quote";

export type QuoteAnswer = "added" | "closed" | "tooLong" | "full" | "locked" | "failed";

/** What the caller shows for an answer. After `failed` it can be tried again. */
export const QUOTE_REFUSED: Record<Exclude<QuoteAnswer, "added" | "closed">, string> = {
  tooLong: "글과 인용을 합쳐 64 KiB까지 보낼 수 있습니다.",
  full: "인용은 20개까지 넣을 수 있습니다.",
  locked: "비밀 저장소가 잠겨 있어 인용하지 않았습니다. 설정의 [비밀]에서 잠금을 푼 뒤 다시 하세요.",
  failed: "비밀이 있는지 확인하지 못해 인용하지 않았습니다.",
};

type Picked = { source: QuoteSource; raw: string } | { source: QuoteSource; masked: MaskedText };

const bytes = (text: string) => bytesOf(text, []);

/**
 * The quote with all of it masked, a title too: a terminal's can be the command that was typed. What was picked is only
 * in the memory of this window, for its hash.
 */
async function quoteOf(client: RpcClient, from: Picked): Promise<Quote> {
  const { source } = from;
  const mask = (text: string) => client.call("secrets.mask", { text });
  const [{ text, count }, title, hash] = await Promise.all([
    "raw" in from ? mask(from.raw) : from.masked,
    "title" in source ? mask(source.title) : undefined,
    "raw" in from && canChange(source) ? hashOf(from.raw) : undefined,
  ]);
  return {
    id: crypto.randomUUID(),
    source: "title" in source && title ? { ...source, title: title.text } : source,
    text,
    masked: count + (title?.count ?? 0),
    ...(hash !== undefined && { hash }),
    note: "",
    atMs: Date.now(),
  };
}

/**
 * `masked`: a text the daemon has masked already. A task in a terminal gets the quote as text at the end of its draft.
 */
export async function addQuote(client: RpcClient, task: AgentTask, from: Picked): Promise<QuoteAnswer> {
  if (task.state === "closed") return "closed";
  const asked = ["raw" in from ? from.raw : "", "title" in from.source ? from.source.title : ""];
  if (asked.some((text) => bytes(text) > MASK_BYTES)) return "tooLong";
  let quote: Quote;
  try {
    quote = await quoteOf(client, from);
  } catch (error) {
    return error instanceof RpcError && error.code === "secrets_locked" ? "locked" : "failed";
  }
  // The draft and its quotes as they are now, not as they were when the text was picked.
  const draft = draftOf(task.id).text;
  if (!isChat(task)) {
    const text = terminalText(quote.source, quote.text);
    if (bytes(`${draft}\n${text}`) > INPUT_BYTES) return "tooLong";
    useDrafts.getState().append(task.id, text);
    return "added";
  }
  // Where a text was picked from says nothing without the text.
  if (!quote.text.trim()) return "failed";
  // Nobody is asked for a task whose record was deleted meanwhile.
  let answer: QuoteAnswer = "closed";
  useParts.getState().change(task.id, (now) => {
    const quotes = [...now.quotes, quote];
    if (quotes.length > QUOTES) answer = "full";
    else if (bytesOf(draft, quotes) > INPUT_BYTES) answer = "tooLong";
    else answer = "added";
    return answer === "added" ? { ...now, quotes } : now;
  });
  return answer;
}
