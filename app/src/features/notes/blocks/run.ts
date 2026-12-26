/** Runs a command on the block that is selected, or on the one a handle or a menu was opened for. */
import type { EditorState, Line, StateEffect, TransactionSpec } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import type { MenuItem } from "../../../ui";
import { composing, heldSinceComposing } from "../../documents/composition";
import { closedAt, foldsOver, hiddenAt } from "../editor/blocks";
import { body, fence } from "../editor/drawn/code";
import { foldAt, folding, setFold } from "../editor/folds";
import { noteHost } from "../editor/guard";
import { held as focused, heldElement, hold } from "../editor/held";
import { cellStep, point } from "../editor/table/history";
import { grids, indexOf } from "../editor/table/keys";
import { cellAt, readTable } from "../editor/table/read";
import type { SyntaxNode } from "../markdown/language";
import { toggleTask } from "../taskBox";
import { type BlockKind, convert, kindsFor } from "./convert";
import { blockEntries } from "./entries";
import { level } from "./level";
import { duplicate, move, remove } from "./move";
import { held, type Planned, type Refusal, refusalText } from "./plan";
import { type Unit, unitAt } from "./unit";

/** A block as it was when its handle was drawn or its menu opened. */
export interface SeenBlock {
  docId: string;
  from: number;
  text: string;
}
export const seenNow = (state: EditorState, { from, to }: Unit): SeenBlock => ({
  docId: state.facet(noteHost)?.docId() ?? "",
  from,
  text: state.sliceDoc(from, to),
});

/** What the user can do about it in the source view. */
const TO_SOURCE: ReadonlySet<Refusal> = new Set(["openFence", "sameLine", "many", "differs"]);

/** The first and the last line that are selected. Blank lines around, and the line after three clicks, do not count. */
export function ends({ doc, selection }: EditorState): { first: Line; last: Line } {
  const from = Math.min(...selection.ranges.map((range) => range.from));
  const to = Math.max(...selection.ranges.map((range) => range.to));
  let first = doc.lineAt(from);
  let last = doc.lineAt(to);
  if (to > from && to === last.from) last = doc.line(last.number - 1);
  while (first.number < last.number && !first.text.trim()) first = doc.line(first.number + 1);
  while (first.number < last.number && !last.text.trim()) last = doc.line(last.number - 1);
  return { first, last };
}

/** The one block with all that is selected. */
export function selected(state: EditorState): Unit | null | "unread" | "many" {
  const place = state.field(focused, false);
  if (place) {
    const { main, ranges } = state.selection;
    if (!main.empty || ranges.length !== 1 || main.head !== place.from) return null;
    const block = unitAt(state, place.from);
    return block &&
      block !== "unread" &&
      block.from === place.from &&
      (block.kind === "Table" || (block.kind === "FencedCode" && closedAt(state, place.from)))
      ? block
      : null;
  }
  const { first, last } = ends(state);
  const unit = unitAt(state, first.from);
  return unit && unit !== "unread" && last.from > unit.to ? "many" : unit;
}

/** Says why nothing is done. True, like a key that has been handled. */
export function refused(view: EditorView, why: Refusal): true {
  if (why !== "still") view.state.facet(noteHost)?.say(refusalText[why], TO_SOURCE.has(why));
  return true;
}

/**
 * Unfolds what a block that is moved would be hidden in. A heading comes unfolded itself, whichever of two
 * that change places is taken out of the text. `at`: where the block is then.
 */
function shown(state: EditorState, spec: TransactionSpec, { kind }: Unit, at: number): StateEffect<unknown>[] {
  if (!spec.userEvent?.startsWith("move")) return [];
  return foldsOver(state.update(spec).state, at)
    .filter((fold) => fold.at !== at || kind.startsWith("ATX"))
    .map((fold) => setFold.of({ at: fold.at, closed: false }));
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
  const open = composing(view);
  // The key that closes a syllable does nothing else. A menu and a handle are not called by it, and say why.
  if (state.readOnly || (!seen && (open || heldSinceComposing(view)))) return true;
  if (open) return refused(view, "composing");
  if (seen && state.facet(noteHost)?.docId() !== seen.docId) return refused(view, "changed");
  const unit = seen ? (seen.from > state.doc.length ? null : unitAt(state, seen.from)) : selected(state);
  if (unit === "unread" || unit === "many") return refused(view, unit);
  if (seen && (!unit || state.sliceDoc(unit.from, unit.to) !== seen.text)) return refused(view, "changed");
  if (!unit) return true;
  const planned = command(state, unit);
  if ("refused" in planned) return refused(view, planned.refused);
  const { spec } = planned;
  const set = state.changes(spec.changes);
  const at = planned.at ?? set.mapPos(unit.from, 1);
  const effects = shown(state, spec, unit, at);
  const here = state.field(focused, false);
  if (here?.from === unit.from && unit.kind === "Table") {
    const table = readTable(state.sliceDoc(unit.from, unit.to));
    if (typeof table !== "string") {
      const dom = heldElement(view);
      const box = dom && grids.get(dom)?.current;
      // Several missing cells in a short row share the same source offset.
      const column = box?.isConnected ? indexOf(box).column : cellAt(table, here.at - here.from).column;
      const before = point(table, here, column ?? 0);
      effects.push(
        cellStep(
          before,
          spec.userEvent === "delete.block" ? null : { ...before, from: spec.selection ? at : unit.from },
        ),
      );
    }
  }
  if (here?.from === unit.from && (spec.userEvent?.startsWith("move") || spec.userEvent === "input.block.duplicate")) {
    const from = spec.selection ? at : unit.from;
    effects.push(hold.of({ from, at: from + here.at - unit.from }));
    view.dispatch({ ...spec, selection: { anchor: from }, effects });
    return true;
  }
  if (!seen || here?.from === unit.from) {
    view.dispatch({ ...spec, effects });
    return true;
  }
  view.dispatch({
    ...spec,
    selection: spec.userEvent?.startsWith("move") ? spec.selection : held(state, set),
    scrollIntoView: false,
    effects: [...effects, EditorView.scrollIntoView(at)],
  });
  return true;
}

/** Folds the block, or unfolds it. Nothing of the note is changed, so this is done to one that is only read too. */
function runFold(view: EditorView, seen: SeenBlock, closed: boolean) {
  const { state } = view;
  const { docId, from, text } = seen;
  const same = state.facet(noteHost)?.docId() === docId && state.sliceDoc(from, from + text.length) === text;
  const fold = same ? foldAt(state, from) : null;
  if (!fold) refused(view, "changed");
  else view.dispatch(folding(state, fold, closed));
}

/** The box of a task. */
export const boxOf = (item: SyntaxNode | null) => item?.getChild("Task")?.getChild("TaskMarker");

/** A kind of block has the name that it has in the list of blocks to put in. */
const nameOf = (kind: BlockKind) => blockEntries.find(({ id }) => id === kind)?.name ?? kind;

/** The menu of a block. What has nowhere to go is left out; what is refused for another reason says it. */
export function blockItems(view: EditorView, unit: Unit): MenuItem[] {
  const { state } = view;
  const seen = seenNow(state, unit);
  type Run = (state: EditorState, unit: Unit) => Planned;
  const item = (label: string, run: Run, shortcut?: string[]): MenuItem => ({
    label,
    shortcut,
    onSelect: () => void runBlock(view, run, seen),
  });
  const going = (label: string, run: Run, shortcut: string[]): MenuItem[] => {
    const planned = run(state, unit);
    return "refused" in planned && planned.refused === "still" ? [] : [item(label, run, shortcut)];
  };
  const tick: Run = (state, { node }) => {
    const box = boxOf(node);
    const spec = box && toggleTask(state, box.from);
    return spec ? { spec } : { refused: "still" };
  };
  const fold = unit.item ? null : foldAt(state, unit.from);
  const hides = hiddenAt(state, unit.from)?.at === unit.from;
  const foldItem: MenuItem = {
    label: hides ? "펴기" : "접기",
    shortcut: ["Ctrl", "Shift", hides ? "]" : "["],
    onSelect: () => runFold(view, seen, !hides),
  };
  const kind = unit.node && fence({ name: unit.kind, node: unit.node, shift: unit.from, text: seen.text });
  const copy: MenuItem = {
    label: "코드 복사",
    onSelect: () => {
      const { state } = view;
      const host = state.facet(noteHost);
      const now = seen.from <= state.doc.length && unitAt(state, seen.from);
      if (
        !host ||
        host.docId() !== seen.docId ||
        !now ||
        now === "unread" ||
        now.kind !== "FencedCode" ||
        now.from !== seen.from ||
        state.sliceDoc(now.from, now.to) !== seen.text
      ) {
        refused(view, "changed");
        return;
      }
      host.copy(body(seen.text));
    },
  };
  const copies = kind === "code" || kind === "diagram" ? [copy] : [];
  if (state.readOnly) return copies;
  const kinds = kindsFor(state, unit).map((kind) => item(nameOf(kind), (state, unit) => convert(state, unit, kind)));
  return [
    ...(kinds.length ? [{ label: "유형 바꾸기", items: kinds, onSelect() {} }] : []),
    ...copies,
    ...(fold ? [foldItem] : []),
    ...going("위로 옮기기", (state, unit) => move(state, unit, -1), ["Alt", "↑"]),
    ...going("아래로 옮기기", (state, unit) => move(state, unit, 1), ["Alt", "↓"]),
    ...(unit.item ? going("들여쓰기", (state, unit) => level(state, unit, 1), ["Tab"]) : []),
    ...(unit.item ? going("내어쓰기", (state, unit) => level(state, unit, -1), ["Shift", "Tab"]) : []),
    ...(boxOf(unit.node) ? [item("체크 전환", tick, ["Ctrl", "Enter"])] : []),
    ...(kind === "database" ? [] : [item("복제", duplicate, ["Shift", "Alt", "↓"])]),
    { ...item("삭제", remove, ["Ctrl", "Shift", "K"]), danger: true },
  ];
}
