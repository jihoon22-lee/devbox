import type { RpcClient } from "../../../rpc/client";
import { maskStored } from "./addQuote";
import { canChange, hashOf, type Quote, type QuoteSource, relativePath } from "./quote";

/** Both opening and reading count towards the same deadline. Reuse a single snapshot per file. */
export async function checkQuotes(client: RpcClient, quotes: Quote[]): Promise<Quote[]> {
  const controller = new AbortController();
  const { signal } = controller;
  const folders = new Map<string, Promise<string>>();
  const files = new Map<string, Promise<string | undefined>>();
  const read = async (source: QuoteSource) => {
    if (source.kind === "note") return (await client.call("notes.read", { path: source.path }, { signal })).text;
    if (source.kind !== "file" && source.kind !== "diff") return;
    const path = relativePath(source);
    if (!path) return;
    let view = source.view;
    if (source.task) {
      const task = source.task;
      const opening =
        folders.get(task) ?? client.call("folders.open", { task }, { signal }).then((result) => result.id);
      folders.set(task, opening);
      view = await opening;
    }
    if (!view || signal.aborted) return;
    const file = await client.call("folders.read", { view, path }, { signal });
    return file.unreadable ? undefined : (file.text ?? undefined);
  };
  const compare = async (quote: Quote): Promise<Quote["changed"]> => {
    const { source, hash } = quote;
    if (!hash || quote.masked) return "unknown";
    if (source.kind !== "note" && source.kind !== "file" && source.kind !== "diff") return;
    const key = JSON.stringify(
      source.kind === "note"
        ? ["note", source.root, source.path]
        : ["file", source.task, source.view, relativePath(source)],
    );
    const reading = files.get(key) ?? read(source);
    files.set(key, reading);
    const text = await reading;
    if (text === undefined) return "gone";
    const { from, to = from } = source;
    if (!from || !to || from < 1 || to < from) return "unknown";
    const lines = text.split(source.kind === "diff" ? "\n" : /\r\n?|\n/);
    if (lines.length < to) return "changed";
    let raw = lines.slice(from - 1, to).join("\n");
    if (source.kind === "note") {
      const start = source.startColumn ?? 0;
      const end = source.endColumn ?? lines[to - 1]!.length;
      const length = lines[to - 1]!.length;
      if (start > lines[from - 1]!.length || end > length + 1 || (end === length + 1 && to === lines.length))
        return "changed";
      raw = (raw + "\n").slice(start, raw.length - length + end);
    }
    return (await hashOf(raw)) === hash ? undefined : "changed";
  };
  const results = quotes.slice();
  const all = Promise.all(
    quotes.map(async (q, index) => {
      if (!canChange(q.source)) return;
      results[index] = { ...q, changed: "gone" };
      const changed = await compare(q).catch(() => "gone" as const);
      if (!signal.aborted) results[index] = { ...q, changed };
    }),
  );
  let timer: ReturnType<typeof setTimeout> | undefined;
  await Promise.race([
    all,
    new Promise<void>((resolve) => {
      timer = setTimeout(resolve, 2000);
    }),
  ]);
  clearTimeout(timer);
  controller.abort();
  return results;
}

export type Reviewed = Quote & { redacted?: boolean };

/** An approval applies only to the displayed text and the ranges already accepted as old. */
export async function reviewQuotes(client: RpcClient, originals: Quote[], approved?: Reviewed[]) {
  const previous = approved ?? originals;
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 2000);
  const masked = await Promise.all(previous.map((q) => maskStored(client, q, controller.signal))).finally(() => {
    clearTimeout(timer);
    controller.abort();
  });
  const remaining = originals.filter((_, i) => !approved?.[i]?.changed);
  const fresh = await checkQuotes(client, remaining);
  let ask = false;
  const quotes = masked.map((q, i) => {
    const accepted = approved?.[i];
    const changed = accepted?.changed ?? fresh.find((row) => row.id === q.id)?.changed;
    const hidden = q !== previous[i];
    if (hidden || (changed && !accepted?.changed)) ask = true;
    return { ...q, changed, redacted: hidden || accepted?.redacted };
  });
  return { quotes, ask };
}
