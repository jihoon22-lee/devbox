import { Text } from "@codemirror/state";
import { useLayoutEffect, useRef, useState } from "react";
import { RpcError } from "../../rpc/client";
import type { RenderedNote } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { useRpcSession } from "../../rpc/RpcProvider";
import { useKeptRef } from "../../workbench/kept";
import { quiet } from "../documents/composition";
import { documentText, LARGE_NOTE_LENGTH, sameText } from "../documents/documentText";
import { activeEditors } from "../documents/editorStates";
import { editorText } from "../documents/editorText";
import { useDocuments } from "../documents/store";
import { type PictureState, readNote } from "./imageRefresh";
import { inTurn } from "./inTurn";
import { noteKey } from "./notePaths";
import { textArrived } from "./noteViews";
import { toggleTask } from "./taskBox";
import { useWhyLocked, whyLocked } from "./whyLocked";

/** A drawn note is that of one text: of the document `docId`, which was at `path` then. */
interface Drawing {
  docId: string;
  path: string;
  /** Follows a pressed box, so that the box alone changes and nothing is drawn again. */
  text: string;
  /** Preview only: compare a same-length edit against shared, immutable lines. */
  source?: Text;
  rendered: RenderedNote;
  checked: Map<number, boolean>;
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
const REUSE_LENGTH = 16 * 1024;

/** The open document at `path` when it is `docId` and has its text. */
function documentAt(path: string, docId: string | undefined) {
  const doc = useDocuments.getState().find(noteKey(path));
  return docId !== undefined && doc?.id === docId && textArrived(doc) ? doc : undefined;
}

function previewSource(docId: string, text: string) {
  if (text.length < LARGE_NOTE_LENGTH) return;
  const state = activeEditors.get(docId)?.state;
  if (state && state.doc.length === text.length && editorText(state) === text) return state.doc;
  // Newline normalization or a pending external edit can leave the editor
  // different from this drawing. Preserve the exact text sent to the renderer.
  return Text.of(text.split("\n"));
}

/**
 * The rendered Markdown (`notes.render`) of what the document `docId` holds, with the note's path so that
 * relative pictures are found. One request at a time. Within the mounted pane the reader can reuse
 * one large drawing across mode switches. Switching documents or disconnecting drops that reference.
 * `now`: the first request does not wait for a rest.
 */
export function useRendering(
  path: string,
  docId: string | undefined,
  { on = true, now = false }: { on?: boolean; now?: boolean } = {},
): Rendering {
  const { client, state } = useRpcSession();
  // A close and welcome can be batched into one commit with the same
  // daemon ID. The previous channel's picture check is no longer live.
  const generation = client.welcomeCount;
  const online = state === "ready";
  const [shown, setShown] = useState<{
    drawing?: Drawing;
    error?: { docId: string; path: string; text: string };
  }>({});
  const last = useRef<Drawing>(undefined);
  type Entry = { drawing: Drawing; client: typeof client; generation: number; pictures?: PictureState };
  const recent = useRef<Entry>(undefined);
  const offline = useKeptRef<Entry | undefined>(now ? "offline-reader" : "offline-preview", undefined);
  // Invalidate, cancel and start requests in the same commit. The first read can then run
  // while useNoteScreen measures the editor. Split previews still wait for a rest.
  useLayoutEffect(() => {
    const entry = recent.current;
    if (
      !online ||
      entry?.client !== client ||
      entry.generation !== generation ||
      entry.drawing.docId !== docId ||
      entry.drawing.path !== path
    ) {
      recent.current = undefined;
    }
    // A displayed note is still editable offline. Only its reuse across modes expires.
    if (last.current?.path !== path || last.current.docId !== docId) last.current = undefined;
  }, [docId, path, client, online, generation]);
  const ask = useRef<() => void>(undefined);

  useLayoutEffect(() => {
    if (!on || !docId) return;
    return () => {
      last.current = undefined;
      setShown({});
    };
  }, [on, docId]);

  useLayoutEffect(() => {
    if (!on || !docId) return;
    const read = () => documentAt(path, docId)?.text;
    // A tab switch unmounts the reader. While disconnected only the pane
    // that edited a task may restore its exact drawing, including those edits.
    const entry = offline.current;
    if (
      !online &&
      entry?.client === client &&
      entry.drawing.docId === docId &&
      entry.drawing.path === path &&
      entry.drawing.text === read()
    ) {
      last.current = entry.drawing;
      setShown({ drawing: entry.drawing });
      return;
    }
    offline.current = undefined;
    if (!online) return;
    let live = true;
    let requests: AbortController | undefined;
    let failed: string | undefined;
    const cached = recent.current?.drawing;
    const reuse = now && cached?.docId === docId && cached.path === path && cached.text === read() ? cached : undefined;
    // Reconnects refresh the drawing that stayed on screen while offline.
    let validate = last.current;
    if (reuse) {
      // Reopening an unchanged note still needs to check its local pictures.
      validate = reuse.text.includes("![") ? reuse : undefined;
      last.current = reuse;
      setShown({ drawing: reuse });
    }
    const turn = inTurn(REST_MS, () => {
      const text = read();
      if (text === undefined || text === failed || client.welcomeCount !== generation) return undefined;
      if (last.current !== validate && last.current?.text === text && last.current.path === path) {
        // Undo can restore the cached drawing after a different text failed.
        setShown((before) => (before.error ? { drawing: before.drawing } : before));
        return undefined;
      }
      const source = now ? undefined : previewSource(docId, text);
      // A cache hit needs no request. All calls in this turn belong to the same reader or preview.
      requests ??= new AbortController();
      const signal = requests.signal;
      const keep = now && text.length >= REUSE_LENGTH;
      const previous =
        validate && last.current === validate && recent.current?.drawing === validate && validate.text === text
          ? recent.current
          : undefined;
      const current = () =>
        live &&
        !signal.aborted &&
        client.welcomeCount === generation &&
        client.state === "ready" &&
        read() === text &&
        (!previous ||
          (recent.current === previous && last.current === previous.drawing && previous.drawing.text === text));
      return readNote(client, path, text, signal, keep && text.includes("!["), previous?.pictures, current).then(
        (reply) => {
          // The document can have ended, or another one come, in the meantime.
          if (
            !reply ||
            !live ||
            client.welcomeCount !== generation ||
            !documentAt(path, docId) ||
            (validate && !current())
          )
            return;
          if (reply === "current") {
            validate = undefined;
            setShown((before) => (before.error ? { drawing: before.drawing } : before));
            return;
          }
          const { rendered, pictures } = reply;
          if (
            validate?.text === text &&
            last.current === validate &&
            validate.rendered.html === rendered.html &&
            validate.rendered.mermaid.length === rendered.mermaid.length &&
            rendered.mermaid.every((source, i) => source === validate?.rendered.mermaid[i])
          ) {
            // Keep the section layout keyed by the original rendered object,
            // even if the daemon issued a replacement token for identical bytes.
            recent.current = keep ? { drawing: validate, client, generation, pictures } : undefined;
            validate = undefined;
            setShown((before) => (before.error ? { drawing: before.drawing } : before));
            return;
          }
          validate = undefined;
          last.current = { docId, path, text, source, rendered, checked: new Map() };
          recent.current = keep ? { drawing: last.current, client, generation, pictures } : undefined;
          setShown({ drawing: last.current });
        },
        (failure) => {
          // For a newer text the next request says how it goes, and after a lost connection the first one.
          if (!live || client.welcomeCount !== generation || read() !== text) return;
          const e = failure instanceof RpcError ? failure : new RpcError("internal");
          if (e.code === "connection_lost") return;
          failed = text;
          setShown((before) => ({
            ...before,
            error: { docId, path, text: messageText(e.code, e.detail, e.diagnosticId) },
          }));
        },
      );
    });
    ask.current = () => {
      failed = undefined;
      turn.changed(true);
    };
    let seen = documentText(documentAt(path, docId));
    if (seen !== undefined && (!reuse || validate)) turn.changed(now && !reuse);
    // Read from the store, not as a prop: a key typed draws nothing until the daemon answered.
    const off = useDocuments.subscribe(() => {
      const text = documentText(documentAt(path, docId));
      if (text === undefined || sameText(text, seen)) return;
      const arrived = seen === undefined;
      seen = text;
      failed = undefined;
      turn.changed(now && arrived);
    });
    return () => {
      live = false;
      off();
      turn.stop();
      ask.current = undefined;
      requests?.abort();
    };
  }, [client, generation, online, path, docId, on, now, offline]);

  // A move keeps the document and its reading position, but changes relative links and pictures.
  // Forget the old answer even if the note moves back before the next request finishes.
  const owner = shown.drawing ?? shown.error;
  const moved = owner && (owner.docId !== docId || owner.path !== path);
  if (moved) setShown({});
  const { drawing, error } = moved ? {} : shown;
  const why = useWhyLocked(path);
  const stale = useDocuments((docs) => {
    if (!drawing) return false;
    const text = documentText(docs.find(noteKey(path)));
    if (text === undefined || typeof text === "string") return text !== drawing.text;
    if (text.doc.length !== drawing.text.length) return true;
    return drawing.source ? !text.doc.eq(drawing.source) : text.text !== drawing.text;
  });
  return {
    drawing,
    error: error?.text,
    again: () => ask.current?.(),
    locked: why ?? (stale ? "" : undefined),
    onTask(at, checked) {
      const doc = documentAt(path, docId);
      const view = docId && activeEditors.get(docId);
      if (!drawing || drawing !== last.current || doc?.text !== drawing.text) return false;
      if (whyLocked(path) || !view || !quiet(view)) return false;
      const spec = toggleTask(view.state, at, checked);
      if (!spec) return false;
      const change = view.state.update(spec);
      // The DOM box changes immediately, but its serialized HTML still
      // holds the old check mark. Do not cache it under the edited text.
      recent.current = undefined;
      drawing.text = change.newDoc.toString();
      if (drawing.source) drawing.source = change.newDoc;
      drawing.checked.set(at, checked);
      if (!online) offline.current = { drawing, client, generation };
      view.dispatch(change);
      return true;
    },
  };
}
