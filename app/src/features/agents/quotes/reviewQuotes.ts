import type { RpcClient } from "../../../rpc/client";
import { reviewSources } from "../context/sources";
import { maskStored } from "./addQuote";
import { checkQuotes } from "./checkQuotes";
import { type Quote, referenceFields } from "./quote";

export type Reviewed = Quote & { redacted?: boolean };

/** A reference can be from a different project, answer or run. Preserve its own
 * lookup key and use the very same checks as when the collection was selected. */
export async function reviewQuotes(
  client: RpcClient,
  originals: Quote[],
  approved?: Reviewed[],
  external?: AbortSignal,
) {
  const previous = approved ?? originals;
  const sources = previous.flatMap((q) => (q.reference ? [{ ...q.reference, excerpt: q.text }] : []));
  const references = sources.length ? await reviewSources(client, sources, external) : [];
  const controller = new AbortController();
  const signal = external ? AbortSignal.any([controller.signal, external]) : controller.signal;
  const timer = setTimeout(() => controller.abort(), 2000);
  const masked = await Promise.all(previous.map((q) => (q.reference ? q : maskStored(client, q, signal)))).finally(
    () => {
      clearTimeout(timer);
      controller.abort();
    },
  );
  const remaining = originals.filter((q, i) => !q.reference && !approved?.[i]?.changed);
  const fresh = remaining.length ? await checkQuotes(client, remaining, external) : [];
  external?.throwIfAborted();
  let ask = false;
  let reference = 0;
  const quotes: Reviewed[] = masked.map((q, i) => {
    const accepted = approved?.[i];
    if (q.reference) {
      const row = references[reference++]!;
      const changed = row.status === "current" ? undefined : row.status;
      if (row.redacted || (changed && changed !== accepted?.changed)) ask = true;
      return { ...q, ...referenceFields(row.source), changed, redacted: row.redacted || accepted?.redacted };
    }
    const changed = accepted?.changed ?? fresh.find((row) => row.id === q.id)?.changed;
    const hidden = q !== previous[i];
    if (hidden || (changed && !accepted?.changed)) ask = true;
    return { ...q, changed, redacted: hidden || accepted?.redacted };
  });
  return { quotes, ask };
}
