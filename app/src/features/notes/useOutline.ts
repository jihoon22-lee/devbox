import { markdownLanguage } from "@codemirror/lang-markdown";
import { type Language, language } from "@codemirror/language";
import { EditorState, type Text } from "@codemirror/state";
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

interface Completed {
  parser: Language["parser"];
  from: number;
  list: Heading[];
}

// At most one version per recent note. Neither the editor nor its immutable lines are kept alive.
const recent = new Map<string, WeakMap<Text | Doc, Completed>>();

function remember(path: string, lines: Text, version: Doc | undefined, entry: Completed) {
  recent.delete(path);
  const { list } = entry;
  if (list.length > 4096 || list.reduce((sum, h) => sum + h.text.length, 0) > 64 * 1024) return;
  const keys = new WeakMap<Text | Doc, Completed>([[lines, entry]]);
  if (version) keys.set(version, entry);
  recent.set(path, keys);
  if (recent.size > 4) recent.delete(recent.keys().next().value!);
}

/** Whether the text of the note is there: a document just made has none yet. */
export const textArrived = (doc: Doc | undefined): boolean =>
  !!doc && doc.state !== "Loading" && doc.state !== "Closed";

function textOf(path: string): DocumentText | undefined {
  const doc = useDocuments.getState().find(noteKey(path));
  return textArrived(doc) ? documentText(doc) : undefined;
}

/** The state to read `text` from: the editor's, which has parsed a part already, or one of its own. */
function stateOf(doc: Doc | undefined, text: DocumentText): EditorState {
  const shown = doc && activeEditors.get(doc.id)?.state;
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
      const doc = useDocuments.getState().find(noteKey(path));
      const state = stateOf(doc, text);
      // On first load the store can notify us before EditorHost builds its own Text. Only the
      // exact store version that supplied the string can bridge those two sets of lines.
      const version = typeof text === "string" && documentText(doc) === text ? doc : undefined;
      const keys = recent.get(path);
      const saved = keys?.get(state.doc) ?? (version && keys?.get(version));
      // bodyOf always parses the text after front matter with the standard Markdown parser.
      const source = saved?.from ? markdownLanguage : (state.facet(language) ?? markdownLanguage);
      if (saved?.parser === source.parser) {
        keys?.set(state.doc, saved);
        return setResult({ path, list: saved.list });
      }
      const body = bodyOf(state);
      const parser = body.parsed.facet(language)!.parser;
      const step = () => {
        const list = headingsWithin(body, SLICE_MS);
        if (!list) {
          timer = setTimeout(step, 0);
          return;
        }
        remember(path, state.doc, version, { parser, from: body.from, list });
        setResult({ path, list });
      };
      step();
    };
    if (read !== undefined) update(read);
    const off = useDocuments.subscribe(() => {
      const text = textOf(path);
      if (sameText(text, read)) return;
      const first = read === undefined;
      read = text;
      clearTimeout(timer);
      if (text === undefined) {
        recent.delete(path);
        setResult(undefined);
      } else if (first) update(text);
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
