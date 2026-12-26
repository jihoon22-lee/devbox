import { useEffect, useRef, useState } from "react";
import { type RpcClient, RpcError } from "../../rpc/client";
import type { InsertNote, InsertPlace, InsertSource } from "../../rpc/gen/rpc";
import { useRpcSession } from "../../rpc/RpcProvider";
import { maskedName } from "./maskedName";
import {
  agreed,
  canSend,
  complete,
  opened,
  type Problem,
  requestOf,
  SECRET_TITLE,
  type Seen,
  type SendEvent,
  sameSeen,
  stepOf,
} from "./sendState";
import type { Parcel } from "./sendToNote";
import { newNoteFolder } from "./useNoteList";

const REST_MS = 300;
/** The limit of a note's title. */
const TITLE_BYTES = 256;
const MASK = "[REDACTED]";

const problemOf = (error: unknown): Problem =>
  error instanceof RpcError
    ? { code: error.code, detail: error.detail, diagnosticId: error.diagnosticId }
    : { code: "internal" };

const operationId = () => crypto.randomUUID().replaceAll("-", "");

/**
 * What fits a title of a masked name. The daemon writes a title into the heading as it is, and a name comes
 * from others: what would make a link, HTML or code of it is left out, except the brackets of a mask.
 */
function asTitle(name: string): string {
  const encoder = new TextEncoder();
  let left = TITLE_BYTES;
  let title = "";
  for (const [part] of name.matchAll(/\[REDACTED\]|[^[\]<\\`]/gu)) {
    // Right behind a mask these would make a link or the target of one.
    const next = title.endsWith(MASK) && /[(:]/.test(part) ? ` ${part}` : part;
    left -= encoder.encode(next).length;
    if (left < 0) break;
    title += next;
  }
  return title.trim() || "노트";
}

/** Mask the source before formatting. The full preview checks the final title and filename. */
async function firstTitle(client: RpcClient, [source]: InsertSource[]): Promise<string> {
  const name = source?.kind === "task" ? source.label : `${source?.label ?? ""} 로그`;
  const masked = await maskedName(client, name);
  const title = asTitle(masked);
  if (title !== masked && (await maskedName(client, title)) !== title) throw new RpcError(SECRET_TITLE);
  return title;
}

/**
 * Shows `parcel` as it would go into the chosen place, and sends exactly what was shown. `onDone` gets the
 * path the daemon wrote to.
 */
export function useSending(parcel: Parcel, onDone: (path: string, detached: boolean) => void) {
  const { client } = useRpcSession();
  const [state, setState] = useState(() => opened({ kind: "new", folder: newNoteFolder(), title: "", template: null }));
  // Read right after a step, which the drawn state is not: a second press must find the first one.
  const now = useRef(state);
  const step = (event: SendEvent) => {
    now.current = stepOf(now.current, event);
    setState(now.current);
  };
  const [asking, setAsking] = useState(false);
  const busy = useRef(false);
  /** Of the preview asked for last: the answers of the others are dropped. */
  const serial = useRef(0);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  /** A new note has got the title it starts with. */
  const named = useRef(false);
  const unnamed = (place: InsertPlace) => place.kind === "new" && !named.current;

  const preview = async (): Promise<Seen> => {
    const { place, text, seen } = now.current;
    // Until the first answer the picked text itself goes out, and nobody has seen it.
    const what = seen ? { text, sources: [] } : { text: parcel.text, sources: await parcel.sources };
    return { place, ...(await client.call("notes.insert_preview", { place, ...what })) };
  };
  const look = async () => {
    clearTimeout(timer.current);
    const own = ++serial.current;
    const current = () => serial.current === own;
    try {
      const { place } = now.current;
      if (place.kind === "new" && unnamed(place)) {
        const title = await firstTitle(client, await parcel.sources);
        if (!current()) return;
        named.current = true;
        step({ type: "place", place: { ...place, title } });
      }
      const answer = await preview();
      if (current()) step({ type: "seen", seen: answer });
    } catch (error) {
      if (!current()) return;
      const problem = problemOf(error);
      if (problem.code === SECRET_TITLE) named.current = true;
      step({ type: "unseen", problem });
    }
  };
  // biome-ignore lint/correctness/useExhaustiveDependencies: step always reads the live state ref.
  useEffect(
    () =>
      client.onReset(() => {
        serial.current++;
        clearTimeout(timer.current);
        step({ type: "reset" });
      }),
    [client],
  );

  // biome-ignore lint/correctness/useExhaustiveDependencies: a parcel is looked at once, when its window opens.
  useEffect(() => {
    void look();
    return () => {
      serial.current += 1;
      clearTimeout(timer.current);
    };
  }, []);

  /** One request at a time, whatever is pressed meanwhile. */
  const once = async (run: () => Promise<void>) => {
    if (busy.current) return;
    busy.current = true;
    setAsking(true);
    try {
      await run();
    } finally {
      busy.current = false;
      setAsking(false);
    }
  };
  const insert = async (asked: InsertNote) => {
    try {
      const { path } = await client.call("notes.insert", asked);
      step({ type: "done" });
      onDone(path, !!now.current.detached);
    } catch (error) {
      step({ type: "failed", problem: problemOf(error) });
      // The place again, for its new version. The reason of the refusal stays on the screen.
      if (now.current.step === "looking") void look();
    }
  };

  return {
    state,
    /** The fields of a new note can be shown. */
    named: named.current,
    /** A request to write is on its way, or the preview before it. */
    asking,
    choose(place: InsertPlace) {
      serial.current += 1;
      clearTimeout(timer.current);
      if (place.kind === "new" && place.title === "[REDACTED]" && now.current.problem?.code === SECRET_TITLE) return;
      step({ type: "place", place });
      if (unnamed(place)) step({ type: "look" });
      if (complete(place) || unnamed(place)) timer.current = setTimeout(() => void look(), REST_MS);
    },
    write: (text: string) => step({ type: "text", text }),
    look() {
      step({ type: "look" });
      void look();
    },
    send: () =>
      void once(async () => {
        if (!canSend(now.current)) return;
        const { seen, text } = now.current;
        let shown = seen!;
        if (!agreed(now.current)) {
          const own = ++serial.current;
          step({ type: "check" });
          let next: Seen;
          try {
            next = await preview();
          } catch (error) {
            if (own === serial.current) step({ type: "unseen", problem: problemOf(error) });
            return;
          }
          if (own !== serial.current) return;
          if (!sameSeen({ ...shown, text }, next)) return step({ type: "differs", seen: next });
          shown = next;
        }
        const asked = requestOf(shown, operationId());
        step({ type: "send", asked, seen: shown });
        await insert(asked);
      }),
    /** Look up the very same operation without authorizing a first write. */
    again: () =>
      void once(async () => {
        const { asked } = now.current;
        if (asked) await insert({ ...asked, checkOnly: true });
      }),
    rewrite() {
      step({ type: "rewrite" });
      if (now.current.step === "looking") void look();
    },
  };
}
