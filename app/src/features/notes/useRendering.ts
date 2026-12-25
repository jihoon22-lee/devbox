import { useEffect, useRef, useState } from "react";
import { RpcError } from "../../rpc/client";
import type { RenderedNote } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { useRpcSession } from "../../rpc/RpcProvider";
import { quiet } from "../documents/composition";
import { activeEditors } from "../documents/editorStates";
import { useDocuments } from "../documents/store";
import { inTurn } from "./inTurn";
import { noteKey } from "./notePaths";
import { toggleTask } from "./taskBox";
import { textArrived } from "./useOutline";
import { useWhyLocked, whyLocked } from "./whyLocked";

/** A drawn note is that of one text: of the document `docId`, which was at `path` then. */
interface Drawing {
  docId: string;
  path: string;
  /** Follows a pressed box, so that the box alone changes and nothing is drawn again. */
  text: string;
  rendered: RenderedNote;
}

export interface Rendering {
  /** The last answer. It can be older than the text of the note: then its boxes are off until the next one. */
  drawing?: Drawing;
  error?: string;
  /** Asks again after an error. */
  again(): void;
  /** Why no box can be pressed; empty when only the next drawing is waited for. */
  locked?: string;
  /** Presses the box at `at`. False when it could not be. */
  onTask(at: number, checked: boolean): boolean;
}

const REST_MS = 250;

/** The open document at `path` when it is `docId` and has its text. */
function documentAt(path: string, docId: string | undefined) {
  const doc = useDocuments.getState().find(noteKey(path));
  return docId !== undefined && doc?.id === docId && textArrived(doc) ? doc : undefined;
}

/**
 * The rendered Markdown (`notes.render`) of what the document `docId` holds, with the note's path so that
 * relative pictures are found. One request at a time; nothing is kept once it is off or the document went,
 * for a drawing can be several MiB. `now`: the first request does not wait for a rest.
 */
export function useRendering(
  path: string,
  docId: string | undefined,
  { on = true, now = false }: { on?: boolean; now?: boolean } = {},
): Rendering {
  const { client, state } = useRpcSession();
  const online = state === "ready";
  const [shown, setShown] = useState<{ drawing?: Drawing; error?: { docId: string; text: string } }>({});
  const last = useRef<Drawing>(undefined);
  const ask = useRef<() => void>(() => {});

  useEffect(() => {
    if (!on || !docId) return;
    return () => {
      last.current = undefined;
      setShown({});
    };
  }, [on, docId]);

  useEffect(() => {
    if (!on || !online || !docId) return;
    let live = true;
    let failed: string | undefined;
    const read = () => documentAt(path, docId)?.text;
    const turn = inTurn(REST_MS, () => {
      const text = read();
      if (text === undefined || text === failed) return undefined;
      if (last.current?.text === text && last.current.path === path) {
        // Undo can restore the cached drawing after a different text failed.
        setShown((before) => (before.error ? { drawing: before.drawing } : before));
        return undefined;
      }
      return client.call("notes.render", { path, text }).then(
        (rendered) => {
          // The document can have ended, or another one come, in the meantime.
          if (!live || read() === undefined) return;
          last.current = { docId, path, text, rendered };
          setShown({ drawing: last.current });
        },
        (failure) => {
          // For a newer text the next request says how it goes, and after a lost connection the first one.
          if (!live || read() !== text) return;
          const e = failure instanceof RpcError ? failure : new RpcError("internal");
          if (e.code === "connection_lost") return;
          failed = text;
          setShown((before) => ({ ...before, error: { docId, text: messageText(e.code, e.detail, e.diagnosticId) } }));
        },
      );
    });
    ask.current = () => {
      failed = undefined;
      turn.changed(true);
    };
    let seen = read();
    if (seen !== undefined) turn.changed(now);
    // Read from the store, not as a prop: a key typed draws nothing until the daemon answered.
    const off = useDocuments.subscribe(() => {
      const text = read();
      if (text === undefined || text === seen) return;
      const arrived = seen === undefined;
      seen = text;
      failed = undefined;
      turn.changed(now && arrived);
    });
    return () => {
      live = false;
      off();
      turn.stop();
    };
  }, [client, online, path, docId, on, now]);

  const drawing = shown.drawing?.docId === docId ? shown.drawing : undefined;
  const why = useWhyLocked(path);
  const stale = useDocuments((docs) => !!drawing && docs.find(noteKey(path))?.text !== drawing.text);
  return {
    drawing,
    error: shown.error?.docId === docId ? shown.error?.text : undefined,
    again: () => ask.current(),
    locked: why ?? (stale ? "" : undefined),
    onTask(at, checked) {
      const doc = documentAt(path, docId);
      const view = docId && activeEditors.get(docId);
      if (!drawing || drawing !== last.current || doc?.text !== drawing.text) return false;
      if (whyLocked(path) || !view || !quiet(view)) return false;
      const spec = toggleTask(view.state, at, checked);
      if (!spec) return false;
      const change = view.state.update(spec);
      drawing.text = change.newDoc.toString();
      view.dispatch(change);
      return true;
    },
  };
}
