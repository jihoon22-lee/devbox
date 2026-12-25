/** Runs a command on the block that is selected, or on the one a handle or a menu was opened for. */
import type { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { composing, heldSinceComposing } from "../../documents/composition";
import { noteHost } from "../editor/guard";
import { held, type Planned, type Refusal, refusalText } from "./plan";
import { type Unit, unitAt } from "./unit";

/** A block as it was when its handle was drawn. */
export interface SeenBlock {
  docId: string;
  from: number;
  text: string;
}

/** What the user can do about it in the source view. */
const TO_SOURCE: ReadonlySet<Refusal> = new Set(["openFence", "sameLine", "many", "differs"]);

/** The one block with all that is selected. Blank lines around it, and the line after three clicks, do not count. */
export function selected(state: EditorState): Unit | null | "unread" | "many" {
  const { doc, selection } = state;
  const from = Math.min(...selection.ranges.map((range) => range.from));
  const to = Math.max(...selection.ranges.map((range) => range.to));
  let first = doc.lineAt(from);
  let last = doc.lineAt(to);
  if (to > from && to === last.from) last = doc.line(last.number - 1);
  while (first.number < last.number && !first.text.trim()) first = doc.line(first.number + 1);
  while (first.number < last.number && !last.text.trim()) last = doc.line(last.number - 1);
  const unit = unitAt(state, first.from);
  return unit && unit !== "unread" && last.from > unit.to ? "many" : unit;
}

function refused(view: EditorView, why: Refusal): true {
  if (why !== "still") view.state.facet(noteHost)?.say(refusalText[why], TO_SOURCE.has(why));
  return true;
}

/**
 * Makes the one change that `command` plans, or says why it is not made. Always true: the key is never left to
 * another command. `seen`: the command was not called from the text, so the cursor stays where it is.
 */
export function runBlock(
  view: EditorView,
  command: (state: EditorState, unit: Unit) => Planned,
  seen?: SeenBlock,
): boolean {
  const { state } = view;
  if (state.readOnly || composing(view) || heldSinceComposing(view)) return true;
  if (seen && state.facet(noteHost)?.docId() !== seen.docId) return refused(view, "changed");
  const unit = seen ? (seen.from > state.doc.length ? null : unitAt(state, seen.from)) : selected(state);
  if (unit === "unread" || unit === "many") return refused(view, unit);
  if (seen && (!unit || state.sliceDoc(unit.from, unit.to) !== seen.text)) return refused(view, "changed");
  if (!unit) return true;
  const planned = command(state, unit);
  if ("refused" in planned) return refused(view, planned.refused);
  const { spec, at } = planned;
  if (!seen) {
    view.dispatch(spec);
    return true;
  }
  const set = state.changes(spec.changes);
  view.dispatch({
    ...spec,
    selection: spec.userEvent?.startsWith("move") ? spec.selection : held(state, set),
    scrollIntoView: false,
    effects: EditorView.scrollIntoView(at ?? set.mapPos(unit.from, 1)),
  });
  return true;
}
