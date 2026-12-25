/** The one slot an editor's optional extensions live in, and the net that keeps the text safe when they throw. */
import { isolateHistory, redo, redoSelection, undo, undoSelection } from "@codemirror/commands";
import {
  type Annotation,
  type AnnotationType,
  Compartment,
  type EditorSelection,
  type EditorState,
  type Extension,
  Facet,
  StateEffect,
  Transaction,
  type TransactionSpec,
} from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { codeColors } from "../../ui/code/theme";
import { fromStore } from "./editorExtensions";

/** One slot per editor. Empty means it holds `codeColors` only; a project file's editor is always empty. */
export const layerSlot = new Compartment();
/** Sent by an extension that caught its own failure and took the slot off; the host tells its screen. */
export const layerFailed = StateEffect.define<unknown>();

/** The document a state belongs to. A failure names it: the screen may show another one by then. */
export const documentId = Facet.define<string, string | undefined>({ combine: (values) => values[0] });

/** History bypasses transaction filters. Apply the active layer's selection limit
 * as a final, history-free transaction before drawing or caching the result. */
export const limitSelection = Facet.define<(state: EditorState) => EditorSelection | undefined>();
function limit(state: EditorState) {
  for (const constrain of state.facet(limitSelection)) {
    const selection = constrain(state);
    if (selection && !selection.eq(state.selection))
      return state.update({ selection, filter: false, annotations: Transaction.addToHistory.of(false) });
  }
}
const emptied = () => layerSlot.reconfigure(codeColors);

function isEmpty(state: EditorState): boolean {
  // A placeholder state has no slot at all.
  const content = layerSlot.get(state);
  return content === undefined || content === codeColors;
}

/** Matches the slot of a state that is not on screen yet. The same object when it already matches. */
export function withLayer(state: EditorState, layer: Extension | undefined): EditorState {
  const wanted = layer ?? codeColors;
  if (layerSlot.get(state) === wanted) return state;
  const next = state.update({ effects: layerSlot.reconfigure(wanted), filter: false }).state;
  return limit(next)?.state ?? next;
}

function kept<T>(tr: Transaction, type: AnnotationType<T>): Annotation<T>[] {
  const value = tr.annotation(type);
  return value === undefined ? [] : [type.of(value)];
}

function historyCommand(tr: Transaction) {
  switch (tr.annotation(Transaction.userEvent)) {
    case "undo":
      return undo;
    case "redo":
      return redo;
    case "select.undo":
      return undoSelection;
    case "select.redo":
      return redoSelection;
    default:
      return undefined;
  }
}

/** The same change again, on another state, with the slot emptied last. */
function again(state: EditorState, tr: Transaction): Transaction {
  // Only the command can recreate CodeMirror's private history annotation on the layer-free state.
  const command = historyCommand(tr);
  if (command) {
    let replayed: Transaction | undefined;
    command({
      state,
      dispatch: (next) => {
        replayed = next;
      },
    });
    if (replayed) return replayed;
  }
  const spec: TransactionSpec = {
    changes: tr.changes,
    selection: tr.selection,
    scrollIntoView: tr.scrollIntoView,
    effects: [...tr.effects, emptied()],
    annotations: [
      ...kept(tr, fromStore),
      ...kept(tr, Transaction.userEvent),
      ...kept(tr, Transaction.addToHistory),
      ...kept(tr, Transaction.remote),
      ...kept(tr, isolateHistory),
    ],
    // The filters have had their say: `changes` already holds what they made of it.
    filter: false,
  };
  return state.update(spec);
}

/** Whether neither end of the change has extensions, so that a failure is none of theirs. */
function bare(start: EditorState, transactions: readonly Transaction[]): boolean {
  if (!isEmpty(start)) return false;
  try {
    const last = transactions[transactions.length - 1];
    return !last || isEmpty(last.state);
  } catch {
    return false;
  }
}

/** Never anything of the note: only what was thrown. */
function report(failed: (error: unknown) => void, error: unknown) {
  console.error("note editor", error);
  failed(error);
}

/** Stands for `editor.update` in `dispatchTransactions`. After "rebuilt" no update listener has run. */
export function updateSafely(
  view: EditorView,
  transactions: readonly Transaction[],
  failed: (error: unknown) => void,
): "ok" | "again" | "rebuilt" {
  const start = view.state;
  const focused = view.hasFocus;
  try {
    const last = transactions.at(-1);
    const extra = last && limit(last.state);
    view.update(extra ? [...transactions, extra] : transactions);
    return "ok";
  } catch (error) {
    const first = transactions[0];
    if (!first || first.startState !== start || bare(start, transactions)) throw error;
    // Nothing was touched yet, so the same change goes through without the extensions and a composition goes on.
    if (view.state === start && transactions.length === 1 && !historyCommand(first)) {
      view.update([again(start, first)]);
      report(failed, error);
      return "again";
    }
    // The screen is half drawn: build the state again and draw all of it.
    let state = withLayer(start, undefined);
    for (const tr of transactions) state = again(state, tr).state;
    view.setState(state);
    if (focused) view.focus();
    if (transactions.some((tr) => tr.scrollIntoView))
      view.dispatch({ effects: EditorView.scrollIntoView(view.state.selection.main) });
    report(failed, error);
    return "rebuilt";
  }
}

/** Stands for `view.setState`. A state that cannot be shown is shown again with the slot empty. */
export function setStateSafely(view: EditorView, state: EditorState, failed: (error: unknown) => void): void {
  const focused = view.hasFocus;
  try {
    view.setState(limit(state)?.state ?? state);
  } catch (error) {
    if (isEmpty(state)) throw error;
    view.setState(withLayer(state, undefined));
    if (focused) view.focus();
    report(failed, error);
  }
}
