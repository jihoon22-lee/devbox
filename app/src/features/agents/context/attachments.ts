import type { ContextSource } from "../../../rpc/gen/rpc";
import { partsOf, useParts, wasDeleted } from "../chat/parts/parts";
import { writingNow } from "../detail/writing";
import { INPUT_BYTES, QUOTES } from "../limits";
import { bytesOf, type Quote, referenceFields } from "../quotes/quote";
import { bytes, validSource } from "./model";

type Attachment = "added" | "tooLong" | "full" | "storage" | "closed";

/** The caller verified this destination, draft and selection and holds the shared writing lock.
 * Stage the entire collection over the latest shared parts, with no plain-text draft change. */
export function attachReferences(id: string, sources: ContextSource[], draft: string): Attachment {
  if (wasDeleted(id)) return "closed";
  if (!writingNow() || !sources.length) return "storage";
  if (sources.length > QUOTES) return "full";
  if (sources.some((source) => bytes(source.excerpt) > INPUT_BYTES)) return "tooLong";
  if (!sources.every(validSource)) return "storage";
  const picked: Quote[] = sources.map((source) => ({
    id: crypto.randomUUID(),
    atMs: Date.now(),
    note: "",
    ...referenceFields(source),
  }));
  let refused: Attachment | undefined;
  useParts.getState().change(
    id,
    (now) => {
      const quotes = [...now.quotes, ...picked];
      if (quotes.length > QUOTES) refused = "full";
      else if (bytesOf(draft, quotes) > INPUT_BYTES) refused = "tooLong";
      return refused ? now : { ...now, quotes };
    },
    true,
  );
  if (refused) return refused;
  const saved = partsOf(id).quotes;
  return picked.every((quote) => saved.includes(quote)) ? "added" : "storage";
}
