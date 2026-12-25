import type { TextEdit } from "../../rpc/gen/rpc";
import { type Doc, type DocEvent, reduce, type Step, sameRev } from "./machine";
import type { DocumentsStore } from "./store";

export interface DocumentEditor {
  apply(id: string, text: string, edits?: readonly TextEdit[]): void;
  deferReload(id: string, text: string, resume: () => void): boolean;
}

/** Publish a clean disk base only when the editor can account for its text in the next edit. */
export function updateDocument(
  doc: Doc,
  event: DocEvent,
  editors: ReadonlySet<DocumentEditor>,
  get: () => DocumentsStore,
): Step {
  const reload = event.type === "diskLoaded" || event.type === "claimed";
  const step = reduce(doc, event);
  const next = step.doc;
  const superseded = event.type === "external" && !sameRev(event.rev, next.pendingReload?.rev);
  if (next.pendingReload && (reload || superseded || next.state !== "Clean")) {
    step.doc = { ...next, pendingReload: undefined };
  }
  if (!reload || next.state !== "Clean" || !next.diskRev || !step.effects.some((e) => e.type === "applyText"))
    return step;

  const pending = { rev: next.diskRev, text: next.text };
  const { id } = doc;
  const resume = () => {
    // A newer read, a local edit or closing the document may have superseded this one.
    const store = get();
    if (store.docs[id]?.pendingReload === pending) store.dispatch(id, { type: "diskLoaded", ...pending });
  };
  for (const editor of editors) {
    if (editor.deferReload(id, pending.text, resume)) {
      return {
        doc: { ...next, diskRev: doc.diskRev, text: doc.text, pendingReload: pending },
        effects: step.effects.filter((e) => e.type !== "applyText"),
      };
    }
  }
  return step;
}
