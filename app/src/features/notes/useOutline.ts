import { markdownLanguage } from "@codemirror/lang-markdown";
import { EditorState } from "@codemirror/state";
import { useEffect, useState } from "react";
import type { Doc } from "../documents/machine";
import { useDocuments } from "../documents/store";
import { noteKey } from "./notePaths";
import { type Heading, headings } from "./outline";

const QUIET_MS = 300;

/** Whether the text of the note is there: a document just made has none yet. */
export const textArrived = (doc: Doc | undefined): boolean =>
  !!doc && doc.state !== "Loading" && doc.state !== "Closed";

function textOf(path: string): string | undefined {
  const doc = useDocuments.getState().find(noteKey(path));
  return textArrived(doc) ? doc?.text : undefined;
}

function outline(text: string): Heading[] {
  const state = EditorState.create({ doc: text });
  // Parsed here, whole: the editor's own tree may not reach the end yet, or have no language yet.
  return headings(state, markdownLanguage.parser.parse(state.doc.toString()));
}

/**
 * The headings of an open note: at once when its text is there, then when typing has rested for
 * 300ms. Nothing is read while `enabled` is false.
 */
export function useOutline(path: string, enabled: boolean): Heading[] | undefined {
  const [result, setResult] = useState<{ path: string; list: Heading[] }>();
  useEffect(() => {
    if (!enabled) return;
    let read = textOf(path);
    let timer: ReturnType<typeof setTimeout> | undefined;
    const update = (text: string) => setResult({ path, list: outline(text) });
    if (read !== undefined) update(read);
    const off = useDocuments.subscribe(() => {
      const text = textOf(path);
      if (text === undefined || text === read) return;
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
