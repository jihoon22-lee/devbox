/** The keys that move, copy, indent and delete a block and that open its menu, in the edit view only. */
import { ensureSyntaxTree, syntaxTree } from "@codemirror/language";
import { type EditorState, type Extension, Prec } from "@codemirror/state";
import type { Command, EditorView } from "@codemirror/view";
import { composing, heldSinceComposing } from "../../documents/composition";
import { level } from "../blocks/level";
import { duplicate, move, remove } from "../blocks/move";
import type { Planned } from "../blocks/plan";
import { blockItems, boxOf, ends, refused, runBlock, selected } from "../blocks/run";
import { type Unit, unitAt } from "../blocks/unit";
import { frontEnd } from "../markdown/front";
import type { SyntaxNode } from "../markdown/language";
import { toggleTask } from "../taskBox";
import { inCode, textStart } from "./caret";
import { keys, later, noteHost, on } from "./guard";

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
    const { first, last } = ends(state);
    const units = one === "many" ? [unitAt(state, first.from), unitAt(state, last.from)] : [one];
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
  const box = boxOf(item);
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

/** Left of the line with the cursor and under it, or as near as the screen has it. */
function underLine(view: EditorView, unit: Unit): { x: number; y: number } {
  const { state } = view;
  const line = state.doc.lineAt(Math.max(unit.from, Math.min(state.selection.main.head, unit.to)));
  const { left, top, bottom } = view.scrollDOM.getBoundingClientRect();
  const under = view.documentTop + view.lineBlockAt(line.from).bottom;
  return { x: view.coordsAtPos(line.from, 1)?.left ?? left, y: Math.max(top, Math.min(under, bottom)) };
}

/** Opens the menu of the block that the cursor is in, or says why not. False when there is no block to open it for. */
export function openBlockMenu(view: EditorView): boolean {
  const { state } = view;
  if (composing(view) || heldSinceComposing(view)) return true;
  const unit = selected(state);
  if (!unit || (state.readOnly && (typeof unit === "string" || unit.kind !== "FencedCode"))) return false;
  if (unit === "unread" || unit === "many") return refused(view, unit);
  if (unit.kind === "front") return refused(view, "front");
  const items = blockItems(view, unit);
  if (!items.length) return false;
  state.facet(noteHost)?.menu(underLine(view, unit), items);
  return true;
}

/** The menu of the browser comes with the press of the key or, on Windows, right behind its release. */
let awaited = () => {};
const menuKey: Command = (view) => {
  if (!openBlockMenu(view)) return false;
  awaited();
  const ends = [
    on<MouseEvent>(view, document, "contextmenu", (event) => {
      if (event.button !== 2) event.preventDefault();
    }),
    on<KeyboardEvent>(view, document, "keyup", ({ key }) => {
      if (key === "ContextMenu" || key === "F10") later(view, awaited);
    }),
    on(view, window, "blur", () => awaited()),
  ];
  awaited = () => {
    for (const off of ends.splice(0)) off();
  };
  return true;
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
    { key: "ContextMenu", run: menuKey },
    { key: "Shift-F10", run: menuKey },
    { key: "Backspace", run: backspace, shift: backspace },
  ]),
);
