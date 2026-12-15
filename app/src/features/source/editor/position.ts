import type { EditorState } from "@codemirror/state";

/** Only the caret offset and scroll coordinates are persisted. No editor state or selection text. */
export interface FilePosition {
  head: number;
  top: number;
  left: number;
}

export function caretOffset(state: EditorState, offset: number) {
  const head = Math.min(offset, state.doc.length);
  if (head > 0 && head < state.doc.length) {
    // Either an external edit or a URL can put the supplied UTF-16 offset
    // inside a surrogate pair. Check only the units adjacent to the caret.
    const pair = state.doc.sliceString(head - 1, head + 1);
    if ((pair.codePointAt(0) ?? 0) > 0xffff) return head - 1;
  }
  return head;
}

export function validPosition(value: unknown): FilePosition | undefined {
  if (!value || typeof value !== "object") return;
  const { head, top, left } = value as Record<string, unknown>;
  if (typeof head !== "number" || !Number.isSafeInteger(head) || head < 0) return;
  if (typeof top !== "number" || !Number.isFinite(top) || top < 0 || top > 50_000_000) return;
  if (typeof left !== "number" || !Number.isFinite(left) || left < 0 || left > 50_000_000) return;
  return { head, top, left };
}
