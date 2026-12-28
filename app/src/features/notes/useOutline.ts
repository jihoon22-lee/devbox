import { EditorState } from "@codemirror/state";
import { useEffect, useState } from "react";
import { type DocumentText, documentText, sameText } from "../documents/documentText";
import { activeEditors } from "../documents/editorStates";
import { editorText } from "../documents/editorText";
import type { Doc } from "../documents/machine";
import { useDocuments } from "../documents/store";
import { noteKey } from "./notePaths";
import { bodyOf, type Heading, headingAt, headingsWithin } from "./outline";

const QUIET_MS = 300;
/** How long one piece of parsing may hold the window. */
const SLICE_MS = 20;

/** Whether the text of the note is there: a document just made has none yet. */
export const textArrived = (doc: Doc | undefined): boolean =>
  !!doc && doc.state !== "Loading" && doc.state !== "Closed";

function textOf(path: string): DocumentText | undefined {
  const doc = useDocuments.getState().find(noteKey(path));
  return textArrived(doc) ? documentText(doc) : undefined;
}

/** The state to read `text` from: the editor's, which has parsed a part already, or one of its own. */
function stateOf(path: string, text: DocumentText): EditorState {
  const id = useDocuments.getState().find(noteKey(path))?.id;
  const shown = id ? activeEditors.get(id)?.state : undefined;
  if (typeof text !== "string") return shown?.doc === text.doc ? shown : EditorState.create({ doc: text.doc });
  return shown && editorText(shown) === text ? shown : EditorState.create({ doc: text });
}

/**
 * Where the entry `index` of `list` is now: the list can be older than the text. The kept place is
 * looked at first; the note is read again only when that heading is not there.
 */
export function headingNow(state: EditorState, list: readonly Heading[], index: number): Heading | undefined {
  const wanted = list[index];
  if (!wanted) return undefined;
  const body = bodyOf(state);
  if (headingAt(body, wanted.at, SLICE_MS)?.text === wanted.text) return wanted;
  const now = headingsWithin(body, 1000);
  // Not read in time: the best known place.
  if (!now) return { ...wanted, at: Math.min(wanted.at, state.doc.length) };
  const same = (heading: Heading) => heading.text === wanted.text;
  return (
    now.find((heading) => heading.at === wanted.at && same(heading)) ??
    // Headings of one text are told apart by their order.
    now.filter(same)[list.slice(0, index).filter(same).length]
  );
}

/**
 * The headings of an open note: at once when its text is there, then when typing has rested for
 * 300ms. Nothing is read while `enabled` is false. A long note is parsed in pieces.
 */
export function useOutline(path: string, enabled: boolean): Heading[] | undefined {
  const [result, setResult] = useState<{ path: string; list: Heading[] }>();
  useEffect(() => {
    if (!enabled) return;
    let read = textOf(path);
    let timer: ReturnType<typeof setTimeout> | undefined;
    const update = (text: DocumentText) => {
      const body = bodyOf(stateOf(path, text));
      const step = () => {
        const list = headingsWithin(body, SLICE_MS);
        if (list) setResult({ path, list });
        else timer = setTimeout(step, 0);
      };
      step();
    };
    if (read !== undefined) update(read);
    const off = useDocuments.subscribe(() => {
      const text = textOf(path);
      if (text === undefined || sameText(text, read)) return;
      const first = read === undefined;
      read = text;
      clearTimeout(timer);
      if (first) update(text);
      else timer = setTimeout(() => update(text), QUIET_MS);
    });
    return () => {
      off();
      clearTimeout(timer);
      setResult(undefined);
    };
  }, [path, enabled]);
  return enabled && result?.path === path ? result.list : undefined;
}
