import { isolateHistory } from "@codemirror/commands";
import { type EditorState, Transaction, type TransactionSpec } from "@codemirror/state";

/**
 * Ticks the check box whose `[` is at `at`, or clears it; without `checked` it turns over. One letter
 * changes, as one step of its own for the undo, and the cursor stays. `null` when no box is there.
 */
export function toggleTask(state: EditorState, at: number, checked?: boolean): TransactionSpec | null {
  const box = /^\[([ xX])\]$/.exec(state.sliceDoc(at, at + 3));
  if (!box) return null;
  const now = box[1] !== " ";
  if (checked === now) return {};
  return {
    changes: { from: at + 1, to: at + 2, insert: now ? " " : "x" },
    annotations: [Transaction.userEvent.of("input.check"), isolateHistory.of("full")],
  };
}
