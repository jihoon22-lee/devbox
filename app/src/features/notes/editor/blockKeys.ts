/** The keys that move, copy and delete a block, in the edit view only. */
import { ensureSyntaxTree, syntaxTree } from "@codemirror/language";
import { type EditorState, type Extension, Prec } from "@codemirror/state";
import type { Command } from "@codemirror/view";
import { composing, heldSinceComposing } from "../../documents/composition";
import { duplicate, move, remove } from "../blocks/move";
import type { Planned } from "../blocks/plan";
import { runBlock } from "../blocks/run";
import type { Unit } from "../blocks/unit";
import { frontEnd } from "../markdown/front";
import type { SyntaxNode } from "../markdown/language";
import { toggleTask } from "../taskBox";
import { textStart } from "./caret";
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
    { key: "Mod-Enter", run: tick },
    { key: "Backspace", run: backspace, shift: backspace },
  ]),
);
