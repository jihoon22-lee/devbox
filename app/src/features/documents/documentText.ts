import type { Text } from "@codemirror/state";
import type { Doc } from "./machine";

/** The threshold is in UTF-16 code units, like the editor offsets. */
export const LARGE_NOTE_LENGTH = 64 * 1024;

/** The editor owns immutable lines. Consumers that need a string can still read it synchronously. */
export interface EditorSnapshot {
  readonly doc: Text;
  readonly text: string;
  readonly cached?: string;
}
export type DocumentText = string | EditorSnapshot;

type Fields = Omit<Doc, "text">;
const pending = new WeakMap<Doc, { fields: Fields; source: EditorSnapshot }>();

function withoutText({ text: _, ...fields }: Doc): Fields {
  return fields;
}

/** Spreading a document runs its text getter. Carry just its fields to the next edit instead. */
export function editedDocument(
  previous: Doc,
  source: DocumentText,
  patch: Pick<Doc, "state" | "typed" | "editSeq" | "closeRequested"> | Pick<Doc, "submitted" | "serverJournal">,
): Doc {
  const known = pending.get(previous);
  if (typeof source === "string") return { ...(known?.fields ?? previous), ...patch, text: source };
  const fields = { ...(known?.fields ?? withoutText(previous)), ...patch };
  const next = {
    ...fields,
    get text() {
      return source.text;
    },
  };
  pending.set(next, { fields, source });
  return next;
}

export const documentText = (doc?: Doc) => doc && (pending.get(doc)?.source ?? doc.text);

/** The user can type again before a journal write returns. Its reply
 * updates the receipt only. Keep the newer lines lazy for the next write. */
export function journalAcknowledged(doc: Doc, seq: number) {
  return editedDocument(doc, pending.get(doc)?.source ?? doc.text, {
    submitted: undefined,
    serverJournal: { seq, origin: doc.journalOrigin },
  });
}

/** Metadata updates (e.g. journal acknowledgement) can copy the already materialized string. */
const comparable = (text?: DocumentText) => (typeof text === "object" ? (text.cached ?? text) : text);
export const sameText = (a?: DocumentText, b?: DocumentText) => comparable(a) === comparable(b);
