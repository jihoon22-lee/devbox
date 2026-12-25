import type { EditorState, Transaction } from "@codemirror/state";
import { frontEnd } from "../markdown/front";
import { field } from "./guard";

/** Whether the front matter may have begun or ended with this change. Reads the changed lines only. */
function changed(before: number, tr: Transaction): boolean {
  const { newDoc } = tr;
  let found = false;
  tr.changes.iterChangedRanges((from, _, fromB, toB) => {
    if (found) return;
    // In or right behind the front matter. It is short, and so is reading it again.
    if (before && from <= before) found = true;
    else if (before) return;
    else {
      const first = newDoc.lineAt(fromB).number;
      const last = newDoc.lineAt(toB).number;
      found = first === 1;
      for (let number = first; !found && number <= last; number++) found = newDoc.line(number).text === "---";
    }
  });
  return found;
}

/** `frontEnd` of the note. */
export const front = field<number>({
  create: (state) => frontEnd(state.doc),
  update: (value, tr) => (tr.docChanged && changed(value, tr) ? frontEnd(tr.newDoc) : value),
  empty: 0,
  moved: (value, changes) => changes.mapPos(value),
});

/** Block commands also run on states without the edit view. */
export const bodyStart = (state: EditorState) => state.field(front, false) ?? frontEnd(state.doc);
