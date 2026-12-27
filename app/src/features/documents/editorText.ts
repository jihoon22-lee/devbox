import { type ChangeSet, type EditorState, Facet, Text } from "@codemirror/state";
import type { ViewUpdate } from "@codemirror/view";

/**
 * One replaceable string per document, shared by its successive editor states. Keeping strings
 * on the states or in the undo history would keep an entire document for each keystroke.
 */
interface Buffer {
  current?: { doc: Text; text: string };
}
const buffer = Facet.define<Buffer, Buffer | undefined>({ combine: (values) => values[0] });

/** Build the two representations together, with the same LF and UTF-16 offsets. */
export function initialText(source: string) {
  const text = source.includes("\r") ? source.replace(/\r\n?/g, "\n") : source;
  const doc = Text.of(text.split("\n"));
  return { doc, extension: buffer.of({ current: { doc, text } }) };
}

/** Visible text only. A store write that must include held outside changes uses fullText. */
export function editorText(state: EditorState): string {
  const saved = state.facet(buffer)?.current;
  return saved?.doc === state.doc ? saved.text : state.doc.toString();
}

export function forgetText(state: EditorState) {
  const slot = state.facet(buffer);
  if (slot) slot.current = undefined;
}

/** ViewUpdate composes all transactions into one change from startState, including undo and redo. */
function splice(source: string, changes: ChangeSet, length: number): string | undefined {
  if (changes.length !== source.length || changes.newLength !== length) return;
  let left = 0;
  let right = 0;
  let valid = true;
  const pieces: string[] = [];
  changes.iterChanges((from, to, after, end, inserted) => {
    if (
      !valid ||
      from < left ||
      to < from ||
      to > source.length ||
      after - right !== from - left ||
      end - after !== inserted.length ||
      end > length
    ) {
      valid = false;
      return;
    }
    pieces.push(source.slice(left, from), inserted.toString());
    left = to;
    right = end;
  });
  if (!valid || source.length - left !== length - right) return;
  pieces.push(source.slice(left));
  // Join once, even for a single insertion, so an append cannot retain a chain of old strings.
  const next = pieces.join("");
  return next.length === length ? next : undefined;
}

type Update = Pick<ViewUpdate, "state" | "startState" | "changes" | "transactions">;

/** Equal lengths do not identify the version an edit was made against. */
function follows(saved: Text, { startState, state, transactions }: Update) {
  if (saved !== startState.doc) return false;
  let before = saved;
  for (const tr of transactions) {
    if (tr.startState.doc !== before) return false;
    before = tr.newDoc;
  }
  return before === state.doc;
}

export function editedText(update: Update): string {
  const { state, changes } = update;
  const slot = state.facet(buffer);
  const saved = slot?.current;
  const { doc } = state;
  // An inactive document or a rebuilt editor can have changed without an update listener.
  const next = saved && follows(saved.doc, update) ? splice(saved.text, changes, doc.length) : undefined;
  const text = next ?? doc.toString();
  if (slot) slot.current = { doc, text };
  return text;
}
