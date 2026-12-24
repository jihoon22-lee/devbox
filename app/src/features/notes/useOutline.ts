import { markdownLanguage } from "@codemirror/lang-markdown";
import { ensureSyntaxTree, language, syntaxTree } from "@codemirror/language";
import { EditorState } from "@codemirror/state";
import { useEffect, useState } from "react";
import { activeEditors } from "../documents/editorStates";
import type { Doc } from "../documents/machine";
import { useDocuments } from "../documents/store";
import { noteKey } from "./notePaths";
import { type Heading, headings } from "./outline";

const QUIET_MS = 300;
/** How long one piece of parsing may hold the window. */
const SLICE_MS = 20;

/** Whether the text of the note is there: a document just made has none yet. */
export const textArrived = (doc: Doc | undefined): boolean =>
  !!doc && doc.state !== "Loading" && doc.state !== "Closed";

function textOf(path: string): string | undefined {
  const doc = useDocuments.getState().find(noteKey(path));
  return textArrived(doc) ? doc?.text : undefined;
}

/** The state to parse `text` in: the editor's, which has parsed a part already, or one of its own. */
function parsing(path: string, text: string): EditorState {
  const id = useDocuments.getState().find(noteKey(path))?.id;
  const shown = id ? activeEditors.get(id)?.state : undefined;
  // The editor loads its language a moment after the text.
  return shown?.facet(language) && shown.doc.toString() === text
    ? shown
    : EditorState.create({ doc: text, extensions: markdownLanguage });
}

/** Where the entry `index` of `list` is now: the list can be older than the text. */
export function headingNow(state: EditorState, list: readonly Heading[], index: number): Heading | undefined {
  const wanted = list[index];
  if (!wanted) return undefined;
  const parsed = state.facet(language) ? state : EditorState.create({ doc: state.doc, extensions: markdownLanguage });
  const tree = ensureSyntaxTree(parsed, parsed.doc.length, 1000) ?? syntaxTree(parsed);
  const now = headings(parsed, tree);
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
    const update = (text: string) => {
      const state = parsing(path, text);
      const step = () => {
        const tree = ensureSyntaxTree(state, state.doc.length, SLICE_MS);
        if (tree) setResult({ path, list: headings(state, tree) });
        else timer = setTimeout(step, 0);
      };
      step();
    };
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
