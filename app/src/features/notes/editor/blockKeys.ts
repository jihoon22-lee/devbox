/** The keys that move, copy, indent and delete a block, in the edit view only. */
import { ensureSyntaxTree, syntaxTree } from "@codemirror/language";
import { type EditorState, type Extension, Prec } from "@codemirror/state";
import type { Command } from "@codemirror/view";
import { composing, heldSinceComposing } from "../../documents/composition";
import { level } from "../blocks/level";
import { duplicate, move, remove } from "../blocks/move";
import type { Planned } from "../blocks/plan";
import { runBlock, selected } from "../blocks/run";
import { type Unit, unitAt } from "../blocks/unit";
import { frontEnd } from "../markdown/front";
import type { SyntaxNode } from "../markdown/language";
import { toggleTask } from "../taskBox";
import { inCode, textStart } from "./caret";
import { keys } from "./guard";

const block =
  (command: (state: EditorState, unit: Unit) => Planned): Command =>
  (view) =>
    runBlock(view, command);

/** The copy goes above to the eye: the cursor stays in the block that it is in. */
const duplicateAbove = (state: EditorState, unit: Unit): Planned => {
  const planned = duplicate(state, unit);
  return "refused" in planned ? planned : { ...planned, spec: { ...planned.spec, selection: undefined } };
};

/** Only on a list item. In its code and everywhere else the key does what it does without the edit view. */
const leveled =
  (dir: 1 | -1): Command =>
  (view) => {
    const { state } = view;
    const { from, to } = state.selection.main;
    const one = selected(state);
    const units = one === "many" ? [unitAt(state, from), unitAt(state, to)] : [one];
    const item = units.some((unit) => unit === "unread" || unit?.item);
    if (!item || (inCode(state, from) && inCode(state, to))) return false;
    return runBlock(view, (state, unit) => level(state, unit, dir));
  };

/** Ticks the box of the item that the cursor is in, whatever else is selected. */
const tick: Command = (view) => {
  const { state } = view;
  const { head } = state.selection.main;
  const line = state.doc.lineAt(head);
  if (head < frontEnd(state.doc)) return false;
  const tree = ensureSyntaxTree(state, line.to, 50) ?? syntaxTree(state);
  let item: SyntaxNode | null = tree.resolveInner(Math.max(head, textStart(state, head)), -1);
  while (item && item.name !== "ListItem") item = item.parent;
  const box = item?.getChild("Task")?.getChild("TaskMarker");
  if (!box) return false;
  const change = state.readOnly || composing(view) || heldSinceComposing(view) ? null : toggleTask(state, box.from);
  if (change) view.dispatch(change);
  return true;
};

/** Behind the front matter Backspace would put text on the line that ends it, and all of it would be text. */
const backspace: Command = ({ state }) => {
  const { empty, head } = state.selection.main;
  const line = state.doc.lineAt(head);
  return empty && !!head && head === line.from && !!line.length && head === frontEnd(state.doc);
};

export const blockKeys: Extension = Prec.high(
  keys([
    { key: "Alt-ArrowUp", run: block((state, unit) => move(state, unit, -1)), shift: block(duplicateAbove) },
    { key: "Alt-ArrowDown", run: block((state, unit) => move(state, unit, 1)), shift: block(duplicate) },
    { key: "Shift-Mod-k", run: block(remove) },
    // Tab leaves the editor for two seconds after Esc: CodeMirror does not ask for its keys then.
    { key: "Tab", run: leveled(1), shift: leveled(-1) },
    { key: "Mod-]", run: leveled(1) },
    { key: "Mod-[", run: leveled(-1) },
    { key: "Mod-Enter", run: tick },
    { key: "Backspace", run: backspace, shift: backspace },
  ]),
);
